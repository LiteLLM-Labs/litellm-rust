use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};
use sqlx::PgPool;

use crate::{
    db::managed_agents::adaptive_router::repository,
    errors::GatewayError,
    proxy::config::{GatewayConfig, ADAPTIVE_ROUTER_MODEL},
};

use super::classifier::RequestType;
use super::scoring::{self, Cell};
use super::session::SessionStore;

#[derive(Debug, Clone)]
struct CandidateInfo {
    model_name: String,
    quality_tier: u8,
    strengths: Vec<String>,
    input_cost_per_token: f64,
}

#[derive(Debug)]
struct AdaptiveRouterDef {
    weights_quality: f64,
    weights_cost: f64,
    candidates: Vec<CandidateInfo>,
}

#[derive(Debug)]
pub struct AdaptiveRouterState {
    defs: HashMap<String, AdaptiveRouterDef>,
    cells: Mutex<HashMap<(String, String, RequestType), Cell>>,
    pub(super) sessions: SessionStore,
}

impl AdaptiveRouterState {
    pub fn from_config(config: &GatewayConfig) -> Self {
        let mut defs = HashMap::new();

        for entry in &config.model_list {
            if entry.litellm_params.model != ADAPTIVE_ROUTER_MODEL {
                continue;
            }
            // Config validation rejects entries missing this, but stay
            // defensive here rather than panicking on a malformed config.
            let Some(router_config) = entry.litellm_params.adaptive_router_config.as_ref() else {
                continue;
            };

            let candidates = router_config
                .available_models
                .iter()
                .filter_map(|model_name| candidate_from_entry(config, model_name))
                .collect();

            defs.insert(
                entry.model_name.clone(),
                AdaptiveRouterDef {
                    weights_quality: router_config.weights.quality,
                    weights_cost: router_config.weights.cost,
                    candidates,
                },
            );
        }

        Self {
            defs,
            cells: Mutex::new(HashMap::new()),
            sessions: SessionStore::new(),
        }
    }

    pub fn is_adaptive_router(&self, model_name: &str) -> bool {
        self.defs.contains_key(model_name)
    }

    /// Loads persisted quality cells from Postgres into the in-memory cache.
    /// Called once at startup when a database is configured.
    pub async fn hydrate(&self, pool: &PgPool) -> Result<(), GatewayError> {
        let rows = repository::load_all(pool).await?;
        let mut cells = self
            .cells
            .lock()
            .expect("adaptive router cells mutex poisoned");
        for row in rows {
            if let Some(request_type) = RequestType::parse(&row.request_type) {
                cells.insert(
                    (row.router_name, row.model, request_type),
                    Cell {
                        quality_mean: row.quality_mean,
                        samples: row.samples.max(0) as u32,
                    },
                );
            }
        }
        Ok(())
    }

    fn candidate_info(&self, router_name: &str, model: &str) -> Option<&CandidateInfo> {
        self.defs
            .get(router_name)?
            .candidates
            .iter()
            .find(|candidate| candidate.model_name == model)
    }

    /// Folds a satisfaction observation into the (router, model, type) cell,
    /// seeding it from the cold-start prior if it has no prior observations.
    pub(super) fn record_observation(
        &self,
        router_name: &str,
        model: &str,
        request_type: RequestType,
        observation: f64,
    ) -> Cell {
        let prior = self
            .candidate_info(router_name, model)
            .map(|candidate| {
                scoring::cold_start_prior(
                    candidate.quality_tier,
                    &candidate.strengths,
                    request_type,
                )
            })
            .unwrap_or(0.5);

        let mut cells = self
            .cells
            .lock()
            .expect("adaptive router cells mutex poisoned");
        let key = (router_name.to_owned(), model.to_owned(), request_type);
        let current = cells.get(&key).copied().unwrap_or(Cell {
            quality_mean: prior,
            samples: 0,
        });
        let updated = scoring::update_cell(current, observation);
        cells.insert(key, updated);
        updated
    }

    pub(super) fn pick_model_for(
        &self,
        router_name: &str,
        request_type: RequestType,
        min_quality_tier: Option<u8>,
    ) -> Option<String> {
        let def = self.defs.get(router_name)?;
        let candidates: Vec<scoring::ModelCandidate> = def
            .candidates
            .iter()
            .map(|candidate| scoring::ModelCandidate {
                model_name: &candidate.model_name,
                quality_tier: candidate.quality_tier,
                strengths: &candidate.strengths,
                input_cost_per_token: candidate.input_cost_per_token,
            })
            .collect();

        let cells = self
            .cells
            .lock()
            .expect("adaptive router cells mutex poisoned");
        scoring::pick_model(
            &candidates,
            &cells,
            router_name,
            request_type,
            def.weights_quality,
            def.weights_cost,
            min_quality_tier,
        )
        .map(str::to_owned)
    }

    /// Builds the `GET /adaptive_router/{router_name}/state` payload for one
    /// router, or `None` if no such router is configured.
    pub fn state_json(&self, router_name: &str) -> Option<Value> {
        let def = self.defs.get(router_name)?;
        let cells = self
            .cells
            .lock()
            .expect("adaptive router cells mutex poisoned");

        let mut entries = Vec::with_capacity(def.candidates.len() * RequestType::all().len());
        for candidate in &def.candidates {
            for request_type in RequestType::all() {
                entries.push(cell_json(router_name, candidate, request_type, &cells));
            }
        }

        Some(json!({
            "router_name": router_name,
            "available_models": def.candidates.iter().map(|c| c.model_name.clone()).collect::<Vec<_>>(),
            "weights": { "quality": def.weights_quality, "cost": def.weights_cost },
            "cells": entries,
        }))
    }
}

fn candidate_from_entry(config: &GatewayConfig, model_name: &str) -> Option<CandidateInfo> {
    let target = config
        .model_list
        .iter()
        .find(|candidate| candidate.model_name == model_name)?;
    let info = target.model_info.as_ref()?;
    let preferences = info.adaptive_router_preferences.as_ref()?;
    let input_cost_per_token = info.input_cost_per_token?;
    Some(CandidateInfo {
        model_name: model_name.to_owned(),
        quality_tier: preferences.quality_tier,
        strengths: preferences.strengths.clone(),
        input_cost_per_token,
    })
}

fn cell_json(
    router_name: &str,
    candidate: &CandidateInfo,
    request_type: RequestType,
    cells: &HashMap<(String, String, RequestType), Cell>,
) -> Value {
    let key = (
        router_name.to_owned(),
        candidate.model_name.clone(),
        request_type,
    );
    let (quality_mean, samples) = match cells.get(&key) {
        Some(cell) => (cell.quality_mean, cell.samples),
        None => (
            scoring::cold_start_prior(candidate.quality_tier, &candidate.strengths, request_type),
            0,
        ),
    };
    json!({
        "request_type": request_type.as_str(),
        "model": candidate.model_name,
        "quality_mean": quality_mean,
        "samples": samples,
    })
}

#[cfg(test)]
mod tests;
