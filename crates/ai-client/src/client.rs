//! Blocking client with streaming and the tool-calling loop.
//!
//! Each request runs on its own thread and hands bytes over a channel, so
//! cancelling works while the request is still waiting for the network: the
//! caller returns at once and the thread closes the connection as soon as
//! its current read ends. Closing the connection is what stops generation
//! (and billing) at providers that support it.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, EndpointKind, check_endpoint};
use crate::error::{Error, map_status, redact};
use crate::key::ApiKey;
use crate::sse::SseParser;
use crate::types::{FunctionCall, Message, ToolCall, ToolDefinition, ToolExecutor, Usage};

const MAX_ERROR_BODY: usize = 64 * 1024;
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
const MAX_JSON_BODY: usize = 8 * 1024 * 1024;
const READ_CHUNK: usize = 8192;
/// How often a waiting caller looks at the cancel flag.
const POLL: Duration = Duration::from_millis(25);
/// Chunks in flight between the request thread and the caller.
const CHANNEL_DEPTH: usize = 64;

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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u64>,
    /// US dollars per prompt token, when the server says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_price: Option<f64>,
    /// US dollars per completion token, when the server says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_price: Option<f64>,
}

impl ModelInfo {
    /// True when both prices are known to be zero, or OpenRouter marks the
    /// model as a free variant.
    pub fn is_free(&self) -> bool {
        self.id.ends_with(":free")
            || (self.prompt_price == Some(0.0) && self.completion_price == Some(0.0))
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [Message],
    #[serde(skip_serializing_if = "slice_is_empty")]
    tools: &'a [ToolDefinition],
    stream: bool,
    /// OpenRouter's routing extension; never sent elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<ProviderRouting>,
    /// OpenAI-style servers report usage in a stream only when asked.
    /// OpenRouter always reports it.
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

fn slice_is_empty<T>(items: &[T]) -> bool {
    items.is_empty()
}

#[derive(Serialize)]
struct ProviderRouting {
    require_parameters: bool,
    data_collection: &'static str,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

fn request_body(
    config: &Config,
    kind: EndpointKind,
    messages: &[Message],
    tools: &[ToolDefinition],
) -> Result<String, Error> {
    let openrouter = kind == EndpointKind::OpenRouter;
    let request = ChatRequest {
        model: config.model.trim(),
        messages,
        tools,
        stream: true,
        provider: openrouter.then_some(ProviderRouting {
            require_parameters: true,
            data_collection: if config.deny_data_collection {
                "deny"
            } else {
                "allow"
            },
        }),
        stream_options: (!openrouter).then_some(StreamOptions {
            include_usage: true,
        }),
    };
    serde_json::to_string(&request).map_err(|_| Error::Config {
        message: "Could not encode the request.".to_owned(),
    })
}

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
    if key.is_empty() {
        return Err(Error::BadKey);
    }
    let kind = check_endpoint(&config.endpoint)?;
    let authorization = authorization_header(key)?;

    let agent = build_agent(config);
    let mut total_usage = Usage::default();
    let mut tool_rounds: u32 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }

        let body = request_body(config, kind, messages, tools)?;
        let round = chat(
            &agent,
            config,
            &authorization,
            body,
            key.expose_secret(),
            tool_rounds,
            on_event,
            cancel,
        )?;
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

fn push_not_run(messages: &mut Vec<Message>, calls: &[ToolCall], note: &str) {
    let content = serde_json::json!({ "error": note }).to_string();
    for call in calls {
        messages.push(Message::tool(&call.id, content.clone()));
    }
}

fn authorization_header(key: &ApiKey) -> Result<ureq::http::HeaderValue, Error> {
    let mut value = ureq::http::HeaderValue::from_str(&format!("Bearer {}", key.expose_secret()))
        .map_err(|_| Error::Config {
        message:
            "The API key contains characters that are not allowed. Enter it again in Settings."
                .to_owned(),
    })?;
    value.set_sensitive(true);
    Ok(value)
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
    authorization: Option<&ureq::http::HeaderValue>,
    method: Method,
) -> Result<Connection, Error> {
    let (tx, rx) = mpsc::sync_channel(CHANNEL_DEPTH);
    let stop = Arc::new(AtomicBool::new(false));
    let agent = agent.clone();
    let url = url.to_owned();
    let authorization = authorization.cloned();
    let thread_stop = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("ai-request".to_owned())
        .spawn(move || request_thread(agent, url, authorization, method, thread_stop, tx))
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
    authorization: Option<ureq::http::HeaderValue>,
    method: Method,
    stop: Arc<AtomicBool>,
    tx: SyncSender<Wire>,
) {
    let result = match method {
        Method::Get => {
            let mut request = agent.get(&url).header("Accept", "application/json");
            if let Some(value) = authorization {
                request = request.header("Authorization", value);
            }
            request.call()
        }
        Method::Post(body) => {
            let mut request = agent
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Accept", "text/event-stream");
            if let Some(value) = authorization {
                request = request.header("Authorization", value);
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

struct Round {
    text: String,
    tool_calls: Vec<ToolCall>,
    usage: Usage,
}

#[allow(clippy::too_many_arguments)]
fn chat(
    agent: &ureq::Agent,
    config: &Config,
    authorization: &ureq::http::HeaderValue,
    body: String,
    key: &str,
    round: u32,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<Round, Error> {
    let idle = config.idle_timeout;
    let connection = start_request(
        agent,
        config.endpoint.trim(),
        Some(authorization),
        Method::Post(body),
    )?;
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
    let mut state = RoundState::new(round);
    if json {
        // A server that ignored `stream`, or an error sent with status 200.
        let body = connection.body(Some(cancel), idle, MAX_JSON_BODY, false)?;
        state.whole_response(&body, key, on_event)?;
        return state.finish();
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
        if !state.saw_event && start.len() < MAX_ERROR_BODY {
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
            state.done = true;
            break;
        }
    }
    if !parser.is_done() {
        for data in parser.finish() {
            state.event(&data, key, on_event)?;
        }
    }

    if !state.saw_event {
        if let Some(error) = error_from_json_body(&start, key) {
            return Err(error);
        }
        return Err(Error::InvalidResponse {
            message: "The server returned an empty response.".to_owned(),
        });
    }
    if !state.done && state.finish_reason.is_none() {
        // The connection closed in the middle of the answer.
        return Err(Error::ConnectionLost);
    }
    state.finish()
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
    /// Non-streamed responses carry `message` instead of `delta`.
    #[serde(default)]
    message: Option<StreamDelta>,
    #[serde(default)]
    finish_reason: Option<String>,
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
    #[serde(default, deserialize_with = "de_arguments")]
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
                .unwrap_or(prompt_tokens.saturating_add(completion_tokens)),
            cost: self.cost.filter(|cost| cost.is_finite()).unwrap_or(0.0),
        }
    }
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

/// Arguments are a JSON string, but some servers send the object itself.
fn de_arguments<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text),
        Some(other) => Some(other.to_string()),
    })
}

/// Tool calls as their pieces arrive.
///
/// Pieces are matched by `index`. Some servers repeat an index for a second
/// call or leave it out, so a new `id` at a used index starts a new call, and
/// a piece without an index goes to the call with its id, or else to the
/// latest call.
#[derive(Default)]
struct ToolCalls {
    parts: Vec<ToolCallBuilder>,
    by_index: HashMap<usize, usize>,
}

#[derive(Default)]
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

impl ToolCalls {
    fn add(&mut self, delta: ToolCallDelta) {
        let id = delta.id.filter(|id| !id.is_empty());
        let slot = match delta.index {
            Some(index) => match self.by_index.get(&index) {
                Some(&slot)
                    if id.as_ref().is_none_or(|id| {
                        self.parts[slot].id.is_empty() || self.parts[slot].id == *id
                    }) =>
                {
                    slot
                }
                _ => {
                    let slot = self.new_part();
                    self.by_index.insert(index, slot);
                    slot
                }
            },
            None => match &id {
                Some(id) => match self.parts.iter().position(|part| part.id == *id) {
                    Some(slot) => slot,
                    None => self.new_part(),
                },
                None => match self.parts.len() {
                    0 => self.new_part(),
                    n => n - 1,
                },
            },
        };
        let part = &mut self.parts[slot];
        if let Some(id) = id {
            part.id = id;
        }
        if let Some(function) = delta.function {
            if let Some(name) = function.name.filter(|name| !name.is_empty()) {
                // Usually sent once; some servers repeat it with every piece.
                if part.name != name {
                    part.name.push_str(&name);
                }
            }
            if let Some(arguments) = function.arguments {
                part.arguments.push_str(&arguments);
            }
        }
    }

    fn new_part(&mut self) -> usize {
        self.parts.push(ToolCallBuilder::default());
        self.parts.len() - 1
    }

    fn finish(self, round: u32) -> Vec<ToolCall> {
        self.parts
            .into_iter()
            .enumerate()
            .map(|(n, part)| ToolCall {
                id: if part.id.is_empty() {
                    format!("call_r{round}_{n}")
                } else {
                    part.id
                },
                kind: "function".to_owned(),
                function: FunctionCall {
                    name: part.name,
                    // A tool without parameters may get no arguments at all.
                    arguments: if part.arguments.trim().is_empty() {
                        "{}".to_owned()
                    } else {
                        part.arguments
                    },
                },
            })
            .collect()
    }
}

struct RoundState {
    round: u32,
    text: String,
    tool_calls: ToolCalls,
    usage: Usage,
    saw_event: bool,
    done: bool,
    finish_reason: Option<String>,
}

impl RoundState {
    fn new(round: u32) -> Self {
        Self {
            round,
            text: String::new(),
            tool_calls: ToolCalls::default(),
            usage: Usage::default(),
            saw_event: false,
            done: false,
            finish_reason: None,
        }
    }

    fn event(
        &mut self,
        data: &str,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        self.saw_event = true;
        let chunk: StreamChunk =
            serde_json::from_str(data).map_err(|_| Error::InvalidResponse {
                message: "The server sent a stream chunk that was not valid JSON.".to_owned(),
            })?;
        self.chunk(chunk, key, on_event)
    }

    fn chunk(
        &mut self,
        chunk: StreamChunk,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        if let Some(error) = chunk.error {
            return Err(map_stream_error(error, key));
        }
        if let Some(usage) = chunk.usage {
            self.usage = usage.into_usage();
        }
        let Some(choice) = chunk.choices.and_then(|choices| choices.into_iter().next()) else {
            return Ok(());
        };
        if let Some(error) = choice.error {
            return Err(map_stream_error(error, key));
        }
        if let Some(reason) = choice.finish_reason {
            if reason == "error" {
                return Err(Error::StreamError {
                    message: "the model provider stopped responding.".to_owned(),
                });
            }
            self.finish_reason = Some(reason);
        }
        let Some(delta) = choice.delta.or(choice.message) else {
            return Ok(());
        };
        if let Some(content) = delta.content
            && !content.is_empty()
        {
            self.text.push_str(&content);
            on_event(Event::Text(content));
        }
        for call in delta.tool_calls.into_iter().flatten() {
            self.tool_calls.add(call);
        }
        Ok(())
    }

    fn whole_response(
        &mut self,
        body: &[u8],
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        let chunk: StreamChunk =
            serde_json::from_slice(body).map_err(|_| Error::InvalidResponse {
                message: "The server sent a response that could not be read.".to_owned(),
            })?;
        let has_choice = chunk.choices.as_ref().is_some_and(|c| !c.is_empty());
        if chunk.error.is_none() && !has_choice {
            return Err(Error::InvalidResponse {
                message: "The server returned an empty response.".to_owned(),
            });
        }
        self.saw_event = true;
        self.done = true;
        self.chunk(chunk, key, on_event)
    }

    fn finish(self) -> Result<Round, Error> {
        Ok(Round {
            text: self.text,
            tool_calls: self.tool_calls.finish(self.round),
            usage: self.usage,
        })
    }
}

fn error_from_json_body(raw: &[u8], key: &str) -> Option<Error> {
    let value: Value = serde_json::from_slice(raw).ok()?;
    let error: ApiError = serde_json::from_value(value.get("error")?.clone()).ok()?;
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
            message: "The endpoint URL in Settings is not valid.".to_owned(),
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
    #[serde(default)]
    pricing: Option<PricingWire>,
}

/// OpenRouter sends prices as decimal strings, in dollars per token.
#[derive(Debug, Deserialize)]
struct PricingWire {
    #[serde(default)]
    prompt: Option<Value>,
    #[serde(default)]
    completion: Option<Value>,
}

fn price(value: Option<&Value>) -> Option<f64> {
    let price = match value? {
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    // OpenRouter marks routers whose price varies with -1.
    (price.is_finite() && price >= 0.0).then_some(price)
}

/// List models that support tool calling. Endpoints that do not say which
/// parameters a model supports have all their models listed.
pub fn list_models(config: &Config) -> Result<Vec<ModelInfo>, Error> {
    let kind = check_endpoint(&config.endpoint)?;
    let url = models_url(config.endpoint.trim(), kind)?;
    let agent = build_agent(config);
    let idle = config.idle_timeout;
    let connection = start_request(&agent, &url, None, Method::Get)?;
    let (status, retry_after, _) = connection.head(None, idle)?;
    if status != 200 {
        return Err(status_error(
            &connection,
            None,
            idle,
            status,
            retry_after,
            "",
        ));
    }
    let body = connection.body(None, idle, MAX_JSON_BODY, false)?;
    let parsed: ModelsResponse =
        serde_json::from_slice(&body).map_err(|_| Error::InvalidResponse {
            message: "The server sent a model list that could not be read.".to_owned(),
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
        .map(|model| {
            let pricing = model.pricing.as_ref();
            ModelInfo {
                name: model.name.unwrap_or_else(|| model.id.clone()),
                prompt_price: price(pricing.and_then(|p| p.prompt.as_ref())),
                completion_price: price(pricing.and_then(|p| p.completion.as_ref())),
                id: model.id,
                context_length: model.context_length,
            }
        })
        .collect())
}

fn models_url(endpoint: &str, kind: EndpointKind) -> Result<String, Error> {
    let base = endpoint
        .trim_end_matches('/')
        .strip_suffix("/chat/completions")
        .ok_or_else(|| Error::Config {
            message: "The endpoint URL in Settings must end in /chat/completions to list models."
                .to_owned(),
        })?;
    Ok(match kind {
        EndpointKind::OpenRouter => format!("{base}/models?supported_parameters=tools"),
        EndpointKind::Other => format!("{base}/models"),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn delta(index: Option<usize>, id: Option<&str>, name: Option<&str>, args: &str) -> Value {
        json!({"index": index, "id": id, "function": {"name": name, "arguments": args}})
    }

    fn assemble(deltas: &[Value]) -> Vec<(String, String, String)> {
        let mut calls = ToolCalls::default();
        for d in deltas {
            calls.add(serde_json::from_value(d.clone()).unwrap());
        }
        calls
            .finish(0)
            .into_iter()
            .map(|c| (c.id, c.function.name, c.function.arguments))
            .collect()
    }

    fn call(id: &str, name: &str, args: &str) -> (String, String, String) {
        (id.to_owned(), name.to_owned(), args.to_owned())
    }

    #[test]
    fn tool_calls_interleaved_by_index() {
        let got = assemble(&[
            delta(Some(0), Some("a"), Some("f"), "{\"x\":"),
            delta(Some(1), Some("b"), Some("g"), "{\"y\":"),
            delta(Some(1), None, None, "2}"),
            delta(Some(0), None, None, "1}"),
        ]);
        assert_eq!(
            got,
            [call("a", "f", "{\"x\":1}"), call("b", "g", "{\"y\":2}")]
        );
    }

    #[test]
    fn tool_calls_index_starting_above_zero_and_repeated_name() {
        let got = assemble(&[
            delta(Some(3), Some("a"), Some("f"), "{\"x\""),
            delta(Some(3), Some("a"), Some("f"), ":1}"),
        ]);
        assert_eq!(got, [call("a", "f", "{\"x\":1}")]);
    }

    #[test]
    fn tool_calls_same_index_new_id_is_a_new_call() {
        let got = assemble(&[
            delta(Some(0), Some("a"), Some("f"), "{}"),
            delta(Some(0), Some("b"), Some("g"), "{\"k\":"),
            delta(Some(0), None, None, "1}"),
        ]);
        assert_eq!(got, [call("a", "f", "{}"), call("b", "g", "{\"k\":1}")]);
    }

    #[test]
    fn tool_calls_without_index_or_id_or_arguments() {
        let got = assemble(&[
            delta(None, Some("a"), Some("f"), "{\"x\":"),
            delta(None, None, None, "1}"),
            delta(None, Some("b"), Some("g"), ""),
            json!({"function": {"name": "h", "arguments": {"z": 1}}, "index": 5}),
        ]);
        assert_eq!(
            got,
            [
                call("a", "f", "{\"x\":1}"),
                call("b", "g", "{}"),
                call("call_r0_2", "h", "{\"z\":1}"),
            ]
        );
    }

    fn body_json(config: &Config) -> Value {
        let kind = check_endpoint(&config.endpoint).unwrap();
        serde_json::from_str(&request_body(config, kind, &[Message::user("hi")], &[]).unwrap())
            .unwrap()
    }

    #[test]
    fn provider_object_only_for_openrouter() {
        let mut config = Config::new("m/x");
        let body = body_json(&config);
        assert_eq!(
            body["provider"],
            json!({"require_parameters": true, "data_collection": "deny"})
        );
        assert!(body.get("stream_options").is_none());
        config.deny_data_collection = false;
        assert_eq!(body_json(&config)["provider"]["data_collection"], "allow");

        config.endpoint = "https://api.example.com/v1/chat/completions".to_owned();
        let body = body_json(&config);
        assert!(body.get("provider").is_none());
        assert_eq!(body["stream_options"], json!({"include_usage": true}));
        assert!(body.get("tools").is_none());
    }

    #[test]
    fn models_urls() {
        assert_eq!(
            models_url(
                "https://openrouter.ai/api/v1/chat/completions",
                EndpointKind::OpenRouter
            )
            .unwrap(),
            "https://openrouter.ai/api/v1/models?supported_parameters=tools"
        );
        assert_eq!(
            models_url(
                "http://localhost:1234/v1/chat/completions/",
                EndpointKind::Other
            )
            .unwrap(),
            "http://localhost:1234/v1/models"
        );
        assert!(models_url("https://x.example/v1/complete", EndpointKind::Other).is_err());
    }

    #[test]
    fn key_header_is_sensitive_and_bad_keys_are_refused() {
        let value = authorization_header(&ApiKey::new("sk-or-v1-abc")).unwrap();
        assert!(value.is_sensitive());
        assert_eq!(value.to_str().unwrap(), "Bearer sk-or-v1-abc");
        let error = authorization_header(&ApiKey::new("sk-or\nsecret")).unwrap_err();
        assert!(!format!("{error:?}{error}").contains("secret"));
    }
}
