use std::collections::HashMap;

use super::classifier::RequestType;

/// A single (router, model, request_type) quality estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub quality_mean: f64,
    pub samples: u32,
}

/// "Hard cap of 200 observations per cell; no decay yet" — once a cell has
/// seen this many observations, the incremental mean's effective window
/// stops growing, so it keeps responding to new observations at a constant
/// rate instead of becoming arbitrarily sticky.
pub const MAX_SAMPLES: u32 = 200;

/// Cold-start quality prior used while a cell has zero observations.
///
/// Chosen so it reproduces the example numbers in the adaptive router docs
/// exactly: a frontier model (tier 3) whose declared strengths include the
/// classified request type primes at 0.95; a budget model (tier 1) with no
/// matching strength primes at 0.5.
pub fn cold_start_prior(quality_tier: u8, strengths: &[String], request_type: RequestType) -> f64 {
    let tier_base = 0.5 + 0.15 * f64::from(quality_tier.saturating_sub(1));
    let strength_bonus = if strengths.iter().any(|s| s == request_type.as_str()) {
        0.15
    } else {
        0.0
    };
    (tier_base + strength_bonus).clamp(0.05, 0.95)
}

/// Folds one observation (`1.0` positive / `0.0` negative) into a cell using
/// an incremental mean capped at `MAX_SAMPLES`.
pub fn update_cell(cell: Cell, observation: f64) -> Cell {
    let effective_samples = cell.samples.min(MAX_SAMPLES);
    let new_mean = cell.quality_mean
        + (observation - cell.quality_mean) / (f64::from(effective_samples) + 1.0);
    Cell {
        quality_mean: new_mean,
        samples: (cell.samples + 1).min(MAX_SAMPLES),
    }
}

/// A model available to an adaptive router, with the preferences declared
/// in its `model_info.adaptive_router_preferences` config block.
pub struct ModelCandidate<'a> {
    pub model_name: &'a str,
    pub quality_tier: u8,
    pub strengths: &'a [String],
    pub input_cost_per_token: f64,
}

