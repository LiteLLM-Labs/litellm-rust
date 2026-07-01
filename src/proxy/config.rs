use std::{collections::HashMap, fs, path::Path};

use serde::Deserialize;

use crate::{
    agents::config::{validate_agents, AgentDefinition, E2bSandboxParams},
    errors::GatewayError,
    proxy::mcp_config::{is_mcp_sequence_error, validate_mcp_servers},
};

pub use crate::proxy::mcp_config::{McpAuthType, McpServerEntry, McpTransport};

#[derive(Debug, Clone, Deserialize)]
pub struct GatewayConfig {
    #[serde(default)]
    pub model_list: Vec<ModelEntry>,

    #[serde(default)]
    pub mcp_servers: HashMap<String, McpServerEntry>,

    #[serde(default)]
    pub general_settings: GeneralSettings,

    #[serde(default)]
    pub agents: Vec<AgentDefinition>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GeneralSettings {
    pub master_key: Option<String>,
    pub database_url: Option<String>,
    pub sandbox_choice: Option<String>,
    #[serde(default)]
    pub e2b_sandbox_params: E2bSandboxParams,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelEntry {
    pub model_name: String,
    pub litellm_params: LiteLlmParams,
    pub model_info: Option<ConfigModelInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LiteLlmParams {
    pub model: String,
    pub api_key: Option<String>,
    pub api_base: Option<String>,
    pub adaptive_router_config: Option<AdaptiveRouterConfig>,

    #[serde(flatten)]
    pub extra: HashMap<String, serde_yaml::Value>,
}

/// The provider prefix used to mark a `model_list` entry as a virtual
/// adaptive router rather than a real upstream model.
pub const ADAPTIVE_ROUTER_MODEL: &str = "auto_router/adaptive_router";

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigModelInfo {
    pub input_cost_per_token: Option<f64>,
    pub output_cost_per_token: Option<f64>,
    pub adaptive_router_preferences: Option<AdaptiveRouterPreferences>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdaptiveRouterPreferences {
    pub quality_tier: u8,
    #[serde(default)]
    pub strengths: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdaptiveRouterConfig {
    pub available_models: Vec<String>,
    pub weights: AdaptiveRouterWeights,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdaptiveRouterWeights {
    pub quality: f64,
    pub cost: f64,
}

pub fn load_config(path: &Path) -> Result<GatewayConfig, GatewayError> {
    let raw = fs::read_to_string(path)?;
    let mut config: GatewayConfig = serde_yaml::from_str(&raw).map_err(|error| {
        // `mcp_servers` changed from a list to a dict keyed by server name.
        // serde reports this as an "invalid type: sequence" error; translate it
        // into actionable guidance for anyone upgrading an old config.
        if is_mcp_sequence_error(&raw, &error) {
            GatewayError::InvalidConfig(
                "mcp_servers is now a dict keyed by server name (was a list). \
                 See docs/mcp.md for the new format."
                    .to_owned(),
            )
        } else {
            GatewayError::from(error)
        }
    })?;
    expand_env(&mut config)?;
    validate(&config)?;
    Ok(config)
}

pub fn expand_env_value(value: &str) -> Result<String, GatewayError> {
    let Some(name) = value.strip_prefix("os.environ/") else {
        return Ok(value.to_owned());
    };

    std::env::var(name).map_err(|_| {
        GatewayError::InvalidConfig(format!("environment variable {name} is required"))
    })
}

fn expand_env(config: &mut GatewayConfig) -> Result<(), GatewayError> {
    if let Some(master_key) = config.general_settings.master_key.as_deref() {
        config.general_settings.master_key = Some(expand_env_value(master_key)?);
    }
    if let Some(database_url) = config.general_settings.database_url.as_deref() {
        config.general_settings.database_url = Some(expand_env_value(database_url)?);
    }

    for entry in &mut config.model_list {
        if let Some(api_key) = entry.litellm_params.api_key.as_deref() {
            entry.litellm_params.api_key = Some(expand_env_value(api_key)?);
        }
        if let Some(api_base) = entry.litellm_params.api_base.as_deref() {
            entry.litellm_params.api_base = Some(expand_env_value(api_base)?);
        }
    }

    for server in config.mcp_servers.values_mut() {
        server.url = expand_env_value(&server.url)?;
        if let Some(auth_value) = server.auth_value.as_deref() {
            server.auth_value = Some(expand_env_value(auth_value)?);
        }
        for value in server.static_headers.values_mut() {
            *value = expand_env_value(value)?;
        }
    }

    if let Some(api_key) = config
        .general_settings
        .e2b_sandbox_params
        .e2b_api_key
        .as_deref()
    {
        config.general_settings.e2b_sandbox_params.e2b_api_key = Some(expand_env_value(api_key)?);
    }
    for value in config.general_settings.e2b_sandbox_params.envs.values_mut() {
        *value = expand_env_value(value)?;
    }

    Ok(())
}

fn validate(config: &GatewayConfig) -> Result<(), GatewayError> {
    validate_required_surface(config)?;
    validate_model_entries(
        &config.model_list,
        config.general_settings.database_url.is_some(),
    )?;
    validate_adaptive_router_entries(&config.model_list)?;
    validate_mcp_servers(&config.mcp_servers)?;
    validate_agents(
        &config.agents,
        config.general_settings.sandbox_choice.as_deref(),
        &config.general_settings.e2b_sandbox_params,
    )?;
    Ok(())
}

fn validate_required_surface(config: &GatewayConfig) -> Result<(), GatewayError> {
    if config.model_list.is_empty()
        && config.mcp_servers.is_empty()
        && config.agents.is_empty()
        && config.general_settings.database_url.is_none()
    {
        return Err(GatewayError::InvalidConfig(
            "model_list, mcp_servers, agents, or general_settings.database_url must contain at least one entry".to_owned(),
        ));
    }
    Ok(())
}

fn validate_model_entries(
    entries: &[ModelEntry],
    has_database_url: bool,
) -> Result<(), GatewayError> {
    for entry in entries {
        if entry.model_name.trim().is_empty() {
            return Err(GatewayError::InvalidConfig(
                "model_name cannot be empty".to_owned(),
            ));
        }

        if !entry.litellm_params.model.contains('/') {
            return Err(GatewayError::InvalidConfig(format!(
                "model must include provider prefix (e.g. anthropic/...), got {}",
                entry.litellm_params.model
            )));
        }

        if entry.litellm_params.model == ADAPTIVE_ROUTER_MODEL {
            continue;
        }

        if entry
            .litellm_params
            .api_key
            .as_deref()
            .unwrap_or("")
            .is_empty()
            && !has_database_url
        {
            return Err(GatewayError::InvalidConfig(format!(
                "{} is missing litellm_params.api_key",
                entry.model_name
            )));
        }
    }
    Ok(())
}

fn validate_adaptive_router_entries(entries: &[ModelEntry]) -> Result<(), GatewayError> {
    for entry in entries {
        if entry.litellm_params.model != ADAPTIVE_ROUTER_MODEL {
            continue;
        }

        let router_config = entry.litellm_params.adaptive_router_config.as_ref().ok_or_else(|| {
            GatewayError::InvalidConfig(format!(
                "{} uses {ADAPTIVE_ROUTER_MODEL} but is missing litellm_params.adaptive_router_config",
                entry.model_name
            ))
        })?;

        if router_config.available_models.is_empty() {
            return Err(GatewayError::InvalidConfig(format!(
                "{}: adaptive_router_config.available_models cannot be empty",
                entry.model_name
            )));
        }

        let weight_sum = router_config.weights.quality + router_config.weights.cost;
        if (weight_sum - 1.0).abs() > 1e-6 {
            return Err(GatewayError::InvalidConfig(format!(
                "{}: adaptive_router_config.weights.quality + weights.cost must sum to 1.0, got {weight_sum}",
                entry.model_name
            )));
        }

        for available in &router_config.available_models {
            let target = entries.iter().find(|e| &e.model_name == available).ok_or_else(|| {
                GatewayError::InvalidConfig(format!(
                    "{}: adaptive_router_config.available_models references unknown model_name {available}",
                    entry.model_name
                ))
            })?;

            let preferences = target
                .model_info
                .as_ref()
                .and_then(|info| info.adaptive_router_preferences.as_ref())
                .ok_or_else(|| {
                    GatewayError::InvalidConfig(format!(
                        "{available}: must declare model_info.adaptive_router_preferences.quality_tier to be used by an adaptive router"
                    ))
                })?;

            if !(1..=3).contains(&preferences.quality_tier) {
                return Err(GatewayError::InvalidConfig(format!(
                    "{available}: adaptive_router_preferences.quality_tier must be 1, 2, or 3, got {}",
                    preferences.quality_tier
                )));
            }

            let has_cost = target
                .model_info
                .as_ref()
                .and_then(|info| info.input_cost_per_token)
                .is_some();
            if !has_cost {
                return Err(GatewayError::InvalidConfig(format!(
                    "{available}: must declare model_info.input_cost_per_token to be used by an adaptive router"
                )));
            }
        }
    }
    Ok(())
}
