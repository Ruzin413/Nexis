//! Settings for one connection: the service, the model and the limits.

use std::time::Duration;

use crate::error::Error;
use crate::guard::Money;
use crate::provider::{Format, Provider, is_loopback};
use crate::routing::RunnerChoice;
use crate::web::WebSearch;

pub const DEFAULT_MAX_TOOL_ROUNDS: u32 = 20;
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// OpenRouter sends keep-alive comments while a model thinks, so a healthy
/// stream is never silent this long.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
/// How often a request that a service turned away for the moment is sent
/// again by itself.
pub const DEFAULT_RETRIES: u32 = 3;
/// The first pause before that, when the service does not say how long to
/// wait. Each further pause is twice as long.
pub const DEFAULT_RETRY_PAUSE: Duration = Duration::from_secs(5);
/// Longest answer asked for, thinking included, unless the user chooses
/// another.
pub const DEFAULT_ANSWER_TOKENS: u32 = 16_000;
/// The same for Anthropic when the model's own limit is not known: it refuses
/// more than that.
pub const DEFAULT_MAX_OUTPUT_TOKENS: u32 = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The service, its address and what it accepts.
    pub provider: Provider,
    /// Model id, for example `openai/gpt-4o-mini`.
    pub model: String,
    /// Rounds of tool calls the model may make in one run.
    pub max_tool_rounds: u32,
    /// Timeout for resolving the host and opening the connection.
    pub connect_timeout: Duration,
    /// Longest silence from the server while waiting for or reading a
    /// response. A stream that keeps sending is never cut off, however long.
    pub idle_timeout: Duration,
    /// Ask the service to pass requests only to companies that do not collect
    /// data.
    /// Only sent where the provider has privacy routing.
    pub deny_data_collection: bool,
    /// Who runs the model, where the service passes requests on.
    pub runners: RunnerChoice,
    /// The longest answer in tokens, thinking included where the service
    /// counts it.
    pub max_output_tokens: u32,
    /// How often one request is sent again after a short limit or while the
    /// model is briefly unavailable. Never after words have arrived.
    pub retries: u32,
    pub retry_pause: Duration,
    /// The model can see pictures, so tools may show it some.
    pub pictures: bool,
    /// The model may search the web, where the service does that.
    pub web: Option<WebSearch>,
    /// What one run may cost.
    pub money: Option<Money>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: Provider::openrouter(),
            model: String::new(),
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            deny_data_collection: true,
            runners: RunnerChoice::default(),
            max_output_tokens: DEFAULT_ANSWER_TOKENS,
            money: None,
            retries: DEFAULT_RETRIES,
            retry_pause: DEFAULT_RETRY_PAUSE,
            pictures: false,
            web: None,
        }
    }
}

impl Config {
    /// OpenRouter with this model.
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            ..Self::default()
        }
    }

    pub fn for_provider(provider: Provider, model: impl Into<String>) -> Self {
        let max_output_tokens = match provider.format {
            Format::Anthropic => DEFAULT_MAX_OUTPUT_TOKENS,
            Format::OpenAi => DEFAULT_ANSWER_TOKENS,
        };
        Self {
            max_output_tokens,
            provider,
            model: model.into(),
            ..Self::default()
        }
    }
}

fn bad_endpoint(reason: &str) -> Error {
    Error::Config {
        message: format!("The service address {reason}"),
    }
}

/// Accepts `https://` addresses, and plain `http://` only for this PC.
pub(crate) fn check_endpoint(endpoint: &str) -> Result<(), Error> {
    let uri: ureq::http::Uri = endpoint
        .trim()
        .parse()
        .map_err(|_| bad_endpoint("is not a valid web address."))?;
    let authority = uri
        .authority()
        .ok_or_else(|| bad_endpoint("has no host name."))?;
    if authority.as_str().contains('@') {
        return Err(bad_endpoint("must not contain a user name or password."));
    }
    let host = authority.host().to_ascii_lowercase();
    match uri.scheme_str() {
        Some("https") => Ok(()),
        Some("http") if is_loopback(&host) => Ok(()),
        Some("http") => Err(bad_endpoint(
            "must start with https://. Plain http:// is allowed only for this PC (localhost).",
        )),
        _ => Err(bad_endpoint("must start with https://.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        let ok = [
            "https://openrouter.ai/api/v1",
            "https://OpenRouter.ai/api/v1",
            "https://api.example.com/v1",
            "http://localhost:11434/v1",
            "http://127.0.0.1:8080/v1",
            "http://127.5.0.1/v1",
            "http://[::1]:8080/v1",
        ];
        for url in ok {
            assert!(check_endpoint(url).is_ok(), "{url}");
        }
        let bad = [
            "http://openrouter.ai/api/v1",
            "http://example.com/v1",
            "http://localhost.example.com/v1",
            "http://192.168.1.10:8080/v1",
            "ftp://openrouter.ai/api",
            "openrouter.ai/api/v1",
            "https://user:pass@openrouter.ai/api/v1",
            "",
            "not a url",
        ];
        for url in bad {
            assert!(check_endpoint(url).is_err(), "{url}");
        }
    }
}
