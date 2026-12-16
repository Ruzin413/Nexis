//! Blocking OpenRouter client with streaming and the tool-calling loop.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Config;
use crate::error::{Error, map_status, redact};
use crate::key::ApiKey;
use crate::sse::SseParser;
use crate::types::{FunctionCall, Message, ToolCall, ToolDefinition, ToolExecutor, Usage};

const MAX_ERROR_BODY: u64 = 64 * 1024;
const MAX_STREAM_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MODELS_BODY: u64 = 8 * 1024 * 1024;
const READ_CHUNK: usize = 4096;
const DEFAULT_MODELS_URL: &str = "https://openrouter.ai/api/v1/models?supported_parameters=tools";

/// Something that happened while streaming a response.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A piece of assistant text, in order.
    Text(String),
    /// Usage and cost reported for one request.
    Usage(Usage),
}

/// Result of one `run` call.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    /// Final answer text from the last assistant message.
    pub text: String,
    /// Sum of usage and cost across all requests in the run.
    pub usage: Usage,
    /// Number of rounds that executed tool calls.
    pub tool_rounds: u32,
}

/// A model that supports tool calling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u64>,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [Message],
    #[serde(skip_serializing_if = "slice_is_empty")]
    tools: &'a [ToolDefinition],
    stream: bool,
    provider: ProviderRouting,
}

#[derive(Serialize)]
struct ProviderRouting {
    require_parameters: bool,
    data_collection: &'static str,
}

fn slice_is_empty<T>(items: &[T]) -> bool {
    items.is_empty()
}

fn build_agent(config: &Config) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(config.connect_timeout))
        .timeout_global(Some(config.request_timeout))
        .build()
        .into()
}

/// Run the conversation until the model answers without asking for tools.
///
/// Requests are streamed to `on_event`. Tool calls are executed through `executor`
/// and their results are appended to `messages` with their `tool_call_id`. The
/// assistant messages and tool results are added to `messages` so the caller can
/// keep the conversation going. No request is retried automatically.
#[allow(clippy::too_many_arguments)]
pub fn run(
    config: &Config,
    key: &ApiKey,
    messages: &mut Vec<Message>,
    tools: &[ToolDefinition],
    executor: &mut dyn ToolExecutor,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<RunSummary, Error> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    if config.model.trim().is_empty() {
        return Err(Error::Config {
            message: "No model is selected. Choose a model in Settings first.".to_owned(),
        });
    }
    if key.is_empty() {
        return Err(Error::BadKey);
    }

    let agent = build_agent(config);
    let mut total_usage = Usage::default();
    let mut tool_rounds: u32 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }

        let (text, tool_calls, round_usage) =
            stream_chat(config, key, messages, tools, &agent, on_event, cancel)?;
        total_usage.add(&round_usage);
        on_event(Event::Usage(round_usage));

        let content = if text.is_empty() {
            None
        } else {
            Some(text.clone())
        };
        messages.push(Message::assistant_with_tool_calls(
            content,
            tool_calls.clone(),
        ));

        if tool_calls.is_empty() {
            return Ok(RunSummary {
                text,
                usage: total_usage,
                tool_rounds,
            });
        }

        if tool_rounds >= config.max_tool_rounds {
            return Err(Error::TooManyRounds {
                limit: config.max_tool_rounds,
            });
        }
        tool_rounds += 1;

        for call in &tool_calls {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let result = run_tool_call(call, executor);
            messages.push(Message::tool(&call.id, result));
        }
    }
}

fn run_tool_call(call: &ToolCall, executor: &mut dyn ToolExecutor) -> String {
    if serde_json::from_str::<Value>(&call.function.arguments).is_err() {
        return serde_json::json!({
            "error": format!(
                "The arguments for tool '{}' were not valid JSON. Send valid JSON arguments.",
                call.function.name
            )
        })
        .to_string();
    }
    match executor.execute(call) {
        Ok(result) => result,
        Err(message) => serde_json::json!({ "error": message }).to_string(),
    }
}

#[derive(Debug, Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Option<Vec<StreamChoice>>,
    #[serde(default)]
    usage: Option<UsageWire>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: Option<StreamDelta>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<ToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct ToolCallDelta {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<FunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct FunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiError {
    #[serde(default, deserialize_with = "de_opt_u16")]
    code: Option<u16>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct UsageWire {
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens: Option<u64>,
    #[serde(default)]
    total_tokens: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    cost: Option<f64>,
}

impl UsageWire {
    fn into_usage(self) -> Usage {
        let prompt_tokens = self.prompt_tokens.unwrap_or(0);
        let completion_tokens = self.completion_tokens.unwrap_or(0);
        Usage {
            prompt_tokens,
            completion_tokens,
            total_tokens: self
                .total_tokens
                .unwrap_or(prompt_tokens + completion_tokens),
            cost: self.cost.unwrap_or(0.0),
        }
    }
}

#[derive(Debug, Default)]
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

fn de_opt_u16<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(number)) => number.as_u64().and_then(|n| u16::try_from(n).ok()),
        Some(Value::String(text)) => text.trim().parse::<u16>().ok(),
        _ => None,
    })
}

