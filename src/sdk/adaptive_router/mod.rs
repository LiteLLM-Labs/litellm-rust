//! [BETA] Adaptive Router — classifies each request into one of 7 types and
//! picks the best real model for it, balancing a learned quality estimate
//! against cost. See docs/adaptive_router.md.

pub mod classifier;
pub mod scoring;
pub mod session;
mod state;

use axum::http::{HeaderMap, HeaderValue};
use serde_json::Value;

use crate::{
    db::managed_agents::adaptive_router::repository, errors::GatewayError, proxy::state::AppState,
};

pub use state::AdaptiveRouterState;

use session::SessionStore;

/// What the router decided for one request: which real model handled it.
/// Surfaced as the `x-litellm-adaptive-router-model` response header.
#[derive(Debug, Clone)]
pub struct AdaptiveDecision {
    pub chosen_model: String,
}

pub const RESPONSE_HEADER: &str = "x-litellm-adaptive-router-model";

/// Injects the `x-litellm-adaptive-router-model` header into a response, if
/// `decision` is `Some` (i.e. the request went through an adaptive router).
pub fn apply_response_header(headers: &mut HeaderMap, decision: &Option<AdaptiveDecision>) {
    let Some(decision) = decision else {
        return;
    };
    if let Ok(value) = HeaderValue::from_str(&decision.chosen_model) {
        headers.insert(RESPONSE_HEADER, value);
    }
}

fn extract_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn latest_user_text(messages: &[Value]) -> Option<String> {
    messages
        .iter()
        .rev()
        .find(|message| message.get("role").and_then(Value::as_str) == Some("user"))
        .map(|message| extract_text(message.get("content").unwrap_or(&Value::Null)))
}

fn min_quality_tier_override(body: &Value, headers: &HeaderMap) -> Option<u8> {
    if let Some(tier) = headers
        .get("x-litellm-min-quality-tier")
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.trim().parse::<u8>().ok())
    {
        return Some(tier);
    }
    body.get("metadata")
        .and_then(|metadata| metadata.get("min_quality_tier"))
        .and_then(Value::as_u64)
        .map(|tier| tier as u8)
}

/// Entry point called from the `/v1/messages` and `/v1/responses` handlers.
///
/// If `router_model` isn't a configured adaptive router, this is a no-op
/// (`Ok(None)`) so normal model routing is unaffected. Otherwise it
/// classifies the conversation, credits a satisfaction signal (if any) to
/// whichever model handled the prior turn, picks a model for this turn, and
/// rewrites `body["model"]` to that choice.
pub async fn maybe_route(
    state: &AppState,
    router_model: &str,
    body: &mut Value,
    headers: &HeaderMap,
) -> Result<Option<AdaptiveDecision>, GatewayError> {
    if !state.adaptive_router.is_adaptive_router(router_model) {
        return Ok(None);
    }

    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let latest_user_text = latest_user_text(&messages).unwrap_or_default();
    let request_type = classifier::classify(&latest_user_text);
    let min_quality_tier = min_quality_tier_override(body, headers);

    // Both Claude Code and Codex resend the full conversation on every
    // turn, so the *first* message is a stable, content-derived stand-in
    // for a session id — unlike a prefix of "everything but the newest
    // turn", which would never match across turns (the assistant's reply
    // gets inserted in between by the client before the next request).
    let conversation_key = messages.first().map(|first| {
        SessionStore::conversation_key(&serde_json::to_vec(first).unwrap_or_default())
    });

    if let Some(key) = conversation_key {
        if messages.len() > 1 {
            if let Some(observation) = classifier::signal(&latest_user_text) {
                credit_previous_turn(state, key, observation).await;
            }
        }
    }

    let chosen_model = state
        .adaptive_router
        .pick_model_for(router_model, request_type, min_quality_tier)
        .ok_or_else(|| {
            GatewayError::InvalidConfig(format!(
                "adaptive router {router_model} has no available models configured"
            ))
        })?;

    if let Some(key) = conversation_key {
        state.adaptive_router.sessions.record(
            key,
            session::SessionEntry {
                router_name: router_model.to_owned(),
                model: chosen_model.clone(),
                request_type,
            },
        );
    }

    body["model"] = Value::String(chosen_model.clone());

    Ok(Some(AdaptiveDecision { chosen_model }))
}

async fn credit_previous_turn(state: &AppState, conversation_key: u64, observation: f64) {
    let Some(previous) = state.adaptive_router.sessions.lookup(conversation_key) else {
        return;
    };

    let updated = state.adaptive_router.record_observation(
        &previous.router_name,
        &previous.model,
        previous.request_type,
        observation,
    );

    if let Some(pool) = state.db.as_ref() {
        if let Err(error) = repository::upsert_cell(
            pool,
            &previous.router_name,
            &previous.model,
            previous.request_type.as_str(),
            updated.quality_mean,
            updated.samples as i32,
        )
        .await
        {
            tracing::warn!(%error, "adaptive router: failed to persist learning update");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::proxy::config::{GatewayConfig, GeneralSettings, LiteLlmParams, ModelEntry};

    fn non_router_config() -> GatewayConfig {
        GatewayConfig {
            model_list: vec![ModelEntry {
                model_name: "gpt-4o".to_owned(),
                litellm_params: LiteLlmParams {
                    model: "openai/gpt-4o".to_owned(),
                    api_key: Some("sk".to_owned()),
                    api_base: None,
                    adaptive_router_config: None,
                    extra: Default::default(),
                },
                model_info: None,
            }],
            mcp_servers: HashMap::new(),
            general_settings: GeneralSettings::default(),
            agents: Vec::new(),
        }
    }

    #[tokio::test]
    async fn maybe_route_is_noop_for_non_adaptive_models() {
        let config = non_router_config();
        let mut providers = crate::sdk::providers::transform::ProviderRegistry::new();
        crate::sdk::providers::register_all(&mut providers);
        let router = crate::sdk::router::Router::from_config(&config, &providers).unwrap();
        let http = AppState::build_http_client().unwrap();
        let state = AppState::new(config, router, http, Default::default(), None).unwrap();

        let mut body = serde_json::json!({ "model": "gpt-4o", "messages": [] });
        let decision = maybe_route(&state, "gpt-4o", &mut body, &HeaderMap::new())
            .await
            .unwrap();
        assert!(decision.is_none());
        assert_eq!(body["model"], serde_json::json!("gpt-4o"));
    }
}
