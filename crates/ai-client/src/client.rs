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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, check_endpoint};
use crate::error::{Error, Refusal, map_status, redact};
use crate::guard::{self, Guard, Money, SHORTEST, about_limit, smaller};
use crate::key::ApiKey;
use crate::price::{self, Prices};
use crate::provider::{AnswerLimit, Format, KeyHeader, KeyNeed, Listing};
use crate::routing::{self, RunnerOffer};
use crate::sse::SseParser;
use crate::types::{Message, Thinking, ToolCall, ToolDefinition, ToolExecutor, Usage};
use crate::web::{MOST_SEARCHES, Searched};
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
/// Limits that end later than this are told instead of waited for.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// With credit for fewer tokens of answer, a request is not sent again.
const SHORTEST_ANSWER: u64 = 1000;
/// How often an answer that paused in its searches goes on by itself.
const MOST_PAUSES: u32 = 5;
/// How often another limit of the answer is tried after a refusal.
const MOST_REFUSED: u32 = 3;

/// Something that happened while streaming a response.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A piece of assistant text, in order.
    Text(String),
    /// A piece of the model's thinking, in order. It comes before the text
    /// and is not part of the answer.
    Thinking(String),
    /// The request was turned away for the moment and is sent again after a
    /// pause. Thinking shown for it so far no longer counts.
    Retrying(Retrying),
    /// Little credit is left, so the answer may be at most this many tokens
    /// long. Comes once in a run.
    LowCredit { max_tokens: u32 },
    /// Usage and cost reported for one request.
    Usage(Usage),
    /// The company that ran one request, when the service tells.
    RunBy(String),
    /// The service searched the web for one request.
    Searched(Searched),
}

/// A pause before a request is sent again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retrying {
    pub wait: Duration,
    /// 1 for the first time the request is sent again.
    pub attempt: u32,
    pub of: u32,
    /// The status it was turned away with: 429, or 502, 503 or 529.
    pub status: u16,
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
    /// The answer reached its length limit and stops in the middle.
    pub cut_off: bool,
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
    /// Whether the model can see pictures, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<bool>,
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
            pictures: None,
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
/// request that fails or is cancelled adds nothing.
///
/// A request that is turned away before any words arrived is sent again by
/// itself, up to [`Config::retries`] times: after a limit that ends within a
/// minute, and while the model is briefly unavailable. With too little
/// credit for the longest answer it is sent again once, asking for a shorter
/// one.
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
    let mut answer = Answer {
        name: config.provider.answer_limit,
        longest: config.max_output_tokens.max(1),
        short: false,
        known: 0,
        money: config.money,
        prices: config.money.and_then(|_| price::read(config, key)),
    };
    let mut spent = 0.0;
    let mut tools = tools.to_vec();
    for message in messages.iter_mut() {
        message.thinking.for_new_request(&config.provider.base_url);
        message.pictures.clear();
        message.parts.clear();
    }
    let mut searches = config.web.map_or(0, |w| w.most.min(MOST_SEARCHES));
    let mut pauses = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        // What the tools made so far is kept; only no more is asked.
        if let Some(money) = config.money.filter(|m| tool_rounds > 0 && spent >= m.limit) {
            return Err(Error::MoneyLimit { limit: money.limit });
        }

        let round = ask(
            &agent,
            config,
            &url,
            &headers,
            messages,
            &tools,
            searches,
            tool_rounds,
            &mut answer,
            spent,
            key.expose_secret(),
            on_event,
            cancel,
        )
        .map_err(|error| {
            let error = routing::no_runner(error, config);
            if tools.is_empty() {
                error
            } else {
                tools_refused(error)
            }
        })?;
        total_usage.add(&round.usage);
        spent += config.money.map_or(0.0, |m| m.of(&round.usage));
        if let Some(money) = &mut answer.money {
            money.learn(&round.usage);
        }
        answer.known = round.usage.prompt_tokens + round.usage.completion_tokens;
        on_event(Event::Usage(round.usage));
        if let Some(company) = round.run_by {
            on_event(Event::RunBy(company));
        }
        if !round.searched.is_empty() {
            // Told or not, a search with pages was one.
            searches = searches.saturating_sub(round.searched.count.max(1));
            on_event(Event::Searched(round.searched));
        }

        let content = if round.text.is_empty() && !round.tool_calls.is_empty() {
            None
        } else {
            Some(round.text.clone())
        };
        messages.push(Message {
            thinking: thinking_to_return(round.thinking, config),
            parts: round.parts,
            ..Message::assistant_with_tool_calls(content, round.tool_calls.clone())
        });

        // Cut where the money ended, not at a limit of the model.
        if let Some(money) = config
            .money
            .filter(|m| round.cut_off && m.is_used_up(spent))
            && round.tool_calls.is_empty()
        {
            return Err(Error::MoneyLimit { limit: money.limit });
        }
        if round.paused && round.tool_calls.is_empty() && pauses < MOST_PAUSES {
            pauses += 1;
            continue;
        }
        if round.tool_calls.is_empty() {
            return Ok(RunSummary {
                text: round.text,
                usage: total_usage,
                tool_rounds,
                cut_off: round.cut_off,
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
            let result = run_tool_call(call, executor, round.cut_off);
            let mut answer = Message::tool(&call.id, result);
            let pictures = executor.pictures();
            if config.pictures && !pictures.is_empty() {
                // Only the latest look counts, and each is paid for again in
                // every round.
                messages.iter_mut().for_each(|m| m.pictures.clear());
                answer.pictures = pictures.into_iter().map(Into::into).collect();
            }
            messages.push(answer);
        }
        tools.extend(executor.more_tools());
    }
}