fn de_opt_f64<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    })
}

fn stream_chat(
    config: &Config,
    key: &ApiKey,
    messages: &[Message],
    tools: &[ToolDefinition],
    agent: &ureq::Agent,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<(String, Vec<ToolCall>, Usage), Error> {
    let request = ChatRequest {
        model: &config.model,
        messages,
        tools,
        stream: true,
        provider: ProviderRouting {
            require_parameters: true,
            data_collection: if config.deny_data_collection {
                "deny"
            } else {
                "allow"
            },
        },
    };
    let body = serde_json::to_string(&request).map_err(|_| Error::Config {
        message: "Could not encode the request for OpenRouter.".to_owned(),
    })?;
    let authorization = format!("Bearer {}", key.expose_secret());

    let mut response = agent
        .post(&config.endpoint)
        .header("Authorization", authorization.as_str())
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .send(body.as_str())
        .map_err(map_send_error)?;

    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_retry_after);
    if status != 200 {
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_ERROR_BODY)
            .read_to_string()
            .unwrap_or_default();
        let message = extract_error_message(&body);
        return Err(map_status(
            status,
            retry_after,
            &message,
            key.expose_secret(),
        ));
    }

    read_stream(response, key.expose_secret(), on_event, cancel)
}

fn read_stream(
    mut response: ureq::http::Response<ureq::Body>,
    key: &str,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<(String, Vec<ToolCall>, Usage), Error> {
    let mut parser = SseParser::new();
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(MAX_STREAM_BYTES)
        .reader();
    let mut buffer = [0u8; READ_CHUNK];
    let mut text = String::new();
    let mut tool_parts: BTreeMap<usize, ToolCallBuilder> = BTreeMap::new();
    let mut usage = Usage::default();
    let mut saw_event = false;
    let mut raw = Vec::new();

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => return Err(map_read_error(&error)),
        };
        let chunk = &buffer[..read];
        if !saw_event && raw.len() < MAX_ERROR_BODY as usize {
            let room = MAX_ERROR_BODY as usize - raw.len();
            raw.extend_from_slice(&chunk[..chunk.len().min(room)]);
        }
        let events = parser.push(chunk);
        if !events.is_empty() {
            saw_event = true;
            raw.clear();
        }
        for data in events {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            handle_stream_data(&data, key, &mut text, &mut tool_parts, &mut usage, on_event)?;
        }
        if parser.is_done() {
            break;
        }
    }

    if !parser.is_done() {
        for data in parser.finish() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if !data.is_empty() {
                saw_event = true;
            }
            handle_stream_data(&data, key, &mut text, &mut tool_parts, &mut usage, on_event)?;
        }
    }

    if !saw_event {
        if let Some(error) = error_from_json_body(&raw, key) {
            return Err(error);
        }
        return Err(Error::InvalidResponse {
            message: "OpenRouter returned an empty response.".to_owned(),
        });
    }

    let tool_calls = tool_parts
        .into_values()
        .map(|part| ToolCall {
            id: part.id,
            kind: "function".to_owned(),
            function: FunctionCall {
                name: part.name,
                arguments: part.arguments,
            },
        })
        .collect();
    Ok((text, tool_calls, usage))
}

fn handle_stream_data(
    data: &str,
    key: &str,
    text: &mut String,
    tool_parts: &mut BTreeMap<usize, ToolCallBuilder>,
    usage: &mut Usage,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), Error> {
    let chunk: StreamChunk = serde_json::from_str(data).map_err(|_| Error::InvalidResponse {
        message: "OpenRouter sent a stream chunk that was not valid JSON.".to_owned(),
    })?;

    if let Some(error) = chunk.error {
        return Err(map_stream_error(error, key));
    }
    if let Some(error) = chunk
        .choices
        .as_ref()
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.error.clone())
    {
        return Err(map_stream_error(error, key));
    }
    if let Some(chunk_usage) = chunk.usage {
        *usage = chunk_usage.into_usage();
    }
    let Some(choice) = chunk.choices.and_then(|choices| choices.into_iter().next()) else {
        return Ok(());
    };
    let Some(delta) = choice.delta else {
        return Ok(());
    };
    if let Some(content) = delta.content
        && !content.is_empty()
    {
        text.push_str(&content);
        on_event(Event::Text(content));
    }
    if let Some(calls) = delta.tool_calls {
        for (position, call) in calls.into_iter().enumerate() {
            let index = call.index.unwrap_or(position);
            let part = tool_parts.entry(index).or_default();
            if let Some(id) = call.id.filter(|id| !id.is_empty()) {
                part.id = id;
            }
            if let Some(function) = call.function {
                if let Some(name) = function.name.filter(|name| !name.is_empty()) {
                    part.name.push_str(&name);
                }
                if let Some(arguments) = function.arguments {
                    part.arguments.push_str(&arguments);
                }
            }
        }
    }
    Ok(())
}

