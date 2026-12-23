//! Errors shown to the user in plain language.

use thiserror::Error;

/// What went wrong, in words that do not name the service; the app adds
/// the service's name where it helps.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("The API key was rejected (401). Check or replace the key in Settings.")]
    BadKey,

    #[error("No API key is saved for this service. Enter one in Settings.")]
    MissingKey,

    #[error(
        "The account is out of credit or needs billing set up (402). Add credit with the service and try again."
    )]
    OutOfCredit,

    /// The key has its own spending limit, and that is used up; the account
    /// may still have credit.
    #[error(
        "This API key has reached its own spending limit. Raise the key's limit with the service, or use another key."
    )]
    KeyLimit,

    /// The credit left pays only for an answer of this many tokens.
    #[error(
        "The credit left is not enough for this request (402): it pays for {affordable} tokens of answer. {} and try again.",
        if *.key_limit { "Raise the API key's spending limit" } else { "Add credit with the service" }
    )]
    LowCredit { affordable: u64, key_limit: bool },

    #[error("{}", rate_limited_message(*.retry_after))]
    RateLimited { retry_after: Option<u64> },

    /// A day's requests are used up. `resets_at` is in Unix milliseconds;
    /// `unlock` is the credit to add for more free requests a day, and how
    /// many, when the service says.
    #[error(
        "Today's {}requests are used up (429). Try again tomorrow, or use another model or service.",
        if *.free { "free " } else { "" }
    )]
    DailyLimit {
        free: bool,
        resets_at: Option<u64>,
        unlock: Option<(u64, u64)>,
    },

    /// Nobody runs the model under the asked privacy rules.
    #[error(
        "Every service that runs this model may keep or learn from what you send (404), which is not allowed in Settings. Allow it there, or choose another model."
    )]
    DataPolicy,

    /// The choice of who runs the model leaves nobody.
    #[error("{}", no_runner_message(*.why, *.status))]
    NoRunner { why: NoRunner, status: u16 },

    #[error(
        "The chosen model or service is unavailable right now ({status}). Try again, or choose a different model in Settings."
    )]
    ModelUnavailable { status: u16 },

    #[error("Could not reach the service. Check your internet connection and try again.")]
    NoConnection,

    #[error(
        "The connection to the service was interrupted. Check your internet connection and try again."
    )]
    ConnectionLost,

    #[error("The service took too long to respond. Try again.")]
    Timeout,

    #[error("The request was cancelled.")]
    Cancelled,

    #[error(
        "Stopped after {limit} rounds of tool calls because the model kept asking for tools. Try a simpler request or a different model."
    )]
    TooManyRounds { limit: u32 },

    /// The model wrote the same again and again, or without end.
    #[error("The model got stuck and was stopped.")]
    Stuck,

    /// The question cost as much as the user allows for one.
    #[error("Stopped because this question reached the limit of ${limit}.")]
    MoneyLimit { limit: f64 },

    #[error(
        "This model cannot edit files: the service refused a request that offered it tools ({message}). Choose another model in Settings."
    )]
    ToolsRefused { message: String },

    #[error("The service rejected the request ({status}): {message}")]
    BadRequest { status: u16, message: String },

    #[error("The service refused the request (403): {message}")]
    Forbidden { message: String },

    #[error("The service could not find the requested model or address (404): {message}")]
    NotFound { message: String },

    #[error("The service returned an error ({status}): {message}")]
    Server { status: u16, message: String },

    #[error("The answer stopped with an error: {message}")]
    StreamError { message: String },

    #[error("The service sent an unexpected response: {message}")]
    InvalidResponse { message: String },

    #[error("Could not use the system credential store: {message}")]
    KeyStore { message: String },

    #[error(
        "The saved key belongs to {key_host}, so it was not sent to {host}. Enter the key for this address in Settings."
    )]
    KeyForOtherHost { key_host: String, host: String },

    #[error("{message}")]
    Config { message: String },

    #[error(
        "The service answered with a redirect ({status}), which is not followed so the key and document text stay with the address in Settings. Enter the final address in Settings."
    )]
    Redirected { status: u16 },

    #[error("The response from the server was larger than allowed and was stopped.")]
    TooLarge,
}

/// Why no company is left to run the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoRunner {
    /// None of the chosen ones runs it now, or all are marked as never.
    Chosen,
    /// The chosen ones do not answer.
    Down,
    /// The chosen ones run it without tools.
    Tools,
    /// Nobody who runs it keeps nothing.
    KeepNothing,
    /// The chosen ones may keep what is sent, which is not allowed.
    ChosenKeep,
}

