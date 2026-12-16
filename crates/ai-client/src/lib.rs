//! OpenRouter client: blocking requests, streaming, tool loop and key storage.
//!
//! See Plan.md, section 6 "AI connection (OpenRouter)".

mod client;
mod config;
mod error;
mod key;
mod sse;
mod types;

pub use client::{Event, ModelInfo, RunSummary, list_models, run};
pub use config::{Config, DEFAULT_ENDPOINT, DEFAULT_MAX_TOOL_ROUNDS};
pub use error::Error;
pub use key::{ApiKey, KEYRING_SERVICE, KEYRING_USER};
pub use sse::SseParser;
pub use types::{
    FunctionCall, FunctionDefinition, Message, Role, ToolCall, ToolDefinition, ToolExecutor, Usage,
};
