use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::HeaderMap, response::Response};

use crate::{
    errors::GatewayError,
    http::{credential_overrides, llm},
    proxy::{auth::master_key::require_any_gateway_key, state::AppState},
    sdk::types::MessagesRequest,
};

pub async fn messages(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, GatewayError> {
    require_any_gateway_key(&headers, &state)?;

    let request: MessagesRequest =
        serde_json::from_slice(&body).map_err(GatewayError::InvalidJson)?;
    if request.model.is_empty() {
        return Err(GatewayError::MissingModel);
    }
    let route = credential_overrides::apply(&state, state.router.resolve(&request.model)?).await?;

    let prepared =
        route
            .handler
            .transform_messages_request(request, &route.deployment, &headers)?;
    let stream = prepared.stream;

    let upstream =
        llm::send_request(&state.http, route.deployment.messages_url(), prepared).await?;
    let response_headers = route
        .handler
        .transform_response_headers(upstream.headers(), stream);
    Ok(llm::build_response(upstream, response_headers).await)
}
