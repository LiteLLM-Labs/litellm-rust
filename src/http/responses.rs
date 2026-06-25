use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::HeaderMap, response::Response};

use crate::{
    errors::GatewayError,
    http::llm,
    proxy::{auth::master_key::require_master_key, state::AppState},
    sdk::types::ResponsesRequest,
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

    let request: ResponsesRequest =
        serde_json::from_slice(&body).map_err(GatewayError::InvalidJson)?;
    if request.model.is_empty() {
        return Err(GatewayError::MissingModel);
    }
    let route = state.router.resolve(&request.model)?;

    let prepared =
        route
            .handler
            .transform_responses_request(request, &route.deployment, &headers)?;
    let stream = prepared.stream;

    let upstream =
        llm::send_request(&state.http, route.deployment.responses_url(), prepared).await?;
    let response_headers = route
        .handler
        .transform_response_headers(upstream.headers(), stream);
    Ok(llm::build_response(upstream, response_headers).await)
}
