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

    #[error("{}", rate_limited_message(*.retry_after))]
    RateLimited { retry_after: Option<u64> },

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
        400 | 413 | 422 => Error::BadRequest { status, message },
        401 => Error::BadKey,
        402 => Error::OutOfCredit,
        403 => Error::Forbidden { message },
        404 => Error::NotFound { message },
        408 | 504 => Error::Timeout,
        429 => Error::RateLimited { retry_after },
        502 | 503 | 529 => Error::ModelUnavailable { status },
        other => Error::Server {
            status: other,
            message,
        },
    }
}
