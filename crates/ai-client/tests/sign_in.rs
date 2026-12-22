//! The OpenRouter login against a server standing in for OpenRouter, with
//! this test as the browser.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use common::{FakeServer, local, write_json_response};
use ed_ai_client::{Error, SignIn};

/// The port and the state in the address the browser was sent to.
fn port_and_state(url: &str) -> (u16, String) {
    let port = url
        .split("localhost%3A")
        .nth(1)
        .and_then(|r| r.split("%2F").next())
        .and_then(|p| p.parse().ok())
        .expect("callback port");
    let state = url.split("&state=").nth(1).expect("state");
    (port, state.split('&').next().unwrap().to_owned())
}

fn browse(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("callback port is open");
    write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

#[test]
fn the_code_is_exchanged_for_a_key() {
    let server = FakeServer::start(1, |_, _, stream| {
        write_json_response(stream, 200, &[], r#"{"key":"sk-or-made-up","user_id":"u"}"#);
    });
    let sign_in = SignIn::start(local(&server.base())).expect("listening");
    let url = sign_in.url().to_owned();
    assert!(url.starts_with(&format!("http://{}/auth?callback_url=", server.addr)));
    assert!(url.contains("&code_challenge_method=S256&"));
    let (port, state) = port_and_state(&url);
    let waiting =
        thread::spawn(move || sign_in.finish(&AtomicBool::new(false), Duration::from_secs(20)));
    assert!(browse(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
    // Another page's guess does not end the login.
    assert!(browse(port, "/callback?code=stolen&state=guess").starts_with("HTTP/1.1 404"));
    let page = browse(port, &format!("/callback?code=one-time&state={state}"));
    assert!(page.starts_with("HTTP/1.1 200 OK") && page.contains("go back to Nexis"));
    assert!(!page.contains("one-time"));
    let key = waiting.join().unwrap().expect("a key");
    assert!(!key.is_empty());
    assert!(!format!("{key:?}").contains("made-up"));

    let requests = server.finish();
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, "/api/v1/auth/keys");
    let sent = requests[0].json();
    assert_eq!(sent["code"], "one-time");
    assert_eq!(sent["code_challenge_method"], "S256");
    let verifier = sent["code_verifier"].as_str().unwrap();
    assert_eq!(verifier.len(), 43);
    assert!(
        !url.contains(verifier),
        "the verifier stays off the address"
    );
}

#[test]
fn refusing_cancelling_and_waiting_too_long_end_the_login() {
    let start = || SignIn::start(local("http://127.0.0.1:9/api/v1")).expect("listening");
    let sign_in = start();
    let (port, _) = port_and_state(sign_in.url());
    let waiting =
        thread::spawn(move || sign_in.finish(&AtomicBool::new(false), Duration::from_secs(20)));
    browse(port, "/callback?error=access_denied");
    assert_eq!(waiting.join().unwrap().unwrap_err(), Error::Cancelled);

    let cancelled = start().finish(&AtomicBool::new(true), Duration::from_secs(20));
    assert_eq!(cancelled.unwrap_err(), Error::Cancelled);
    let late = start().finish(&AtomicBool::new(false), Duration::ZERO);
    assert_eq!(late.unwrap_err(), Error::Timeout);
}

#[test]
fn a_refused_code_is_an_error() {
    let server = FakeServer::start(1, |_, _, stream| {
        write_json_response(stream, 403, &[], r#"{"error":{"message":"Invalid code"}}"#);
    });
    let sign_in = SignIn::start(local(&server.base())).expect("listening");
    let (port, state) = port_and_state(sign_in.url());
    let waiting =
        thread::spawn(move || sign_in.finish(&AtomicBool::new(false), Duration::from_secs(20)));
    browse(port, &format!("/callback?code=old&state={state}"));
    assert!(waiting.join().unwrap().is_err());
}
