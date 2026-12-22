//! Blocking client with streaming and the tool-calling loop.
//!
//! Each request runs on its own thread and hands bytes over a channel, so
//! cancelling works while the request is still waiting for the network: the
//! caller returns at once and the thread closes the connection as soon as
//! its current read ends. Closing the connection is what stops generation
//! (and billing) at providers that support it.
//!
//! The loop, cancelling, errors and usage are shared; [`crate::openai`] and
//! [`crate::anthropic`] know their request and stream formats.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, check_endpoint};
use crate::error::{Error, map_status, redact};
use crate::key::ApiKey;
use crate::provider::{Format, KeyHeader, KeyNeed, Listing};
use crate::sse::SseParser;
use crate::types::{Message, ToolCall, ToolDefinition, ToolExecutor, Usage};
use crate::{anthropic, openai};

const MAX_ERROR_BODY: usize = 64 * 1024;
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
const MAX_JSON_BODY: usize = 8 * 1024 * 1024;
const READ_CHUNK: usize = 8192;
/// How often a waiting caller looks at the cancel flag.
const POLL: Duration = Duration::from_millis(25);
/// Chunks in flight between the request thread and the caller.
const CHANNEL_DEPTH: usize = 64;
/// Pages of a paged model list read at most.
const MAX_MODEL_PAGES: usize = 20;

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

/// A model in a service's list. Every field but the id is optional, because
/// services say different amounts about their models.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u64>,
    /// US dollars per prompt token, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_price: Option<f64>,
    /// US dollars per completion token, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_price: Option<f64>,
    /// Whether the model can use tools, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    /// The longest answer the model can give, in tokens, when the service
    /// says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
}

impl ModelInfo {
    /// A model known only by its id.
    pub fn bare(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            context_length: None,
            prompt_price: None,
            completion_price: None,
            tools: None,
            max_output: None,
        }
    }

    /// True when both prices are known to be zero, or OpenRouter marks the
    /// model as a free variant.
    pub fn is_free(&self) -> bool {
        self.id.ends_with(":free")
            || (self.prompt_price == Some(0.0) && self.completion_price == Some(0.0))
    }
}

pub(crate) type Headers = Vec<(&'static str, ureq::http::HeaderValue)>;

fn build_agent(config: &Config) -> ureq::Agent {
    // No overall deadline: a long answer that keeps arriving is healthy.
    // Silence is caught per read. Redirects are never followed, so neither
    // the key nor the document text can be sent on to another address.
    // The request thread's own reads give up a little after the caller has,
    // so an abandoned thread always ends.
    let idle = config.idle_timeout + Duration::from_secs(5);
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_resolve(Some(config.connect_timeout))
        .timeout_connect(Some(config.connect_timeout))
        .timeout_per_read(Some(idle))
        .timeout_per_write(Some(idle))
        .build()
        .into()
}

/// Run the conversation until the model answers without asking for tools.
///
/// Requests are streamed to `on_event`. Tool calls are executed through
/// `executor`. Every assistant message and every tool result is appended to
/// `messages`, so the caller can continue the conversation. When the run
/// stops early (round limit or cancel between tools) each tool call that did
/// not run still gets a result saying why, so `messages` stays valid. A
/// request that fails or is cancelled adds nothing. No request is retried.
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
    check_endpoint(&config.provider.base_url)?;
    let headers = request_headers(config, key)?;
    let url = config.provider.chat_url();

    let agent = build_agent(config);
    let mut total_usage = Usage::default();
    let mut tool_rounds: u32 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }

        let (body, stream): (String, Box<dyn Stream>) = match config.provider.format {
            Format::OpenAi => (
                openai::request_body(config, messages, tools)?,
                Box::new(openai::RoundState::new(tool_rounds)),
            ),
            Format::Anthropic => (
                anthropic::request_body(config, messages, tools)?,
                Box::new(anthropic::Answer::new(tool_rounds)),
            ),
        };
        let round = chat(
            &agent,
            config,
            &url,
            &headers,
            body,
            stream,
            key.expose_secret(),
            on_event,
            cancel,
        )
        .map_err(|error| {
            if tools.is_empty() {
                error
            } else {
                tools_refused(error)
            }
        })?;
        total_usage.add(&round.usage);
        on_event(Event::Usage(round.usage));

        let content = if round.text.is_empty() && !round.tool_calls.is_empty() {
            None
        } else {
            Some(round.text.clone())
        };
        messages.push(Message::assistant_with_tool_calls(
            content,
            round.tool_calls.clone(),
        ));

        if round.tool_calls.is_empty() {
            return Ok(RunSummary {
                text: round.text,
                usage: total_usage,
                tool_rounds,
            });
        }

        if tool_rounds >= config.max_tool_rounds {
            let note = format!(
                "Not run: the limit of {} rounds of tool calls was reached.",
                config.max_tool_rounds
            );
            push_not_run(messages, &round.tool_calls, &note);
            return Err(Error::TooManyRounds {
                limit: config.max_tool_rounds,
            });
        }
        tool_rounds += 1;

        for (done, call) in round.tool_calls.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                push_not_run(
                    messages,
                    &round.tool_calls[done..],
                    "Not run: the user stopped the request.",
                );
                return Err(Error::Cancelled);
            }
            let result = run_tool_call(call, executor);
            messages.push(Message::tool(&call.id, result));
        }
    }
}

