//! Settings for the OpenRouter connection.

use std::time::Duration;

pub const DEFAULT_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
pub const DEFAULT_MAX_TOOL_ROUNDS: u32 = 20;
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Chat completions endpoint. The models list URL is derived from it.
    pub endpoint: String,
    /// OpenRouter model slug, for example `openai/gpt-4o-mini`.
    pub model: String,
    /// Maximum number of rounds that run tools before the run stops with an error.
    pub max_tool_rounds: u32,
    /// Timeout for opening the connection.
    pub connect_timeout: Duration,
    /// Timeout for the whole request, including reading a streamed response.
    pub request_timeout: Duration,
    /// Ask OpenRouter to route only to providers that do not collect data.
    pub deny_data_collection: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.to_owned(),
            model: String::new(),
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            deny_data_collection: true,
        }
    }
}

impl Config {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            ..Self::default()
        }
    }
}
