//! Settings for the connection to OpenRouter or another compatible endpoint.

use std::net::IpAddr;
use std::time::Duration;

use crate::error::Error;

pub const DEFAULT_ENDPOINT: &str = "https://openrouter.ai/api/v1/chat/completions";
pub const DEFAULT_MAX_TOOL_ROUNDS: u32 = 20;
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// OpenRouter sends keep-alive comments while a model thinks, so a healthy
/// stream is never silent this long.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Chat completions endpoint. The models list URL is derived from it.
    /// Must be `https://`; plain `http://` is accepted only for localhost.
    pub endpoint: String,
    /// Model slug, for example `openai/gpt-4o-mini`.
    pub model: String,
    /// Rounds of tool calls the model may make in one run.
    pub max_tool_rounds: u32,
    /// Timeout for resolving the host and opening the connection.
    pub connect_timeout: Duration,
    /// Longest silence from the server while waiting for or reading a
    /// response. A stream that keeps sending is never cut off, however long.
    pub idle_timeout: Duration,
    /// Ask OpenRouter to route only to providers that do not collect data.
    /// Only sent to OpenRouter.
    pub deny_data_collection: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.to_owned(),
            model: String::new(),
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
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

    /// True if the endpoint is OpenRouter, which takes the `provider` routing
    /// options. Other endpoints never receive them.
    pub fn is_openrouter(&self) -> bool {
        check_endpoint(&self.endpoint).is_ok_and(|kind| kind == EndpointKind::OpenRouter)
    }

    /// Checks the endpoint URL without connecting.
    pub fn check_endpoint(&self) -> Result<(), Error> {
        check_endpoint(&self.endpoint).map(|_| ())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndpointKind {
    OpenRouter,
    Other,
}

fn bad_endpoint(reason: &str) -> Error {
    Error::Config {
        message: format!("The endpoint URL in Settings {reason}"),
    }
}

pub(crate) fn check_endpoint(endpoint: &str) -> Result<EndpointKind, Error> {
    let uri: ureq::http::Uri = endpoint
        .trim()
        .parse()
        .map_err(|_| bad_endpoint("is not a valid URL."))?;
    let authority = uri
        .authority()
        .ok_or_else(|| bad_endpoint("has no host name."))?;
    if authority.as_str().contains('@') {
        return Err(bad_endpoint("must not contain a user name or password."));
    }
    let host = authority.host().to_ascii_lowercase();
    match uri.scheme_str() {
        Some("https") => {}
        Some("http") if is_loopback(&host) => {}
        Some("http") => {
            return Err(bad_endpoint(
                "must start with https://. Plain http:// is allowed only for localhost.",
            ));
        }
        _ => return Err(bad_endpoint("must start with https://.")),
    }
    if host == "openrouter.ai" || host.ends_with(".openrouter.ai") {
        Ok(EndpointKind::OpenRouter)
    } else {
        Ok(EndpointKind::Other)
    }
}

fn is_loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost" || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        use EndpointKind::*;
        let ok = [
            ("https://openrouter.ai/api/v1/chat/completions", OpenRouter),
            ("https://OpenRouter.ai/api/v1/chat/completions", OpenRouter),
            (
                "https://eu.openrouter.ai/api/v1/chat/completions",
                OpenRouter,
            ),
            ("https://api.example.com/v1/chat/completions", Other),
            ("http://localhost:11434/v1/chat/completions", Other),
            ("http://127.0.0.1:8080/v1/chat/completions", Other),
            ("http://127.5.0.1/v1/chat/completions", Other),
            ("http://[::1]:8080/v1/chat/completions", Other),
        ];
        for (url, kind) in ok {
            assert_eq!(check_endpoint(url).ok(), Some(kind), "{url}");
        }
        let bad = [
            "http://openrouter.ai/api/v1/chat/completions",
            "http://example.com/v1/chat/completions",
            "http://localhost.example.com/v1",
            "http://192.168.1.10:8080/v1/chat/completions",
            "ftp://openrouter.ai/api",
            "openrouter.ai/api/v1/chat/completions",
            "https://user:pass@openrouter.ai/api/v1/chat/completions",
            "",
            "not a url",
        ];
        for url in bad {
            assert!(check_endpoint(url).is_err(), "{url}");
        }
        assert_eq!(
            check_endpoint("https://openrouter.ai.evil.com/api/v1/chat/completions"),
            Ok(Other)
        );
    }
}