/// Picks the best model for `request_type` by blending each candidate's
/// quality estimate (learned, or the cold-start prior) against its
/// normalized cost, weighted by `weights_quality`/`weights_cost`.
///
/// `min_quality_tier` filters out candidates below that tier first; if the
/// filter would leave no candidates, it's ignored (the full candidate list
/// is scored instead) rather than failing the request.
pub fn pick_model<'a>(
    candidates: &[ModelCandidate<'a>],
    cells: &HashMap<(String, String, RequestType), Cell>,
    router_name: &str,
    request_type: RequestType,
    weights_quality: f64,
    weights_cost: f64,
    min_quality_tier: Option<u8>,
) -> Option<&'a str> {
    if candidates.is_empty() {
        return None;
    }

    let filtered: Vec<&ModelCandidate> = match min_quality_tier {
        Some(min_tier) => {
            let above_min: Vec<&ModelCandidate> = candidates
                .iter()
                .filter(|candidate| candidate.quality_tier >= min_tier)
                .collect();
            if above_min.is_empty() {
                candidates.iter().collect()
            } else {
                above_min
            }
        }
        None => candidates.iter().collect(),
    };

    let min_cost = filtered
        .iter()
        .map(|candidate| candidate.input_cost_per_token)
        .fold(f64::INFINITY, f64::min);
    let max_cost = filtered
        .iter()
        .map(|candidate| candidate.input_cost_per_token)
        .fold(f64::NEG_INFINITY, f64::max);
    let cost_range = max_cost - min_cost;

    let mut best_model: Option<&str> = None;
    let mut best_score = f64::NEG_INFINITY;
    for candidate in filtered {
        let quality = cells
            .get(&(
                router_name.to_owned(),
                candidate.model_name.to_owned(),
                request_type,
            ))
            .map(|cell| cell.quality_mean)
            .unwrap_or_else(|| {
                cold_start_prior(candidate.quality_tier, candidate.strengths, request_type)
            });
        let normalized_cost = if cost_range > 0.0 {
            (candidate.input_cost_per_token - min_cost) / cost_range
        } else {
            0.0
        };
        let score = weights_quality * quality + weights_cost * (1.0 - normalized_cost);
        if score > best_score {
            best_score = score;
            best_model = Some(candidate.model_name);
        }
    }
    best_model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_start_matches_doc_example_numbers() {
        let strengths = vec!["analytical_reasoning".to_owned()];
        assert_eq!(
            cold_start_prior(3, &strengths, RequestType::AnalyticalReasoning),
            0.95
        );
        assert_eq!(
            cold_start_prior(1, &[], RequestType::AnalyticalReasoning),
            0.5
        );
    }

    #[test]
    fn update_cell_moves_mean_toward_observation() {
        let cell = Cell {
            quality_mean: 0.5,
            samples: 0,
        };
        let updated = update_cell(cell, 1.0);
        assert_eq!(updated.quality_mean, 1.0);
        assert_eq!(updated.samples, 1);

        let updated_again = update_cell(updated, 0.0);
        assert!((updated_again.quality_mean - 0.5).abs() < 1e-9);
        assert_eq!(updated_again.samples, 2);
    }

    #[test]
    fn update_cell_caps_effective_window_at_max_samples() {
        let cell = Cell {
            quality_mean: 0.9,
            samples: MAX_SAMPLES,
        };
        let updated = update_cell(cell, 0.9);
        assert_eq!(updated.samples, MAX_SAMPLES);
    }

    #[test]
    fn pick_model_favors_cheap_model_when_cost_weighted() {
        let cheap = vec![];
        let pricey = vec![];
        let candidates = vec![
            ModelCandidate {
                model_name: "cheap",
                quality_tier: 1,
                strengths: &cheap,
                input_cost_per_token: 0.0000001,
            },
            ModelCandidate {
                model_name: "expensive",
                quality_tier: 3,
                strengths: &pricey,
                input_cost_per_token: 0.00001,
            },
        ];
        let cells = HashMap::new();
        let picked = pick_model(
            &candidates,
            &cells,
            "router",
            RequestType::General,
            0.1,
            0.9,
            None,
        );
        assert_eq!(picked, Some("cheap"));
    }

    #[test]
    fn pick_model_favors_quality_when_quality_weighted() {
        let cheap = vec![];
        let pricey = vec![];
        let candidates = vec![
            ModelCandidate {
                model_name: "cheap",
                quality_tier: 1,
                strengths: &cheap,
                input_cost_per_token: 0.0000001,
            },
            ModelCandidate {
                model_name: "expensive",
                quality_tier: 3,
                strengths: &pricey,
                input_cost_per_token: 0.00001,
            },
        ];
        let cells = HashMap::new();
        let picked = pick_model(
            &candidates,
            &cells,
            "router",
            RequestType::General,
            0.9,
            0.1,
            None,
        );
        assert_eq!(picked, Some("expensive"));
    }

    #[test]
    fn pick_model_ignores_empty_min_quality_tier_filter() {
        let empty_strengths = vec![];
        let candidates = vec![ModelCandidate {
            model_name: "only-budget-model",
            quality_tier: 1,
            strengths: &empty_strengths,
            input_cost_per_token: 0.000001,
        }];
        let cells = HashMap::new();
        let picked = pick_model(
            &candidates,
            &cells,
            "router",
            RequestType::General,
            0.7,
            0.3,
            Some(3),
        );
        assert_eq!(picked, Some("only-budget-model"));
    }

    #[test]
    fn pick_model_uses_learned_cell_over_cold_start_prior() {
        let empty_strengths = vec![];
        let candidates = vec![
            ModelCandidate {
                model_name: "a",
                quality_tier: 1,
                strengths: &empty_strengths,
                input_cost_per_token: 0.000001,
            },
            ModelCandidate {
                model_name: "b",
                quality_tier: 1,
                strengths: &empty_strengths,
                input_cost_per_token: 0.000001,
            },
        ];
        let mut cells = HashMap::new();
        cells.insert(
            ("router".to_owned(), "a".to_owned(), RequestType::General),
            Cell {
                quality_mean: 0.99,
                samples: 50,
            },
        );
        let picked = pick_model(
            &candidates,
            &cells,
            "router",
            RequestType::General,
            0.9,
            0.1,
            None,
        );
        assert_eq!(picked, Some("a"));
    }
}
