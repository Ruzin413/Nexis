//! "Sign in with OpenRouter": the documented PKCE browser login
//! (openrouter.ai/docs/guides/overview/auth/oauth, read on 2026-12-22).
//!
//! The browser opens OpenRouter's page; when the user agrees it returns to a
//! port of this PC that only this program listens on, with a one-time code.
//! The code is worth nothing without the verifier, which never leaves this
//! program except to OpenRouter over https.

use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::{post_json, query_escape};
use crate::config::Config;
use crate::error::Error;
use crate::key::ApiKey;
use crate::provider::Provider;
use crate::sha256::sha256;

/// OpenRouter's codes expire after ten minutes.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(600);
/// The browser sends a short GET request; more is not read.
const MAX_REQUEST: usize = 16 * 1024;
const PAGE: &str = "<!doctype html><meta charset=utf-8><title>Nexis</title>\
<body style=\"font:16px 'Segoe UI',sans-serif;margin:15vh auto;max-width:28em;text-align:center\">";

/// A login under way: open [`SignIn::url`] in the browser, then
/// [`SignIn::finish`] on a thread of its own.
pub struct SignIn {
    listener: TcpListener,
    url: String,
    verifier: String,
    state: String,
    provider: Provider,
}

impl SignIn {
    /// Starts listening on a free local port. `provider` is OpenRouter, or
    /// a test server standing in for it.
    pub fn start(provider: Provider) -> Result<Self, Error> {
        let failed = |_| Error::Config {
            message: "Could not listen for the browser's answer on this PC.".to_owned(),
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        let verifier = base64url(&random_bytes());
        let state = base64url(&random_bytes());
        // `{base}/api/v1` is the API; the page is at the site's root.
        let site = provider.base_url.trim_end_matches("/api/v1");
        let url = format!(
            "{site}/auth?callback_url={}&code_challenge={}&code_challenge_method=S256&state={state}&key_label=Nexis",
            query_escape(&format!("http://localhost:{port}/callback")),
            base64url(&sha256(verifier.as_bytes())),
        );
        Ok(Self {
            listener,
            url,
            verifier,
            state,
            provider,
        })
    }

    /// The page the user agrees on.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits for the browser to come back and turns its code into a key,
    /// bound to the service's host.
    pub fn finish(self, cancel: &AtomicBool, timeout: Duration) -> Result<ApiKey, Error> {
        let code = self.wait_for_code(cancel, timeout)?;
        let body = json!({
            "code": code,
            "code_verifier": self.verifier,
            "code_challenge_method": "S256",
        })
        .to_string();
        let host = self.provider.host().unwrap_or_default();
        let config = Config::for_provider(self.provider, "");
        let url = format!("{}/auth/keys", config.provider.base_url);
        let answer = post_json(&config, &url, body, cancel)?;
        serde_json::from_slice::<Value>(&answer)
            .ok()
            .and_then(|v| v.get("key")?.as_str().map(|k| ApiKey::for_host(k, &host)))
            .filter(|key| !key.is_empty())
            .ok_or_else(|| Error::InvalidResponse {
                message: "OpenRouter's answer held no key.".to_owned(),
            })
    }

    fn wait_for_code(&self, cancel: &AtomicBool, timeout: Duration) -> Result<String, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            match self.listener.accept() {
                Ok((stream, _)) => match self.answer(stream) {
                    Some(result) => return result,
                    // The browser asking for an icon, or somebody else.
                    None => continue,
                },
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Reads one request. `None` when it is not the answer waited for.
    fn answer(&self, mut stream: TcpStream) -> Option<Result<String, Error>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .ok()?;
        let request = read_head(&mut stream)?;
        let path = request.strip_prefix("GET ")?.split(' ').next()?;
        let answer = callback(path, &self.state);
        let (status, text) = match &answer {
            None => ("404 Not Found", "Nothing is here."),
            Some(Ok(_)) => (
                "200 OK",
                "Nexis has your answer. Close this page and go back to Nexis to see whether the sign-in worked.",
            ),
            Some(Err(_)) => (
                "200 OK",
                "You did not agree, so Nexis was not signed in. You can close this page.",
            ),
        };
        let page = format!("{PAGE}<p>{text}</p>");
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        answer
    }
}

fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buffer = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 || head.len() + read > MAX_REQUEST {
            return None;
        }
        head.extend_from_slice(&buffer[..read]);
    }
    String::from_utf8(head).ok()
}

/// What a request to the local port says. `None` when it is not the
/// callback of this login. Refusing comes back without the state.
fn callback(path: &str, state: &str) -> Option<Result<String, Error>> {
    let query = path.strip_prefix("/callback")?.strip_prefix('?')?;
    let value = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| unescape(v))
    };
    if let Some(code) = value("code").filter(|c| !c.is_empty()) {
        return (value("state").as_deref() == Some(state)).then_some(Ok(code));
    }
    value("error").map(|_| Err(Error::Cancelled))
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| (*b as char).to_digit(16))
                .map(|d| d as u8)
        };
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high << 4 | low);
                i += 3;
            }
            (b'+', ..) => {
                out.push(b' ');
                i += 1;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 32 unpredictable bytes. The standard library seeds each thread's first
/// `RandomState` with 128 bits from the operating system's secure random
/// numbers, which is the only safe way to them without another dependency;
/// four fresh threads give 512 bits, mixed down with SHA-256.
fn random_bytes() -> [u8; 32] {
    let mut seed = Vec::new();
    let threads: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let state = RandomState::new();
                [0u64, 1, 2, 3].map(|n| state.hash_one(n))
            })
        })
        .collect();
    for thread in threads {
        for n in thread.join().unwrap_or_default() {
            seed.extend_from_slice(&n.to_le_bytes());
        }
    }
    sha256(&seed)
}

fn base64url(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .fold(0u32, |n, b| n << 8 | u32::from(*b))
            .wrapping_shl(8 * (3 - chunk.len() as u32));
        for i in 0..=chunk.len() {
            out.push(SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_challenge_matches_rfc_7636() {
        // Appendix B of RFC 7636.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            base64url(&sha256(verifier.as_bytes())),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        // RFC 4648 section 10, without padding.
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
        ] {
            assert_eq!(base64url(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn verifiers_are_long_and_never_repeat() {
        let made: std::collections::HashSet<String> =
            (0..50).map(|_| base64url(&random_bytes())).collect();
        assert_eq!(made.len(), 50);
        // RFC 7636 asks for 43 to 128 characters.
        assert!(made.iter().all(|v| v.len() == 43));
    }

    #[test]
    fn only_this_logins_callback_is_taken() {
        let ok = callback("/callback?code=a%2Fb&state=s1", "s1");
        assert_eq!(ok.unwrap().unwrap(), "a/b");
        assert!(callback("/callback?code=a&state=other", "s1").is_none());
        assert!(callback("/callback?code=a", "s1").is_none());
        assert!(callback("/favicon.ico", "s1").is_none());
        assert!(callback("/callback", "s1").is_none());
        let denied = callback("/callback?error=access_denied", "s1").unwrap();
        assert!(matches!(denied, Err(Error::Cancelled)));
    }

    proptest! {
        #[test]
        fn any_request_is_survived(path in ".{0,80}") {
            let _ = callback(&path, "s");
            let _ = callback(&format!("/callback?{path}"), "s");
        }
    }
}
