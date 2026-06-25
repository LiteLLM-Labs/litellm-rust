use std::{collections::HashMap, sync::Arc};

use axum::http::HeaderMap;

use crate::{
    errors::GatewayError,
    sdk::{
        router::Deployment,
        types::{MessagesRequest, ResponsesRequest},
    },
};

pub struct ProviderRequest {
    pub body: Vec<u8>,
    pub headers: HeaderMap,
    pub stream: bool,
}

/// Translation contract between an upstream provider and the gateway. Each
/// endpoint method takes a fully typed request body — there is no untyped
/// `serde_json::Value` boundary into provider code. Providers implement only
/// the endpoint methods they speak; unrelated endpoints fall through to the
/// default `UnsupportedEndpoint` error so misroutes surface clearly.
pub trait Transformation: Send + Sync + 'static {
    fn provider_id(&self) -> &'static str;

    fn transform_messages_request(
        &self,
        _body: MessagesRequest,
        _deployment: &Deployment,
        _inbound_headers: &HeaderMap,
    ) -> Result<ProviderRequest, GatewayError> {
        Err(GatewayError::UnsupportedEndpoint {
            provider_id: self.provider_id().to_owned(),
            endpoint: "/v1/messages",
        })
    }

    fn transform_responses_request(
        &self,
        _body: ResponsesRequest,
        _deployment: &Deployment,
        _inbound_headers: &HeaderMap,
    ) -> Result<ProviderRequest, GatewayError> {
        Err(GatewayError::UnsupportedEndpoint {
            provider_id: self.provider_id().to_owned(),
            endpoint: "/v1/responses",
        })
    }

    fn transform_response_headers(&self, upstream: &HeaderMap, stream: bool) -> HeaderMap;
}

#[derive(Clone)]
pub struct Provider {
    pub handler: Arc<dyn Transformation>,
    pub default_api_base: String,
}

#[derive(Default)]
pub struct ProviderRegistry {
    providers: HashMap<String, Provider>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        id: &'static str,
        default_api_base: &'static str,
        handler: impl Transformation,
    ) {
        self.providers.insert(
            id.to_owned(),
            Provider {
                handler: Arc::new(handler),
                default_api_base: default_api_base.to_owned(),
            },
        );
    }

    pub fn get(&self, id: &str) -> Option<Provider> {
        self.providers.get(id).cloned()
    }
}

impl std::fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderRegistry")
            .field("providers", &self.providers.keys().collect::<Vec<_>>())
            .finish()
    }
}
