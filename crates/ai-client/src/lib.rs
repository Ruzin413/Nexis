//! OpenRouter client: blocking requests, streaming, tool loop and key storage.
//! Other OpenAI-compatible endpoints work too; see [`Config`].
//!
//! The key never appears in errors or `Debug` output, is marked sensitive in
//! the request so ureq's logs leave it out, and is never sent on a redirect.
//! ureq's `TRACE` log level prints raw wire data, so the app must not enable
//! it for `ureq` or `ureq_proto`.
//!
//! See Plan.md, section 6 "AI connection (OpenRouter)".

mod client;
mod config;
mod error;
mod key;
mod sse;
mod types;

pub use client::{Event, ModelInfo, RunSummary, list_models, run};
pub use config::{
    Config, DEFAULT_CONNECT_TIMEOUT, DEFAULT_ENDPOINT, DEFAULT_IDLE_TIMEOUT,
    DEFAULT_MAX_TOOL_ROUNDS,
};
pub use error::Error;
pub use key::{ApiKey, KEYRING_SERVICE, KEYRING_USER};
pub use sse::SseParser;
pub use types::{
    FunctionCall, FunctionDefinition, Message, Role, ToolCall, ToolDefinition, ToolExecutor, Usage,
};
