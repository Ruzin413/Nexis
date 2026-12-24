//! AI client: blocking requests, streaming, the tool loop and key storage,
//! for OpenRouter and the other services in [`Provider`].
//!
//! The key never appears in errors or `Debug` output, is marked sensitive in
//! the request so ureq's logs leave it out, is never sent on a redirect, and
//! is only sent to the host it was saved for. ureq's `TRACE` log level
//! prints raw wire data, so the app must not enable it for `ureq` or
//! `ureq_proto`.
//!
//! See Plan.md, section 6 "AI connection".

mod anthropic;
mod client;
mod config;
mod error;
mod guard;
mod key;
mod oauth;
mod openai;
mod paint;
mod photos;
mod pictures;
mod price;
mod provider;
mod routing;
mod sha256;
mod sse;
mod types;
mod web;

pub use client::{Event, ModelInfo, Retrying, RunSummary, list_models, list_runners, run};
pub use config::{
    Config, DEFAULT_ANSWER_TOKENS, DEFAULT_CONNECT_TIMEOUT, DEFAULT_IDLE_TIMEOUT,
    DEFAULT_MAX_OUTPUT_TOKENS, DEFAULT_MAX_TOOL_ROUNDS, DEFAULT_RETRIES, DEFAULT_RETRY_PAUSE,
};
pub use error::{Error, NoRunner};
pub use guard::Money;
pub use key::{ApiKey, KEYRING_SERVICE, KEYRING_USER};
pub use oauth::{SIGN_IN_TIMEOUT, SignIn};
pub use paint::{
    PAINT_SERVICES, PaintModel, PaintService, Painted, paint, paint_models, paint_service,
    usual_paint_model,
};
pub use photos::{
    FoundPhotos, LARGEST_PICTURE, License, Photo, PhotoService, PhotoWish, find_photos, is_fitting,
    is_picture, photo_picture, photo_preview, photos_for,
};
pub use provider::{
    AnswerLimit, DEFAULT_PROVIDER, Format, KeyHeader, KeyNeed, Listing, PRESET_IDS, Provider,
    StreamUsage, normalize_base_url,
};
pub use routing::{Routing, Runner, RunnerChoice, RunnerOffer, Wish};
/// For callers that read and write the JSON this crate's types use.
pub use serde_json;
pub use sha256::fingerprint;
pub use sse::SseParser;
pub use types::{
    FunctionCall, FunctionDefinition, Message, Role, Thinking, ToolCall, ToolDefinition,
    ToolExecutor, Usage,
};
pub use web::{MOST_SEARCHES, Page, Searched, USUAL_SEARCHES, WebOffer, WebSearch, web_offer};