fn no_runner_message(why: NoRunner, status: u16) -> String {
    match why {
        NoRunner::Chosen => format!(
            "None of the companies you allow runs this model now ({status}). Tick another one in Settings, under \u{201c}Who runs the model\u{201d}, or choose Automatic there."
        ),
        NoRunner::Down => format!(
            "The companies you chose to run this model do not answer now ({status}). Try again, or let others take over in Settings, under \u{201c}Who runs the model\u{201d}."
        ),
        NoRunner::Tools => format!(
            "The companies you allow run this model without the tools that edit files ({status}). Tick another one in Settings, under \u{201c}Who runs the model\u{201d}, or choose Automatic there."
        ),
        NoRunner::ChosenKeep => format!(
            "The companies you chose to run this model may keep what you send ({status}), and you allow only companies that keep nothing. Tick another one in Settings, under \u{201c}Who runs the model\u{201d}, or turn that rule off."
        ),
        NoRunner::KeepNothing => format!(
            "No company that keeps nothing of what you send can run this model now ({status}). Turn off \u{201c}Only companies that keep nothing\u{201d} in Settings, or choose another model. The account with the service can have the same rule."
        ),
    }
}

fn rate_limited_message(retry_after: Option<u64>) -> String {
    match retry_after {
        Some(seconds) => format!(
            "The service is limiting requests right now (429). Try again in {seconds} seconds."
        ),
        None => "The service is limiting requests right now (429). Wait a moment and try again."
            .to_owned(),
    }
}

/// Longest server-supplied message kept in an error, in characters.
const MAX_MESSAGE_CHARS: usize = 500;
/// The same for a refusal that names the companies each rule removed.
const MAX_STEPS_CHARS: usize = 20_000;

/// Removes the API key from a server-supplied message, so it can never reach
/// an error, and shortens the message. The key is removed before shortening,
/// so a cut cannot leave part of it behind.
pub(crate) fn redact(message: &str, key: &str) -> String {
    shorten(message, key, MAX_MESSAGE_CHARS)
}

fn shorten(message: &str, key: &str, longest: usize) -> String {
    let message = if key.is_empty() {
        message.to_owned()
    } else {
        message.replace(key, "[redacted]")
    };
    let mut short: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(longest)
        .collect();
    if message.chars().nth(longest).is_some() {
        short.push('…');
    }
    short
}

/// What a service said when it refused a request.
#[derive(Default)]
pub(crate) struct Refusal<'a> {
    pub status: u16,
    pub message: &'a str,
    /// Seconds.
    pub retry_after: Option<u64>,
    /// Unix milliseconds.
    pub resets_at: Option<u64>,
    /// OpenRouter's name for the limit that was reached.
    pub limit_source: &'a str,
}

pub(crate) fn map_status(refusal: &Refusal, now_ms: u64, key: &str) -> Error {
    let status = refusal.status;
    let message = redact(refusal.message, key);
    let key_limit = refusal.limit_source.contains("key_limit");
    match status {
        400 | 413 | 422 => Error::BadRequest { status, message },
        401 => Error::BadKey,
        402 => match number_after(&message, "can only afford ") {
            Some(affordable) if affordable > 0 => Error::LowCredit {
                affordable,
                key_limit,
            },
            _ if key_limit => Error::KeyLimit,
            _ => Error::OutOfCredit,
        },
        // OpenRouter says it so too.
        403 if key_limit || message.starts_with("Key limit exceeded") => Error::KeyLimit,
        403 => Error::Forbidden { message },
        // Which rule removed whom is read later, from the whole message.
        404 if refusal.message.contains(crate::routing::STEPS) => Error::NotFound {
            message: shorten(refusal.message, key, MAX_STEPS_CHARS),
        },
        404 if message.to_lowercase().contains("data policy")
            // That one is about companies that keep nothing at all.
            && !message.to_lowercase().contains("zero data retention") =>
        {
            Error::DataPolicy
        }
        404 => Error::NotFound { message },
        408 | 504 => Error::Timeout,
        429 if refusal.limit_source.contains("daily") || message.contains("per-day") => {
            Error::DailyLimit {
                free: message.contains("free") || refusal.limit_source.contains("free"),
                resets_at: refusal.resets_at,
                unlock: number_after(&message, "Add ")
                    .zip(number_after(&message, "credits to unlock ")),
            }
        }
        429 => Error::RateLimited {
            retry_after: refusal.retry_after.or_else(|| {
                refusal
                    .resets_at
                    .map(|at| at.saturating_sub(now_ms).div_ceil(1000))
            }),
        },
        502 | 503 | 529 => Error::ModelUnavailable { status },
        other => Error::Server {
            status: other,
            message,
        },
    }
}

/// The whole number right after `words`.
fn number_after(message: &str, words: &str) -> Option<u64> {
    let rest = &message[message.find(words)? + words.len()..];
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    rest[..digits].parse().ok()
}