/// The thinking that goes back with the message, under the names this
/// service takes. Others refuse fields they do not know.
fn thinking_to_return(mut thinking: Thinking, config: &Config) -> Thinking {
    if config.provider.privacy_routing {
        // The blocks hold the plain text too.
        if !thinking.reasoning_details.is_empty() {
            thinking.reasoning = None;
        }
        thinking.reasoning_content = None;
    } else {
        thinking.reasoning_details = Vec::new();
        thinking.reasoning = None;
    }
    thinking.from = config.provider.base_url.clone();
    thinking
}

/// Sends one request, again if it is turned away for the moment.
/// `answer_limit` is kept for the requests after it.
/// How long an answer may be, as this run has learned it.
struct Answer {
    name: AnswerLimit,
    longest: u32,
    /// It was made shorter for want of credit.
    short: bool,
    /// Tokens of the last question with its answer: the next one is longer.
    known: u64,
    /// The limit, with the prices as the answers showed them.
    money: Option<Money>,
    /// What the companies take, where the service passes requests on.
    prices: Option<Prices>,
}

#[allow(clippy::too_many_arguments)]
fn ask(
    agent: &ureq::Agent,
    config: &Config,
    url: &str,
    headers: &Headers,
    messages: &[Message],
    tools: &[ToolDefinition],
    searches: u32,
    tool_rounds: u32,
    answer: &mut Answer,
    spent: f64,
    key: &str,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<Round, Error> {
    let mut attempt = 0;
    let (mut shortened, mut refused) = (false, 0);
    // About the length of the question, which costs too.
    let asked = guard::tokens(messages, tools).max(answer.known);
    loop {
        let most = answer.money.zip(answer.prices.as_ref());
        let most = most.map(|(m, p)| p.most(asked, answer.longest, m.limit - spent));
        let paid = match most {
            // What the tools made is there; only no more is asked.
            Some((_, tokens)) if tokens < SHORTEST && tool_rounds > 0 => {
                let limit = answer.money.map_or(0.0, |m| m.limit);
                return Err(Error::MoneyLimit { limit });
            }
            Some((_, tokens)) => Some(tokens.max(SHORTEST)),
            None => answer.money.and_then(|m| m.affords(spent, asked)),
        };
        let most = most.map(|m| m.0);
        let longest = answer.longest.min(paid.unwrap_or(u32::MAX));
        let (body, stream): (String, Box<dyn Stream>) = match config.provider.format {
            Format::OpenAi => (
                openai::request_body(
                    config,
                    messages,
                    tools,
                    searches,
                    (answer.name, longest),
                    most,
                )?,
                Box::new(openai::RoundState::new(
                    tool_rounds,
                    config
                        .provider
                        .routing
                        .map(|r| r.told_in)
                        .unwrap_or_default(),
                )),
            ),
            Format::Anthropic => (
                anthropic::request_body(config, messages, tools, searches, longest)?,
                Box::new(anthropic::Answer::new(tool_rounds)),
            ),
        };
        let mut words = false;
        let mut watch = |event: Event| {
            words |= matches!(event, Event::Text(_));
            on_event(event);
        };
        let guard = Guard::new(config, spent, asked, longest, most);
        let sent = chat(
            agent, config, url, headers, body, stream, guard, key, &mut watch, cancel,
        );
        let failure = match sent {
            Ok(round) => return Ok(round),
            Err(failure) => failure,
        };
        if words {
            return Err(failure.error);
        }
        if let Error::LowCredit { affordable, .. } = failure.error
            && affordable >= SHORTEST_ANSWER
            && !shortened
        {
            shortened = true;
            // A little below, because the price of the question is a guess.
            let limit = u32::try_from(affordable - affordable / 20).unwrap_or(u32::MAX);
            let limit = limit.min(answer.longest);
            if !std::mem::replace(&mut answer.short, true) {
                on_event(Event::LowCredit { max_tokens: limit });
            }
            answer.longest = limit;
            continue;
        }
        // Perhaps none of the companies that take less can do it: then any
        // may, and the answer is as long as the money pays for with them.
        if matches!(failure.error, Error::NotFound { .. })
            && most.is_some()
            && answer.prices.as_mut().is_some_and(Prices::widen)
        {
            continue;
        }
        // The limit is too large for the model, or goes by another name.
        if let Error::BadRequest { message, .. } = &failure.error
            && about_limit(message)
            && refused < MOST_REFUSED
            && answer.name != AnswerLimit::Nothing
        {
            refused += 1;
            match smaller(message, longest) {
                Some(limit) => answer.longest = limit,
                None if config.provider.format == Format::Anthropic => return Err(failure.error),
                None => {
                    answer.name = match (answer.name, refused) {
                        (AnswerLimit::MaxTokens, 1) => AnswerLimit::MaxCompletionTokens,
                        (AnswerLimit::MaxCompletionTokens, 1) => AnswerLimit::MaxTokens,
                        _ => AnswerLimit::Nothing,
                    }
                }
            }
            continue;
        }
        let (status, wait) = match failure.error {
            Error::RateLimited { retry_after } => (429, retry_after),
            Error::ModelUnavailable { status } => (status, failure.retry_after),
            error => return Err(error),
        };
        let wait = match wait {
            Some(seconds) => Duration::from_secs(seconds.max(1)),
            None => config.retry_pause * 2u32.saturating_pow(attempt),
        };
        if attempt >= config.retries || wait > LONGEST_PAUSE {
            return Err(failure.error);
        }
        attempt += 1;
        on_event(Event::Retrying(Retrying {
            wait,
            attempt,
            of: config.retries,
            status,
        }));
        pause(wait, cancel)?;
    }
}

fn pause(wait: Duration, cancel: &AtomicBool) -> Result<(), Error> {
    let until = Instant::now() + wait;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(POLL));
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

fn run_tool_call(call: &ToolCall, executor: &mut dyn ToolExecutor, cut_off: bool) -> String {
    let error = |message: String| serde_json::json!({ "error": message }).to_string();
    if call.function.name.trim().is_empty() {
        return error("The tool call had no tool name.".to_owned());
    }
    if serde_json::from_str::<Value>(&call.function.arguments).is_err() {
        if cut_off {
            return error(format!(
                "Not run: your answer reached its length limit, so the arguments for tool '{}' are not complete. Do it in smaller steps.",
                call.function.name
            ));
        }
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
    Head(Head),
    Bytes(Vec<u8>),
    End,
    Failed(Error),
}

struct Head {
    status: u16,
    /// Seconds.
    retry_after: Option<u64>,
    /// `X-RateLimit-Reset`, in Unix milliseconds.
    resets_at: Option<u64>,
    json: bool,
}

enum Method {
    /// With what it accepts.
    Get(&'static str),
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
    // Cancelled before anything was sent.
    if stop.load(Ordering::Relaxed) {
        return;
    }
    let result = match method {
        Method::Get(accept) => {
            let mut request = agent.get(&url).header("Accept", accept);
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
    let head = Wire::Head(Head {
        status: response.status().as_u16(),
        retry_after: header("retry-after").and_then(|value| value.trim().parse().ok()),
        resets_at: header("x-ratelimit-reset").and_then(unix_ms),
        json: header("content-type")
            .is_some_and(|value| value.trim_start().starts_with("application/json")),
    });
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

    fn head(&self, cancel: Option<&AtomicBool>, idle: Duration) -> Result<Head, Error> {
        match self.next(cancel, idle)? {
            Wire::Head(head) => Ok(head),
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
    head: &Head,
    key: &str,
) -> Error {
    let status = head.status;
    if (300..400).contains(&status) {
        return Error::Redirected { status };
    }
    let body = connection
        .body(cancel, idle, MAX_ERROR_BODY, true)
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&body);
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let metadata = json.pointer("/error/metadata");
    let refusal = Refusal {
        status,
        message: &extract_error_message(&json, &text),
        retry_after: head.retry_after,
        resets_at: head.resets_at.or_else(|| metadata.and_then(reset_in)),
        limit_source: metadata.map_or("", limit_source),
    };
    map_status(&refusal, now_ms(), key)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A time in Unix milliseconds. Some services write other things in the same
/// header, such as seconds from now; those are not read.
fn unix_ms(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|&n| n > 1_000_000_000_000)
}

/// OpenRouter repeats the rate limit headers in an error's metadata.
fn reset_in(metadata: &Value) -> Option<u64> {
    let headers = metadata.get("headers")?.as_object()?;
    let (_, value) = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("x-ratelimit-reset"))?;
    value.as_u64().or_else(|| unix_ms(value.as_str()?))
}

fn limit_source(metadata: &Value) -> &str {
    metadata
        .get("limit_source")
        .and_then(Value::as_str)
        .unwrap_or("")
}

// ---------------------------------------------------------------------------
// One chat request

/// One model response: its text, the tools it asked for, and usage.
pub(crate) struct Round {
    pub text: String,
    pub thinking: Thinking,
    /// It reached the length limit.
    pub cut_off: bool,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    /// The company that ran it, when the service tells.
    pub run_by: Option<String>,
    /// What it searched the web for.
    pub searched: Searched,
    /// See [`Message::parts`].
    pub parts: Vec<Value>,
    /// The service stopped in the middle of its searches; sent back as it
    /// is, the answer goes on.
    pub paused: bool,
}

/// A request that failed.
struct Failure {
    error: Error,
    /// Seconds to wait, for errors that have no place for them.
    retry_after: Option<u64>,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            retry_after: None,
        }
    }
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
    /// The texts that grow while the answer arrives, thinking included, and
    /// whether each is the arguments of a tool.
    fn growing(&self) -> Vec<(&str, bool)>;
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
    mut guard: Guard<'_>,
    key: &str,
    on_event: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<Round, Failure> {
    let idle = config.idle_timeout;
    let connection = start_request(agent, url, headers, Method::Post(body))?;
    let head = connection.head(Some(cancel), idle)?;
    if head.status != 200 {
        return Err(Failure {
            error: status_error(&connection, Some(cancel), idle, &head, key),
            retry_after: head.retry_after,
        });
    }
    if head.json {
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
            _ => return Err(Error::ConnectionLost.into()),
        };
        received += bytes.len();
        if received > MAX_STREAM_BYTES {
            return Err(Error::TooLarge.into());
        }
        if !state.saw_event() && start.len() < MAX_ERROR_BODY {
            let room = MAX_ERROR_BODY - start.len();
            start.extend_from_slice(&bytes[..bytes.len().min(room)]);
        }
        for data in parser.push(&bytes) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled.into());
            }
            state.event(&data, key, on_event)?;
        }
        // Leaving here closes the connection, which ends the bill.
        guard.look(&*state, on_event)?;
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
            return Err(error.into());
        }
        return Err(Error::InvalidResponse {
            message: "The server returned an empty response.".to_owned(),
        }
        .into());
    }
    if !parser.is_done() && !state.complete() {
        // The connection closed in the middle of the answer.
        return Err(Error::ConnectionLost.into());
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
    #[serde(default)]
    metadata: Option<Value>,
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
        Some(status) => {
            let metadata = error.metadata.as_ref();
            let refusal = Refusal {
                status,
                message: &message,
                retry_after: None,
                resets_at: metadata.and_then(reset_in),
                limit_source: metadata.map_or("", limit_source),
            };
            map_status(&refusal, now_ms(), key)
        }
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

/// The words in an error body; `json` is the same body, if it is JSON.
fn extract_error_message(json: &Value, body: &str) -> String {
    for pointer in ["/error/message", "/error", "/message", "/detail"] {
        if let Some(message) = json
            .pointer(pointer)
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

/// Lists the companies that run the chosen model. Nobody is asked where the
/// service has no such choice. The key is sent if there is one: OpenRouter
/// then says more.
pub fn list_runners(config: &Config, key: &ApiKey) -> Result<Vec<RunnerOffer>, Error> {
    let Some(routing) = &config.provider.routing else {
        return Ok(Vec::new());
    };
    check_endpoint(&config.provider.base_url)?;
    let headers = if key.is_empty() {
        Headers::new()
    } else {
        request_headers(config, key)?
    };
    let url = routing::list_url(config, &routing.list);
    let secret = key.expose_secret();
    let body = get_json(&build_agent(config), config, &url, &headers, secret)?;
    routing::parse_runners(&body, &config.model, &routing.list)
}

fn get_json(
    agent: &ureq::Agent,
    config: &Config,
    url: &str,
    headers: &Headers,
    key: &str,
) -> Result<Vec<u8>, Error> {
    let idle = config.idle_timeout;
    let connection = start_request(agent, url, headers, Method::Get("application/json"))?;
    let head = connection.head(None, idle)?;
    if head.status != 200 {
        return Err(status_error(&connection, None, idle, &head, key));
    }
    connection.body(None, idle, MAX_JSON_BODY, false)
}

/// Reads something at most `limit` bytes long from a service that needs no
/// key. It learns only the name of the program.
pub(crate) fn get_bytes(
    url: &str,
    accept: &'static str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    let config = Config {
        idle_timeout: Duration::from_secs(20),
        ..Config::default()
    };
    let name = ureq::http::HeaderValue::from_static("Nexis");
    let headers = vec![("User-Agent", name)];
    let agent = build_agent(&config);
    let connection = start_request(&agent, url, &headers, Method::Get(accept))?;
    let head = connection.head(Some(cancel), config.idle_timeout)?;
    if head.status != 200 {
        let idle = config.idle_timeout;
        return Err(status_error(&connection, Some(cancel), idle, &head, ""));
    }
    connection.body(Some(cancel), config.idle_timeout, limit, false)
}

/// Posts JSON with the key and reads a JSON answer at most `limit` long.
pub(crate) fn ask_json(
    config: &Config,
    key: &ApiKey,
    url: &str,
    body: Option<String>,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    check_endpoint(url)?;
    let headers = request_headers(config, key)?;
    let method = body.map_or(Method::Get("application/json"), Method::Post);
    let connection = start_request(&build_agent(config), url, &headers, method)?;
    let idle = config.idle_timeout;
    let head = connection.head(Some(cancel), idle)?;
    if head.status != 200 {
        let secret = key.expose_secret();
        return Err(status_error(&connection, Some(cancel), idle, &head, secret));
    }
    connection.body(Some(cancel), idle, limit, false)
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
    let head = connection.head(Some(cancel), idle)?;
    if head.status != 200 {
        return Err(status_error(&connection, Some(cancel), idle, &head, ""));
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
            metadata: None,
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