/// A request that offered tools and was rejected because of them: services
/// say so in their own words, which mention tools or functions.
fn tools_refused(error: Error) -> Error {
    let message = match &error {
        Error::BadRequest { message, .. } | Error::NotFound { message } => message,
        _ => return error,
    };
    let lower = message.to_lowercase();
    if lower.contains("tool") || lower.contains("function") {
        Error::ToolsRefused {
            message: message.clone(),
        }
    } else {
        error
    }
}

fn push_not_run(messages: &mut Vec<Message>, calls: &[ToolCall], note: &str) {
    let content = serde_json::json!({ "error": note }).to_string();
    for call in calls {
        messages.push(Message::tool(&call.id, content.clone()));
    }
}

/// The version of Anthropic's API the requests are written for.
pub(crate) const ANTHROPIC_VERSION: &str = "2026-10-21";

/// The key and format headers for the service. The key is sent only where
/// the service takes one, and only to the host it was saved for.
pub(crate) fn request_headers(config: &Config, key: &ApiKey) -> Result<Headers, Error> {
    let provider = &config.provider;
    let mut headers = Headers::new();
    if provider.format == Format::Anthropic {
        headers.push((
            "anthropic-version",
            ureq::http::HeaderValue::from_static(ANTHROPIC_VERSION),
        ));
    }
    let send_key = match provider.key_need {
        KeyNeed::None => false,
        KeyNeed::Optional => !key.is_empty(),
        KeyNeed::Required if key.is_empty() => return Err(Error::MissingKey),
        KeyNeed::Required => true,
    };
    if !send_key {
        return Ok(headers);
    }
    let host = provider.host().ok_or_else(|| Error::Config {
        message: "The service address is not valid.".to_owned(),
    })?;
    if let Some(key_host) = key.host()
        && key_host != host
    {
        return Err(Error::KeyForOtherHost {
            key_host: key_host.to_owned(),
            host,
        });
    }
    let (name, text) = match provider.key_header {
        KeyHeader::Bearer => ("Authorization", format!("Bearer {}", key.expose_secret())),
        KeyHeader::XApiKey => ("x-api-key", key.expose_secret().to_owned()),
    };
    let mut value = ureq::http::HeaderValue::from_str(&text).map_err(|_| Error::Config {
        message:
            "The API key contains characters that are not allowed. Enter it again in Settings."
                .to_owned(),
    })?;
    value.set_sensitive(true);
    headers.push((name, value));
    Ok(headers)
}

