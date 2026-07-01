use std::{collections::HashMap, sync::Arc};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use litellm_rust::{
    http::routes::router,
    proxy::{
        config::{
            AdaptiveRouterConfig, AdaptiveRouterPreferences, AdaptiveRouterWeights,
            ConfigModelInfo, GatewayConfig, GeneralSettings, LiteLlmParams, ModelEntry,
        },
        state::AppState,
    },
    sdk::{
        providers::{self, transform::ProviderRegistry},
        router::Router as ModelRouter,
    },
};
use serde_json::{json, Value};
use tower::util::ServiceExt;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

fn model_entry(
    name: &str,
    model: &str,
    tier: u8,
    strengths: &[&str],
    cost: f64,
    api_base: &str,
) -> ModelEntry {
    ModelEntry {
        model_name: name.to_owned(),
        litellm_params: LiteLlmParams {
            model: model.to_owned(),
            api_key: Some("sk-ant-test".to_owned()),
            api_base: Some(api_base.to_owned()),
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

fn router_entry(name: &str, available: &[&str]) -> ModelEntry {
    ModelEntry {
        model_name: name.to_owned(),
        litellm_params: LiteLlmParams {
            model: "auto_router/adaptive_router".to_owned(),
            api_key: None,
            api_base: None,
            adaptive_router_config: Some(AdaptiveRouterConfig {
                available_models: available.iter().map(|s| (*s).to_owned()).collect(),
                weights: AdaptiveRouterWeights {
                    quality: 0.9,
                    cost: 0.1,
                },
            }),
            extra: Default::default(),
        },
        model_info: None,
    }
}

fn test_config(api_base: String) -> GatewayConfig {
    GatewayConfig {
        model_list: vec![
            model_entry(
                "claude-frontier",
                "anthropic/claude-opus-4-8",
                3,
                &["code_generation"],
                0.000015,
                &api_base,
            ),
            model_entry(
                "claude-budget",
                "anthropic/claude-haiku-4-5",
                1,
                &[],
                0.0000008,
                &api_base,
            ),
            router_entry("my-router", &["claude-frontier", "claude-budget"]),
        ],
        mcp_servers: HashMap::new(),
        general_settings: GeneralSettings {
            master_key: Some("sk-local".to_owned()),
            ..Default::default()
        },
        agents: Vec::new(),
    }
}

fn build_state(config: &GatewayConfig) -> Arc<AppState> {
    let mut providers = ProviderRegistry::new();
    providers::register_all(&mut providers);
    let model_router = ModelRouter::from_config(config, &providers).unwrap();
    let http = AppState::build_http_client().unwrap();
    Arc::new(AppState::new(config.clone(), model_router, http, HashMap::new(), None).unwrap())
}

async fn mock_upstream() -> MockServer {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_test",
            "type": "message",
            "role": "assistant",
            "model": "claude-opus-4-8",
            "content": [{"type": "text", "text": "here you go"}],
            "usage": {"input_tokens": 1, "output_tokens": 1}
        })))
        .mount(&upstream)
        .await;
    upstream
}

async fn send_message(app: axum::Router, body: Value) -> axum::response::Response {
    app.oneshot(
        Request::builder()
            .method("POST")
            .uri("/v1/messages")
            .header(header::AUTHORIZATION, "Bearer sk-local")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn routes_to_a_real_model_and_sets_decision_header() {
    let upstream = mock_upstream().await;
    let config = test_config(upstream.uri());
    let app = router(build_state(&config));

    let response = send_message(
        app,
        json!({
            "model": "my-router",
            "max_tokens": 16,
            "messages": [{"role": "user", "content": "write me a python script that parses CSV"}]
        }),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    // quality-weighted (0.9/0.1) + frontier declares code_generation as a
    // strength, so it should win on cold start over the budget model.
    assert_eq!(
        response
            .headers()
            .get("x-litellm-adaptive-router-model")
            .unwrap(),
        "claude-frontier"
    );
}

#[tokio::test]
async fn unconfigured_model_bypasses_adaptive_router() {
    let upstream = mock_upstream().await;
    let config = test_config(upstream.uri());
    let app = router(build_state(&config));

    let response = send_message(
        app,
        json!({
            "model": "claude-frontier",
            "max_tokens": 16,
            "messages": [{"role": "user", "content": "hi"}]
        }),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(response
        .headers()
        .get("x-litellm-adaptive-router-model")
        .is_none());
}

async fn run_two_turn_conversation(state: Arc<AppState>) -> (String, axum::response::Response) {
    let first_turn = json!({"role": "user", "content": "write me a python script that parses CSV"});
    let first_response = send_message(
        router(state.clone()),
        json!({"model": "my-router", "max_tokens": 16, "messages": [first_turn.clone()]}),
    )
    .await;
    assert_eq!(first_response.status(), StatusCode::OK);
    let chosen_model = first_response
        .headers()
        .get("x-litellm-adaptive-router-model")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    let second_response = send_message(
        router(state),
        json!({
            "model": "my-router",
            "max_tokens": 16,
            "messages": [
                first_turn,
                {"role": "assistant", "content": "here you go"},
                {"role": "user", "content": "perfect, that worked. thanks!"}
            ]
        }),
    )
    .await;
    (chosen_model, second_response)
}

#[tokio::test]
async fn satisfaction_signal_updates_state_for_the_model_that_answered() {
    let upstream = mock_upstream().await;
    let config = test_config(upstream.uri());
    let state = build_state(&config);

    let (chosen_model, second_response) = run_two_turn_conversation(state.clone()).await;
    assert_eq!(second_response.status(), StatusCode::OK);

    let state_value = state.adaptive_router.state_json("my-router").unwrap();
    let cells = state_value["cells"].as_array().unwrap();
    let updated_cell = cells
        .iter()
        .find(|cell| {
            cell["request_type"] == "code_generation" && cell["model"] == chosen_model.as_str()
        })
        .expect("cell for the model that answered turn 1 should exist");

    // A positive signal should pull the mean toward 1.0 and record a sample,
    // regardless of where the cold-start prior started.
    assert_eq!(updated_cell["samples"], 1);
    assert!(updated_cell["quality_mean"].as_f64().unwrap() > 0.8);
}

#[tokio::test]
async fn state_endpoint_returns_cells_and_404s_for_unknown_router() {
    let upstream = mock_upstream().await;
    let config = test_config(upstream.uri());
    let app = router(build_state(&config));

    let response = app
        .clone()
        .oneshot(state_request("my-router"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let routers = value["routers"].as_array().unwrap();
    assert_eq!(routers.len(), 1);
    assert_eq!(routers[0]["router_name"], "my-router");

    let missing = app.oneshot(state_request("no-such-router")).await.unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

fn state_request(router_name: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(format!("/adaptive_router/{router_name}/state"))
        .header(header::AUTHORIZATION, "Bearer sk-local")
        .body(Body::empty())
        .unwrap()
}
