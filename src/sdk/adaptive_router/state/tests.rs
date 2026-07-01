use super::*;
use crate::proxy::config::{
    AdaptiveRouterConfig, AdaptiveRouterPreferences, AdaptiveRouterWeights, ConfigModelInfo,
    LiteLlmParams, ModelEntry,
};

fn model_entry(name: &str, model: &str, tier: u8, strengths: &[&str], cost: f64) -> ModelEntry {
    ModelEntry {
        model_name: name.to_owned(),
        litellm_params: LiteLlmParams {
            model: model.to_owned(),
            api_key: Some("sk".to_owned()),
            api_base: None,
            adaptive_router_config: None,
            extra: Default::default(),
        },
        model_info: Some(ConfigModelInfo {
            input_cost_per_token: Some(cost),
            output_cost_per_token: None,
            adaptive_router_preferences: Some(AdaptiveRouterPreferences {
                quality_tier: tier,
                strengths: strengths.iter().map(|s| (*s).to_owned()).collect(),
            }),
        }),
    }
}

fn router_entry(name: &str, available: &[&str], quality: f64, cost: f64) -> ModelEntry {
    ModelEntry {
        model_name: name.to_owned(),
        litellm_params: LiteLlmParams {
            model: ADAPTIVE_ROUTER_MODEL.to_owned(),
            api_key: None,
            api_base: None,
            adaptive_router_config: Some(AdaptiveRouterConfig {
                available_models: available.iter().map(|s| (*s).to_owned()).collect(),
                weights: AdaptiveRouterWeights { quality, cost },
            }),
            extra: Default::default(),
        },
        model_info: None,
    }
}

fn test_config() -> GatewayConfig {
    GatewayConfig {
        model_list: vec![
            model_entry(
                "gpt-4o",
                "openai/gpt-4o",
                3,
                &["code_generation"],
                0.0000025,
            ),
            model_entry(
                "gpt-4o-mini",
                "openai/gpt-4o-mini",
                2,
                &["factual_lookup"],
                0.00000015,
            ),
            router_entry("my-router", &["gpt-4o", "gpt-4o-mini"], 0.9, 0.1),
        ],
        mcp_servers: HashMap::new(),
        general_settings: Default::default(),
        agents: Vec::new(),
    }
}

#[test]
fn recognizes_configured_adaptive_router() {
    let state = AdaptiveRouterState::from_config(&test_config());
    assert!(state.is_adaptive_router("my-router"));
    assert!(!state.is_adaptive_router("gpt-4o"));
}

#[test]
fn picks_a_model_for_code_generation() {
    let state = AdaptiveRouterState::from_config(&test_config());
    let picked = state
        .pick_model_for("my-router", RequestType::CodeGeneration, None)
        .unwrap();
    // gpt-4o is frontier tier + declares code_generation as a strength,
    // so with quality weighted at 0.9 it should win on cold start even
    // though it costs far more per token than gpt-4o-mini.
    assert_eq!(picked, "gpt-4o");
}

#[test]
fn state_json_reports_all_request_types_per_model() {
    let state = AdaptiveRouterState::from_config(&test_config());
    let value = state.state_json("my-router").unwrap();
    let cells = value["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 2 * RequestType::all().len());
}