fn error_from_json_body(raw: &[u8], key: &str) -> Option<Error> {
    let value: Value = serde_json::from_slice(raw).ok()?;
    let error_value = value.get("error")?;
    let error: ApiError = serde_json::from_value(error_value.clone()).ok()?;
    Some(map_stream_error(error, key))
}

fn map_stream_error(error: ApiError, key: &str) -> Error {
    let message = error.message.unwrap_or_default();
    match error.code {
        Some(code) => map_status(code, None, &message, key),
        None => {
            let message = if message.trim().is_empty() {
                "the model provider stopped responding.".to_owned()
            } else {
                redact(&message, key)
            };
            Error::StreamError { message }
        }
    }
}

fn parse_retry_after(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok()
}

fn extract_error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        if let Some(message) = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .filter(|message| !message.trim().is_empty())
        {
            return message.to_owned();
        }
        if let Some(message) = value
            .get("message")
            .and_then(Value::as_str)
            .filter(|message| !message.trim().is_empty())
        {
            return message.to_owned();
        }
        if let Some(message) = value
            .get("detail")
            .and_then(Value::as_str)
            .filter(|message| !message.trim().is_empty())
        {
            return message.to_owned();
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "no details were given.".to_owned()
    } else {
        trimmed.chars().take(500).collect()
    }
}

fn map_send_error(error: ureq::Error) -> Error {
    match error {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => Error::NoConnection,
        ureq::Error::Timeout(_) => Error::Timeout,
        ureq::Error::Io(error) => map_io_error(&error),
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => Error::Config {
            message: "The OpenRouter endpoint URL in Settings is not valid.".to_owned(),
        },
        ureq::Error::StatusCode(status) => Error::Server {
            status,
            message: "unexpected HTTP status.".to_owned(),
        },
        _ => Error::NoConnection,
    }
}

fn map_read_error(error: &std::io::Error) -> Error {
    map_io_error(error)
}

fn map_io_error(error: &std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Error::Timeout,
        std::io::ErrorKind::ConnectionRefused
        | std::io::ErrorKind::ConnectionAborted
        | std::io::ErrorKind::HostUnreachable
        | std::io::ErrorKind::NetworkUnreachable => Error::NoConnection,
        _ => Error::ConnectionLost,
    }
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<ModelWire>,
}

#[derive(Debug, Deserialize)]
struct ModelWire {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    context_length: Option<u64>,
    #[serde(default)]
    supported_parameters: Option<Vec<String>>,
}

/// List models that support tool calling.
pub fn list_models(config: &Config) -> Result<Vec<ModelInfo>, Error> {
    let url = models_url(&config.endpoint);
    let agent = build_agent(config);
    let mut response = agent
        .get(&url)
        .header("Accept", "application/json")
        .call()
        .map_err(map_send_error)?;

    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_retry_after);
    if status != 200 {
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_ERROR_BODY)
            .read_to_string()
            .unwrap_or_default();
        let message = extract_error_message(&body);
        return Err(map_status(status, retry_after, &message, ""));
    }

    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_MODELS_BODY)
        .read_to_string()
        .map_err(map_send_error)?;
    let parsed: ModelsResponse =
        serde_json::from_str(&body).map_err(|_| Error::InvalidResponse {
            message: "OpenRouter sent a model list that could not be read.".to_owned(),
        })?;

    Ok(parsed
        .data
        .into_iter()
        .filter(|model| {
            model
                .supported_parameters
                .as_ref()
                .is_none_or(|parameters| parameters.iter().any(|parameter| parameter == "tools"))
        })
        .map(|model| ModelInfo {
            name: model.name.unwrap_or_else(|| model.id.clone()),
            id: model.id,
            context_length: model.context_length,
        })
        .collect())
}

fn models_url(endpoint: &str) -> String {
    match endpoint
        .trim_end_matches('/')
        .strip_suffix("/chat/completions")
    {
        Some(base) => format!("{base}/models?supported_parameters=tools"),
        None => DEFAULT_MODELS_URL.to_owned(),
    }
}