fn run_tool_call(call: &ToolCall, executor: &mut dyn ToolExecutor) -> String {
    let error = |message: String| serde_json::json!({ "error": message }).to_string();
    if call.function.name.trim().is_empty() {
        return error("The tool call had no tool name.".to_owned());
    }
    if serde_json::from_str::<Value>(&call.function.arguments).is_err() {
        return error(format!(
            "The arguments for tool '{}' were not valid JSON. Send valid JSON arguments.",
            call.function.name
        ));
    }
    match executor.execute(call) {
        Ok(result) => result,
        Err(message) => error(message),
    }
}

// ---------------------------------------------------------------------------
// The request thread

enum Wire {
    Head {
        status: u16,
        retry_after: Option<u64>,
        json: bool,
    },
    Bytes(Vec<u8>),
    End,
    Failed(Error),
}

enum Method {
    Get,
    Post(String),
}

/// Sets the stop flag when the caller is done with a request, for any reason.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Connection {
    rx: Receiver<Wire>,
    _stop: StopOnDrop,
}

fn start_request(
    agent: &ureq::Agent,
    url: &str,
    headers: &Headers,
    method: Method,
) -> Result<Connection, Error> {
    let (tx, rx) = mpsc::sync_channel(CHANNEL_DEPTH);
    let stop = Arc::new(AtomicBool::new(false));
    let agent = agent.clone();
    let url = url.to_owned();
    let headers = headers.clone();
    let thread_stop = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("ai-request".to_owned())
        .spawn(move || request_thread(agent, url, headers, method, thread_stop, tx))
        .map_err(|_| Error::Config {
            message: "Could not start the network task.".to_owned(),
        })?;
    Ok(Connection {
        rx,
        _stop: StopOnDrop(stop),
    })
}

fn request_thread(
    agent: ureq::Agent,
    url: String,
    headers: Headers,
    method: Method,
    stop: Arc<AtomicBool>,
    tx: SyncSender<Wire>,
) {
    let result = match method {
        Method::Get => {
            let mut request = agent.get(&url).header("Accept", "application/json");
            for (name, value) in headers {
                request = request.header(name, value);
            }
            request.call()
        }
        Method::Post(body) => {
            let mut request = agent
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Accept", "text/event-stream");
            for (name, value) in headers {
                request = request.header(name, value);
            }
            request.send(body.as_str())
        }
    };
    let mut response = match result {
        Ok(response) => response,
        Err(error) => {
            let _ = tx.send(Wire::Failed(map_send_error(error)));
            return;
        }
    };
    let headers = response.headers();
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let head = Wire::Head {
        status: response.status().as_u16(),
        retry_after: header("retry-after").and_then(|value| value.trim().parse().ok()),
        json: header("content-type")
            .is_some_and(|value| value.trim_start().starts_with("application/json")),
    };
    if tx.send(head).is_err() {
        return;
    }
    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0u8; READ_CHUNK];
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let wire = match reader.read(&mut buffer) {
            Ok(0) => Wire::End,
            Ok(read) => Wire::Bytes(buffer[..read].to_vec()),
            Err(error) => Wire::Failed(map_io_error(&error)),
        };
        let last = !matches!(wire, Wire::Bytes(_));
        if tx.send(wire).is_err() || last {
            return;
        }
    }
}

impl Connection {
    /// The next message from the request thread, watching `cancel` and the
    /// idle timeout meanwhile.
    fn next(&self, cancel: Option<&AtomicBool>, idle: Duration) -> Result<Wire, Error> {
        let deadline = Instant::now() + idle;
        loop {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(Error::Cancelled);
            }
            match self.rx.recv_timeout(POLL) {
                Ok(Wire::Failed(error)) => return Err(error),
                Ok(wire) => return Ok(wire),
                Err(RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                    return Err(Error::Timeout);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::ConnectionLost),
            }
        }
    }

    fn head(
        &self,
        cancel: Option<&AtomicBool>,
        idle: Duration,
    ) -> Result<(u16, Option<u64>, bool), Error> {
        match self.next(cancel, idle)? {
            Wire::Head {
                status,
                retry_after,
                json,
            } => Ok((status, retry_after, json)),
            _ => Err(Error::ConnectionLost),
        }
    }

    /// Reads the rest of the body, up to `limit` bytes. With `truncate`, a
    /// longer body is cut at the limit; otherwise it is an error.
    fn body(
        &self,
        cancel: Option<&AtomicBool>,
        idle: Duration,
        limit: usize,
        truncate: bool,
    ) -> Result<Vec<u8>, Error> {
        let mut body = Vec::new();
        loop {
            match self.next(cancel, idle)? {
                Wire::Bytes(bytes) => {
                    let room = limit - body.len();
                    if bytes.len() > room {
                        if truncate {
                            body.extend_from_slice(&bytes[..room]);
                            return Ok(body);
                        }
                        return Err(Error::TooLarge);
                    }
                    body.extend_from_slice(&bytes);
                }
                Wire::End => return Ok(body),
                _ => return Err(Error::ConnectionLost),
            }
        }
    }
}

