use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::HeaderMap, response::Response};
use serde_json::Value;

use crate::{
    errors::GatewayError,
    http::llm,
    proxy::{auth::master_key::require_master_key, state::AppState},
    sdk::adaptive_router,
};

pub async fn responses(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, GatewayError> {
    require_master_key(
        &headers,
        state.config.general_settings.master_key.as_deref(),
    )?;

    let mut body: Value = serde_json::from_slice(&body).map_err(GatewayError::InvalidJson)?;
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .ok_or(GatewayError::MissingModel)?
        .to_owned();
    let decision = adaptive_router::maybe_route(&state, &model, &mut body, &headers).await?;
    let resolved_model = decision
        .as_ref()
        .map_or(model.as_str(), |decision| decision.chosen_model.as_str());
    let route = state.router.resolve(resolved_model)?;

    let prepared = route
        .handler
        .transform_request(body, &route.deployment, &headers)?;
    let stream = prepared.stream;

    let upstream =
        llm::send_request(&state.http, route.deployment.responses_url(), prepared).await?;
    let mut response_headers = route
        .handler
        .transform_response_headers(upstream.headers(), stream);
    adaptive_router::apply_response_header(&mut response_headers, &decision);
    Ok(llm::build_response(upstream, response_headers).await)
}
