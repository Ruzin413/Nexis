//! A fake HTTP server for the client tests: it records each request and
//! answers as the test says.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ed_ai_client::{Config, Provider, StreamUsage, ToolDefinition};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl RecordedRequest {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("request body is JSON")
    }
}

pub struct FakeServer {
    pub addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
    pub requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl FakeServer {
    pub fn start<F>(expected_requests: usize, handler: F) -> Self
    where
        F: Fn(usize, &RecordedRequest, &mut TcpStream) + Send + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake server");
        let addr = listener.local_addr().expect("local addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            for index in 0..expected_requests {
                let mut stream = accept(&listener, index);
                let request = read_request(&stream);
                recorded.lock().unwrap().push(request.clone());
                handler(index, &request, &mut stream);
                let _ = stream.flush();
                let _ = stream.shutdown(Shutdown::Write);
            }
        });
        Self {
            addr,
            handle: Some(handle),
            requests,
        }
    }

    pub fn base(&self) -> String {
        format!("http://{}/api/v1", self.addr)
    }

    pub fn finish(mut self) -> Vec<RecordedRequest> {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("fake server thread panicked");
        }
        self.requests.lock().unwrap().clone()
    }
}

/// How long the server waits for a request, so that one that never comes
/// fails its test instead of holding it up for good.
const LIMIT: Duration = Duration::from_secs(30);

fn accept(listener: &TcpListener, index: usize) -> TcpStream {
    listener.set_nonblocking(true).expect("poll for requests");
    let began = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).expect("wait for bytes");
                stream.set_read_timeout(Some(LIMIT)).expect("time limit");
                return stream;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(began.elapsed() < LIMIT, "request {index} never came");
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("accept fake request: {e}"),
        }
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            drop(handle);
        }
    }
}

pub fn read_request(stream: &TcpStream) -> RecordedRequest {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut request_line = String::new();
    reader.read_line(&mut request_line).expect("request line");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();

    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("header line");
        if line == "\r\n" || line == "\n" || line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }

    let length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body).expect("request body");
    }
    RecordedRequest {
        method,
        path,
        headers,
        body,
    }
}

pub fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    extra_headers: &[(&str, &str)],
    body: &str,
) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        429 => "Too Many Requests",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in extra_headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

pub fn write_sse(stream: &mut TcpStream, chunks: &[Vec<u8>]) {
    let _ = stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n",
    );
    for chunk in chunks {
        if chunk.is_empty() {
            continue;
        }
        let header = format!("{:x}\r\n", chunk.len());
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(chunk);
        let _ = stream.write_all(b"\r\n");
        let _ = stream.flush();
    }
    let _ = stream.write_all(b"0\r\n\r\n");
    let _ = stream.flush();
}

pub fn sse_body(values: &[Value]) -> Vec<u8> {
    let mut body = String::from(": OPENROUTER PROCESSING\r\n\r\n");
    for value in values {
        body.push_str(&format!("data: {value}\r\n\r\n"));
    }
    body.push_str("data: [DONE]\r\n\r\n");
    body.into_bytes()
}

pub fn split_bytes(bytes: &[u8], chunk_size: usize) -> Vec<Vec<u8>> {
    bytes
        .chunks(chunk_size)
        .map(|chunk| chunk.to_vec())
        .collect()
}

/// A service at `base` that is asked for usage in the stream, as OpenAI is.
pub fn local(base: &str) -> Provider {
    Provider {
        stream_usage: StreamUsage::Ask,
        ..Provider::custom("test", "Test", base)
    }
}

pub fn config_for(server: &FakeServer) -> Config {
    Config {
        provider: local(&server.base()),
        model: "test/model".to_owned(),
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(5),
        retries: 0,
        ..Config::default()
    }
}

pub fn outline_tool() -> ToolDefinition {
    ToolDefinition::function(
        "get_outline",
        "Get the document outline",
        json!({
            "type": "object",
            "properties": {"section": {"type": "integer"}},
            "required": ["section"]
        }),
    )
}