fn status_error(
    connection: &Connection,
    cancel: Option<&AtomicBool>,
    idle: Duration,
    status: u16,
    retry_after: Option<u64>,
    key: &str,
) -> Error {
    if (300..400).contains(&status) {
        return Error::Redirected { status };
    }
    let body = connection
        .body(cancel, idle, MAX_ERROR_BODY, true)
        .unwrap_or_default();
    let message = extract_error_message(&String::from_utf8_lossy(&body));
    map_status(status, retry_after, &message, key)
}

// ---------------------------------------------------------------------------
// One chat request

/// One model response: its text, the tools it asked for, and usage.
pub(crate) struct Round {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}

/// Reads one streamed answer in a service's format.
pub(crate) trait Stream {
    /// One event's data.
    fn event(
        &mut self,
        data: &str,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error>;
    /// A whole JSON answer, from a server that did not stream.
    fn whole_response(
        &mut self,
        body: &[u8],
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error>;
    fn saw_event(&self) -> bool;
    /// The answer said it was complete, so a closed connection is its end.
    fn complete(&self) -> bool;
    fn finish(self: Box<Self>) -> Round;
}

#[allow(clippy::too_many_arguments)]
fn chat(
    agent: &ureq::Agent,
    config: &Config,
    url: &str,
    headers: &Headers,
    body: String,
    mut state: Box<dyn Stream>,
    key: &str,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<Round, Error> {
    let idle = config.idle_timeout;
    let connection = start_request(agent, url, headers, Method::Post(body))?;
    let (status, retry_after, json) = connection.head(Some(cancel), idle)?;
    if status != 200 {
        return Err(status_error(
            &connection,
            Some(cancel),
            idle,
            status,
            retry_after,
            key,
        ));
    }
    if json {
        // A server that ignored `stream`, or an error sent with status 200.
        let body = connection.body(Some(cancel), idle, MAX_JSON_BODY, false)?;
        state.whole_response(&body, key, on_event)?;
        return Ok(state.finish());
    }

    let mut parser = SseParser::new();
    let mut received = 0usize;
    // Kept in case the body is not an event stream but a JSON error.
    let mut start = Vec::new();
    loop {
        let bytes = match connection.next(Some(cancel), idle)? {
            Wire::Bytes(bytes) => bytes,
            Wire::End => break,
            _ => return Err(Error::ConnectionLost),
        };
        received += bytes.len();
        if received > MAX_STREAM_BYTES {
            return Err(Error::TooLarge);
        }
        if !state.saw_event() && start.len() < MAX_ERROR_BODY {
            let room = MAX_ERROR_BODY - start.len();
            start.extend_from_slice(&bytes[..bytes.len().min(room)]);
        }
        for data in parser.push(&bytes) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            state.event(&data, key, on_event)?;
        }
        if parser.is_done() {
            break;
        }
    }
    if !parser.is_done() {
        for data in parser.finish() {
            state.event(&data, key, on_event)?;
        }
    }

    if !state.saw_event() {
        if let Some(error) = error_from_json_body(&start, key) {
            return Err(error);
        }
        return Err(Error::InvalidResponse {
            message: "The server returned an empty response.".to_owned(),
        });
    }
    if !parser.is_done() && !state.complete() {
        // The connection closed in the middle of the answer.
        return Err(Error::ConnectionLost);
    }
    Ok(state.finish())
}

/// An error object, as both formats send it: OpenAI's has a `code`,
/// Anthropic's a `type`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ApiError {
    #[serde(default, deserialize_with = "de_opt_u16")]
    code: Option<u16>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    message: Option<String>,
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

/// The HTTP status an error type stands for.
fn status_of_kind(kind: &str) -> Option<u16> {
    Some(match kind {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "api_error" => 500,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        _ => return None,
    })
}

pub(crate) fn map_api_error(error: ApiError, key: &str) -> Error {
    let message = error.message.unwrap_or_default();
    match error
        .code
        .or_else(|| error.kind.as_deref().and_then(status_of_kind))
    {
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

fn error_from_json_body(raw: &[u8], key: &str) -> Option<Error> {
    let value: Value = serde_json::from_slice(raw).ok()?;
    let error: ApiError = serde_json::from_value(value.get("error")?.clone()).ok()?;
    Some(map_api_error(error, key))
}

fn extract_error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        for pointer in ["/error/message", "/message", "/detail"] {
            if let Some(message) = value
                .pointer(pointer)
                .and_then(Value::as_str)
                .filter(|message| !message.trim().is_empty())
            {
                return message.to_owned();
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "no details were given.".to_owned()
    } else {
        trimmed.to_owned()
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
            message: "The service address is not valid.".to_owned(),
        },
        ureq::Error::StatusCode(status) => Error::Server {
            status,
            message: "unexpected HTTP status.".to_owned(),
        },
        _ => Error::NoConnection,
    }
}

fn map_io_error(error: &std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Error::Timeout,
        std::io::ErrorKind::ConnectionRefused
        | std::io::ErrorKind::HostUnreachable
        | std::io::ErrorKind::NetworkUnreachable => Error::NoConnection,
        _ => Error::ConnectionLost,
    }
}

// ---------------------------------------------------------------------------
// Models

/// Lists the service's chat models, with what the service says of each; see
/// [`ModelInfo::tools`]. The key is sent as for chat requests.
pub fn list_models(config: &Config, key: &ApiKey) -> Result<Vec<ModelInfo>, Error> {
    check_endpoint(&config.provider.base_url)?;
    let headers = request_headers(config, key)?;
    let agent = build_agent(config);
    let mut url = config.provider.models_url();
    let mut models = Vec::new();
    for _ in 0..MAX_MODEL_PAGES {
        let body = get_json(&agent, config, &url, &headers, key.expose_secret())?;
        if config.provider.listing != Listing::Anthropic {
            return openai::parse_models(&body, config.provider.listing);
        }
        let (page, next) = anthropic::parse_models(&body)?;
        models.extend(page);
        match next {
            Some(after) if models.len() < openai::MAX_MODELS => {
                url = format!(
                    "{}&after_id={}",
                    config.provider.models_url(),
                    query_escape(&after)
                );
            }
            _ => break,
        }
    }
    Ok(models)
}

fn get_json(
    agent: &ureq::Agent,
    config: &Config,
    url: &str,
    headers: &Headers,
    key: &str,
) -> Result<Vec<u8>, Error> {
    let idle = config.idle_timeout;
    let connection = start_request(agent, url, headers, Method::Get)?;
    let (status, retry_after, _) = connection.head(None, idle)?;
    if status != 200 {
        return Err(status_error(
            &connection,
            None,
            idle,
            status,
            retry_after,
            key,
        ));
    }
    connection.body(None, idle, MAX_JSON_BODY, false)
}

/// Posts JSON and reads a JSON answer, without a key: for the login.
pub(crate) fn post_json(
    config: &Config,
    url: &str,
    body: String,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    check_endpoint(url)?;
    let idle = config.idle_timeout;
    let connection = start_request(
        &build_agent(config),
        url,
        &Headers::new(),
        Method::Post(body),
    )?;
    let (status, retry_after, _) = connection.head(Some(cancel), idle)?;
    if status != 200 {
        return Err(status_error(
            &connection,
            Some(cancel),
            idle,
            status,
            retry_after,
            "",
        ));
    }
    connection.body(Some(cancel), idle, MAX_JSON_BODY, false)
}

pub(crate) fn query_escape(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Provider;

    fn config(id: &str) -> Config {
        Config::for_provider(Provider::by_id(id).unwrap(), "m")
    }

    fn header_names(headers: &Headers) -> Vec<&str> {
        headers.iter().map(|(name, _)| *name).collect()
    }

    #[test]
    fn key_headers_follow_the_service() {
        let key = ApiKey::new("sk-abc");
        let openai = request_headers(&config("openai"), &key).unwrap();
        assert_eq!(header_names(&openai), ["Authorization"]);
        assert!(openai[0].1.is_sensitive());
        assert_eq!(openai[0].1.to_str().unwrap(), "Bearer sk-abc");

        let anthropic = request_headers(&config("anthropic"), &key).unwrap();
        assert_eq!(header_names(&anthropic), ["anthropic-version", "x-api-key"]);
        assert_eq!(anthropic[0].1.to_str().unwrap(), "2026-10-21");
        assert_eq!(anthropic[1].1.to_str().unwrap(), "sk-abc");
        assert!(anthropic[1].1.is_sensitive());

        assert!(request_headers(&config("ollama"), &key).unwrap().is_empty());
        let lmstudio = config("lmstudio");
        assert!(
            request_headers(&lmstudio, &ApiKey::new(""))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            header_names(&request_headers(&lmstudio, &key).unwrap()),
            ["Authorization"]
        );
        assert_eq!(
            request_headers(&config("openai"), &ApiKey::new("")).unwrap_err(),
            Error::MissingKey
        );
    }

    #[test]
    fn a_key_is_never_sent_to_another_host() {
        let key = ApiKey::for_host("sk-secret", "api.openai.com");
        assert!(request_headers(&config("openai"), &key).is_ok());
        let error = request_headers(&config("deepseek"), &key).unwrap_err();
        assert_eq!(
            error,
            Error::KeyForOtherHost {
                key_host: "api.openai.com".into(),
                host: "api.deepseek.com".into()
            }
        );
        assert!(!format!("{error:?}{error}").contains("sk-secret"));
        // A service that takes no key never gets it, wherever it was saved.
        assert!(request_headers(&config("ollama"), &key).unwrap().is_empty());
    }

    #[test]
    fn bad_key_characters_are_refused_without_showing_the_key() {
        let error = request_headers(&config("openai"), &ApiKey::new("sk-or\nsecret")).unwrap_err();
        assert!(!format!("{error:?}{error}").contains("secret"));
    }

    #[test]
    fn tool_refusals_are_recognised() {
        let refused = tools_refused(Error::NotFound {
            message: "No endpoints found that support tool use.".into(),
        });
        assert!(matches!(refused, Error::ToolsRefused { .. }));
        let refused = tools_refused(Error::BadRequest {
            status: 400,
            message: "registry.ollama.ai/library/gemma does not support tools".into(),
        });
        assert!(matches!(refused, Error::ToolsRefused { .. }));
        let other = Error::BadRequest {
            status: 400,
            message: "context too long".into(),
        };
        assert_eq!(tools_refused(other.clone()), other);
        assert_eq!(tools_refused(Error::BadKey), Error::BadKey);
    }

    #[test]
    fn error_types_map_to_statuses() {
        let error = |kind: &str| ApiError {
            code: None,
            kind: Some(kind.into()),
            message: Some("x".into()),
        };
        assert_eq!(
            map_api_error(error("overloaded_error"), ""),
            Error::ModelUnavailable { status: 529 }
        );
        assert_eq!(
            map_api_error(error("authentication_error"), ""),
            Error::BadKey
        );
        assert!(matches!(
            map_api_error(error("something_new"), ""),
            Error::StreamError { .. }
        ));
    }
}
