//! A local stand-in for OpenRouter, for tests and for looking at the window
//! without a key or a network (`ed-app --fake-ai`). It lists three models
//! and answers every spreadsheet request the same way: it reads a range,
//! proposes a small table with a total, then says what it proposed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Longest request body read, in bytes.
const MAX_BODY: usize = 8 * 1024 * 1024;

pub struct FakeServer {
    /// The chat completions URL.
    pub endpoint: String,
    /// Request bodies received, oldest first. Tests read them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub bodies: Arc<Mutex<Vec<String>>>,
}

/// Starts the server on a free local port. `delay` is the pause between
/// streamed pieces, to make streaming visible.
pub fn start(delay: Duration) -> std::io::Result<FakeServer> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = format!("http://{}/api/v1/chat/completions", listener.local_addr()?);
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&bodies);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let recorded = Arc::clone(&recorded);
            thread::spawn(move || {
                let _ = answer(stream, &recorded, delay);
            });
        }
    });
    Ok(FakeServer { endpoint, bodies })
}

fn answer(
    mut stream: TcpStream,
    recorded: &Mutex<Vec<String>>,
    delay: Duration,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0).min(MAX_BODY);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body = String::from_utf8_lossy(&body).into_owned();

    if request_line.starts_with("GET") && request_line.contains("/models") {
        return write_json(&mut stream, MODELS);
    }
    if let Ok(mut list) = recorded.lock() {
        list.push(body.clone());
    }
    write_events(&mut stream, &reply(&body), delay)
}

const MODELS: &str = r#"{"data":[
{"id":"fake/careful","name":"Fake: Careful","context_length":128000,"supported_parameters":["tools"],"pricing":{"prompt":"0.0000025","completion":"0.00001"}},
{"id":"fake/quick:free","name":"Fake: Quick (free)","supported_parameters":["tools"],"pricing":{"prompt":"0","completion":"0"}},
{"id":"fake/cheap","name":"Fake: Cheap","supported_parameters":["tools"],"pricing":{"prompt":"0.00000015","completion":"0.0000006"}}
]}"#;

/// The table the fake proposes.
pub const TABLE_ROWS: &str =
    r#"[["Item","Amount"],["Apples",12],["Pears",30],["Total","=SUM(B2:B3)"]]"#;

/// The scripted answer for one request body.
fn reply(body: &str) -> Vec<String> {
    if !body.contains("\"tools\":") {
        return text_answer(&[
            "This is the fake model. ",
            "It read the document text but cannot change the document.",
        ]);
    }
    let last_user = body.rfind("\"role\":\"user\"").unwrap_or(0);
    let tool_results = body[last_user..].matches("\"role\":\"tool\"").count();
    match tool_results {
        0 => tool_round("c1", "read_range", r#"{"range":"A1:D20"}"#),
        1 => tool_round(
            "c2",
            "set_cells",
            &format!(r#"{{"start":"A1","rows":{TABLE_ROWS}}}"#),
        ),
        _ => text_answer(&[
            "I proposed a small table ",
            "with a total in B4. Review it and accept or reject it.",
        ]),
    }
}

fn text_answer(parts: &[&str]) -> Vec<String> {
    let mut events: Vec<String> = parts
        .iter()
        .map(|p| {
            format!(
                r#"{{"choices":[{{"index":0,"delta":{{"content":{}}}}}]}}"#,
                quote(p)
            )
        })
        .collect();
    events.push(
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":300,"completion_tokens":20,"total_tokens":320,"cost":0.0012}}"#
            .to_owned(),
    );
    events
}

fn tool_round(id: &str, name: &str, arguments: &str) -> Vec<String> {
    vec![
        format!(
            r#"{{"choices":[{{"index":0,"delta":{{"role":"assistant","tool_calls":[{{"index":0,"id":"{id}","type":"function","function":{{"name":"{name}","arguments":{}}}}}]}}}}]}}"#,
            quote(arguments)
        ),
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":100,"completion_tokens":10,"total_tokens":110,"cost":0.0004}}"#
            .to_owned(),
    ]
}

/// A JSON string literal.
fn quote(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_json(stream: &mut TcpStream, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

/// Streams server-sent events, one chunk each, pausing between them.
fn write_events(stream: &mut TcpStream, events: &[String], delay: Duration) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    )?;
    let mut chunk = |data: &str| -> std::io::Result<()> {
        write!(stream, "{:x}\r\n{data}\r\n", data.len())?;
        stream.flush()
    };
    chunk(": OPENROUTER PROCESSING\n\n")?;
    for event in events {
        thread::sleep(delay);
        chunk(&format!("data: {event}\n\n"))?;
    }
    chunk("data: [DONE]\n\n")?;
    stream.write_all(b"0\r\n\r\n")?;
    stream.flush()
}
