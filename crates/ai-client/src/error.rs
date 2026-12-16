//! Errors shown to the user in plain language.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error(
        "The API key was rejected (401). Check or replace your OpenRouter API key in Settings."
    )]
    BadKey,

    #[error(
        "Your OpenRouter account is out of credit (402). Add credit to your OpenRouter account and try again."
    )]
    OutOfCredit,

    #[error("{}", rate_limited_message(*.retry_after))]
    RateLimited { retry_after: Option<u64> },

    #[error(
        "The chosen model or provider is unavailable right now ({status}). Try again, or choose a different model in Settings."
    )]
    ModelUnavailable { status: u16 },

    #[error("Could not reach OpenRouter. Check your internet connection and try again.")]
    NoConnection,

    #[error(
        "The connection to OpenRouter was interrupted. Check your internet connection and try again."
    )]
    ConnectionLost,

    #[error("OpenRouter took too long to respond. Try again.")]
    Timeout,

    #[error("The request was cancelled.")]
    Cancelled,

    #[error(
        "Stopped after {limit} rounds of tool calls because the model kept asking for tools. Try a simpler request or a different model."
    )]
    TooManyRounds { limit: u32 },

    #[error("OpenRouter rejected the request (400): {message}")]
    BadRequest { message: String },

    #[error("OpenRouter refused the request (403): {message}")]
    Forbidden { message: String },

    #[error("OpenRouter could not find the requested model or resource (404): {message}")]
    NotFound { message: String },

    #[error("OpenRouter returned an error ({status}): {message}")]
    Server { status: u16, message: String },

    #[error("The OpenRouter stream ended with an error: {message}")]
    StreamError { message: String },

    #[error("OpenRouter sent an unexpected response: {message}")]
    InvalidResponse { message: String },

    #[error("Could not use the system credential store: {message}")]
    KeyStore { message: String },

    #[error("{message}")]
    Config { message: String },

    #[error(
        "The endpoint answered with a redirect ({status}), which is not followed so the key and document text stay with the address in Settings. Enter the final address in Settings."
    )]
    Redirected { status: u16 },

    #[error("The response from the server was larger than allowed and was stopped.")]
    TooLarge,
}

fn rate_limited_message(retry_after: Option<u64>) -> String {
    match retry_after {
        Some(seconds) => format!(
            "OpenRouter is limiting requests right now (429). Try again in {seconds} seconds."
        ),
        None => "OpenRouter is limiting requests right now (429). Wait a moment and try again."
            .to_owned(),
    }
}

/// Longest server-supplied message kept in an error, in characters.
const MAX_MESSAGE_CHARS: usize = 500;

/// Removes the API key from a server-supplied message, so it can never reach
/// an error, and shortens the message. The key is removed before shortening,
/// so a cut cannot leave part of it behind.
pub(crate) fn redact(message: &str, key: &str) -> String {
    let message = if key.is_empty() {
        message.to_owned()
    } else {
        message.replace(key, "[redacted]")
    };
    let mut short: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_MESSAGE_CHARS)
        .collect();
    if message.chars().nth(MAX_MESSAGE_CHARS).is_some() {
        short.push('…');
    }
    short
}

pub(crate) fn map_status(
    status: u16,
    retry_after: Option<u64>,
    server_message: &str,
    key: &str,
) -> Error {
    let message = redact(server_message, key);
    match status {
        400 => Error::BadRequest { message },
        401 => Error::BadKey,
        402 => Error::OutOfCredit,
        403 => Error::Forbidden { message },
        404 => Error::NotFound { message },
        408 | 504 => Error::Timeout,
        429 => Error::RateLimited { retry_after },
        502 | 503 => Error::ModelUnavailable { status },
        other => Error::Server {
            status: other,
            message,
        },
    }
}
