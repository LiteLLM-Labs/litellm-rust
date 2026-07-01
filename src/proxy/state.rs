use reqwest::Client;
use sqlx::PgPool;

use crate::{
    agents::runs::AgentRunStore,
    errors::GatewayError,
    mcp::registry::McpServerRegistry,
    model_prices::ModelCostMap,
    proxy::{auth::api_keys::GatewayApiKeyStore, config::GatewayConfig},
    sdk::{adaptive_router::AdaptiveRouterState, router::Router},
};

#[derive(Debug)]
pub struct AppState {
    pub config: GatewayConfig,
    pub router: Router,
    pub mcp_servers: McpServerRegistry,
    pub http: Client,
    pub model_cost_map: ModelCostMap,
    pub agent_runs: AgentRunStore,
    pub db: Option<PgPool>,
    pub api_keys: GatewayApiKeyStore,
    pub adaptive_router: AdaptiveRouterState,
}

impl AppState {
    pub fn build_http_client() -> Result<Client, GatewayError> {
        Client::builder()
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .tcp_nodelay(true)
            .http2_adaptive_window(true)
            .build()
            .map_err(GatewayError::HttpClient)
    }

    pub fn new(
        config: GatewayConfig,
        router: Router,
        http: Client,
        model_cost_map: ModelCostMap,
        db: Option<PgPool>,
    ) -> Result<Self, GatewayError> {
        let adaptive_router = AdaptiveRouterState::from_config(&config);
        Ok(Self {
            mcp_servers: McpServerRegistry::from_config(&config)?,
            config,
            router,
            http,
            model_cost_map,
            agent_runs: AgentRunStore::default(),
            db,
            api_keys: GatewayApiKeyStore::default(),
            adaptive_router,
        })
    }
}
