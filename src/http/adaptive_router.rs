use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    Json,
};
use serde_json::json;

use crate::{
    errors::GatewayError,
    proxy::{auth::master_key::require_any_gateway_key, state::AppState},
};

/// `GET /adaptive_router/{router_name}/state` — current per-model,
/// per-request-type quality estimates for one configured adaptive router.
pub async fn state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(router_name): Path<String>,
) -> Result<impl IntoResponse, GatewayError> {
    require_any_gateway_key(&headers, &state)?;

    let router_state = state
        .adaptive_router
        .state_json(&router_name)
        .ok_or_else(|| GatewayError::NotFound(format!("unknown adaptive router: {router_name}")))?;

    Ok(Json(json!({ "routers": [router_state] })))
}
