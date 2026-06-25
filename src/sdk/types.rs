//! Typed request/response shapes that cross the SDK (translation-layer)
//! boundary. This is the **only** module under `src/sdk/` allowed to mention
//! `serde_json::Value` — the rest of the SDK must operate on the typed
//! structs declared here so translation bugs surface at compile time, not at
//! the upstream provider.
//!
//! See "Core SDK typing" in `CODING_STANDARDS.md`. The CI check
//! `scripts/check_sdk_typing.py` enforces the allow-list.

use serde::{Deserialize, Serialize};

/// Opaque container for request fields the translation layer does not
/// inspect. Unknown / future provider fields ride along here and get
/// serialized back to the upstream verbatim. Translation code must never
/// reach inside.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Passthrough(serde_json::Map<String, serde_json::Value>);

impl Passthrough {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Typed body for the `/v1/messages` Anthropic-style endpoint. Only the
/// fields the translation layer needs to read or rewrite are surfaced as
/// concrete fields; everything else flows through `passthrough` untouched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagesRequest {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    #[serde(flatten)]
    pub passthrough: Passthrough,
}

/// Typed body for the `/v1/responses` OpenAI-Responses-style endpoint. Kept
/// separate from `MessagesRequest` so the two protocols can never be mixed
/// up by accident — the two shapes will diverge as richer translation
/// arrives.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponsesRequest {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    #[serde(flatten)]
    pub passthrough: Passthrough,
}
