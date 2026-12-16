use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, ToolCall, ToolDefinition, Usage, list_models, run,
};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl RecordedRequest {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("request body is JSON")
    }
}

struct FakeServer {
    addr: SocketAddr,
    handle: Option<JoinHandle<()>>,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl FakeServer {
    fn start<F>(expected_requests: usize, handler: F) -> Self
    where
        F: Fn(usize, &RecordedRequest, &mut TcpStream) + Send + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind fake server");
        let addr = listener.local_addr().expect("local addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            for index in 0..expected_requests {
                let (mut stream, _) = listener.accept().expect("accept fake request");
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

    fn endpoint(&self) -> String {
        format!("http://{}/api/v1/chat/completions", self.addr)
    }

    fn finish(mut self) -> Vec<RecordedRequest> {
        if let Some(handle) = self.handle.take() {
            handle.join().expect("fake server thread panicked");
        }
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            drop(handle);
        }
    }
}

fn read_request(stream: &TcpStream) -> RecordedRequest {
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

fn write_json_response(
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

fn write_sse(stream: &mut TcpStream, chunks: &[Vec<u8>]) {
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

fn sse_body(values: &[Value]) -> Vec<u8> {
    let mut body = String::from(": OPENROUTER PROCESSING\r\n\r\n");
    for value in values {
        body.push_str(&format!("data: {value}\r\n\r\n"));
    }
    body.push_str("data: [DONE]\r\n\r\n");
    body.into_bytes()
}

fn split_bytes(bytes: &[u8], chunk_size: usize) -> Vec<Vec<u8>> {
    bytes
        .chunks(chunk_size)
        .map(|chunk| chunk.to_vec())
        .collect()
}

fn config_for(server: &FakeServer) -> Config {
    Config {
        endpoint: server.endpoint(),
        model: "test/model".to_owned(),
        connect_timeout: std::time::Duration::from_secs(2),
        request_timeout: std::time::Duration::from_secs(5),
        ..Config::default()
    }
}

fn outline_tool() -> ToolDefinition {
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

#[test]
fn two_round_tool_conversation() {
    let round_one = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"role": "assistant", "content": "Checking "}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "the outline."}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "get_outline", "arguments": "{\"sec"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "tion\":1}"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120, "cost": 0.0012}}),
    ]);
    let round_two = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "The doc has "}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "3 headings."}, "finish_reason": "stop"}]}),
        json!({"choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 150, "completion_tokens": 8, "total_tokens": 158, "cost": 0.002}}),
    ]);
    let server = FakeServer::start(2, move |index, _request, stream| {
        let body = if index == 0 { &round_one } else { &round_two };
        write_sse(stream, &split_bytes(body, 23));
    });

    let calls = Arc::new(Mutex::new(Vec::<ToolCall>::new()));
    let recorded_calls = Arc::clone(&calls);
    let mut executor = move |call: &ToolCall| -> Result<String, String> {
        recorded_calls.lock().unwrap().push(call.clone());
        Ok(json!({"blocks": ["Heading 1", "Heading 2", "Heading 3"]}).to_string())
    };

    let mut messages = vec![
        Message::system("You edit documents."),
        Message::user("What headings are there?"),
    ];
    let mut events = Vec::new();
    let mut on_event = |event: Event| events.push(event);
    let cancel = AtomicBool::new(false);
    let key = ApiKey::new("sk-or-test-key");

    let summary = run(
        &config_for(&server),
        &key,
        &mut messages,
        &[outline_tool()],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect("run succeeds");

    let requests = server.finish();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/v1/chat/completions");
        assert_eq!(
            request.headers.get("authorization").map(String::as_str),
            Some("Bearer sk-or-test-key")
        );
        assert_eq!(
            request.headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        let body = request.json();
        assert_eq!(body["model"], "test/model");
        assert_eq!(body["stream"], true);
        assert_eq!(
            body["provider"],
            json!({"require_parameters": true, "data_collection": "deny"})
        );
        let tools = body["tools"].as_array().expect("tools are always sent");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["type"], "function");
        assert_eq!(tools[0]["function"]["name"], "get_outline");
        assert_eq!(
            tools[0]["function"]["description"],
            "Get the document outline"
        );
        assert_eq!(
            tools[0]["function"]["parameters"]["required"],
            json!(["section"])
        );
    }

    let first = requests[0].json();
    assert_eq!(first["messages"].as_array().unwrap().len(), 2);

    let second = requests[1].json();
    let sent_messages = second["messages"].as_array().unwrap();
    assert_eq!(sent_messages.len(), 4);
    assert_eq!(sent_messages[2]["role"], "assistant");
    assert_eq!(sent_messages[2]["content"], "Checking the outline.");
    assert_eq!(sent_messages[2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(
        sent_messages[2]["tool_calls"][0]["function"]["name"],
        "get_outline"
    );
    assert_eq!(
        sent_messages[2]["tool_calls"][0]["function"]["arguments"],
        "{\"section\":1}"
    );
    assert_eq!(sent_messages[3]["role"], "tool");
    assert_eq!(sent_messages[3]["tool_call_id"], "call_1");
    assert_eq!(
        sent_messages[3]["content"],
        json!({"blocks": ["Heading 1", "Heading 2", "Heading 3"]}).to_string()
    );

    let recorded = calls.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].id, "call_1");
    assert_eq!(recorded[0].function.name, "get_outline");
    assert_eq!(recorded[0].function.arguments, "{\"section\":1}");
    drop(recorded);

    let texts: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            Event::Text(text) => Some(text.clone()),
            Event::Usage(_) => None,
        })
        .collect();
    assert_eq!(
        texts,
        vec!["Checking ", "the outline.", "The doc has ", "3 headings."]
    );
    let usage_events: Vec<Usage> = events
        .iter()
        .filter_map(|event| match event {
            Event::Usage(usage) => Some(*usage),
            Event::Text(_) => None,
        })
        .collect();
    assert_eq!(usage_events.len(), 2);
    assert_eq!(usage_events[0].prompt_tokens, 100);
    assert_eq!(usage_events[1].cost, 0.002);

    assert_eq!(summary.text, "The doc has 3 headings.");
    assert_eq!(summary.tool_rounds, 1);
    assert_eq!(summary.usage.prompt_tokens, 250);
    assert_eq!(summary.usage.completion_tokens, 28);
    assert_eq!(summary.usage.total_tokens, 278);
    assert!(
        (summary.usage.cost - 0.0032).abs() < 1e-9,
        "cost was {}",
        summary.usage.cost
    );

    assert_eq!(messages.len(), 5);
    assert_eq!(messages[2].role, ed_ai_client::Role::Assistant);
    assert_eq!(messages[2].tool_calls.len(), 1);
    assert_eq!(messages[3].role, ed_ai_client::Role::Tool);
    assert_eq!(messages[3].tool_call_id.as_deref(), Some("call_1"));
    assert_eq!(messages[4].role, ed_ai_client::Role::Assistant);
    assert_eq!(
        messages[4].content.as_deref(),
        Some("The doc has 3 headings.")
    );
    assert!(messages[4].tool_calls.is_empty());
}

#[test]
fn split_chunks_inside_utf8_with_comments() {
    let text = "नमस्ते दुनिया 🌍";
    let mid = text.find(' ').unwrap();
    let first = &text[..mid];
    let second = &text[mid..];
    let mut raw = String::from(": OPENROUTER PROCESSING\n\n");
    raw.push_str(&format!(
        "data: {}\n\n: OPENROUTER PROCESSING\n\n",
        json!({"choices": [{"index": 0, "delta": {"content": first}}]})
    ));
    raw.push_str(&format!(
        "data: {}\n\n",
        json!({"choices": [{"index": 0, "delta": {"content": second}}]})
    ));
    raw.push_str(&format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({
            "choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 3, "total_tokens": 8, "cost": 0.0001}
        })
    ));
    let raw = raw.into_bytes();
    let server = FakeServer::start(1, move |_index, _request, stream| {
        // One byte per HTTP chunk splits every UTF-8 character across chunks.
        write_sse(stream, &split_bytes(&raw, 1));
    });

    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Say hello")];
    let mut events = Vec::new();
    let mut on_event = |event: Event| events.push(event);
    let cancel = AtomicBool::new(false);

    let summary = run(
        &config_for(&server),
        &ApiKey::new("sk-test"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect("run succeeds");

    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "Say hello");

    let combined: String = events
        .iter()
        .filter_map(|event| match event {
            Event::Text(piece) => Some(piece.as_str()),
            Event::Usage(_) => None,
        })
        .collect();
    assert_eq!(combined, text);
    assert_eq!(summary.text, text);
    assert_eq!(summary.usage.total_tokens, 8);
    assert_eq!(summary.usage.cost, 0.0001);
}

#[test]
fn parallel_tool_calls_are_joined_by_index_and_run_in_order() {
    let round_one = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "call_a", "type": "function", "function": {"name": "get_outline", "arguments": "{\"a\":"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 1, "id": "call_b", "type": "function", "function": {"name": "read_range", "arguments": "{\"start\":"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "1}"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 1, "function": {"arguments": "5}"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
    ]);
    let round_two = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "Both done."}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12, "cost": 0.0005}}),
    ]);
    let server = FakeServer::start(2, move |index, _request, stream| {
        let body = if index == 0 { &round_one } else { &round_two };
        write_sse(stream, &split_bytes(body, 41));
    });

    let calls = Arc::new(Mutex::new(Vec::<ToolCall>::new()));
    let recorded_calls = Arc::clone(&calls);
    let mut executor = move |call: &ToolCall| -> Result<String, String> {
        recorded_calls.lock().unwrap().push(call.clone());
        Ok(format!("{{\"tool\":\"{}\"}}", call.function.name))
    };
    let mut messages = vec![Message::user("Do both")];
    let mut events = Vec::new();
    let mut on_event = |event: Event| events.push(event);
    let cancel = AtomicBool::new(false);

    let summary = run(
        &config_for(&server),
        &ApiKey::new("sk-test"),
        &mut messages,
        &[
            outline_tool(),
            ToolDefinition::function("read_range", "Read a range", json!({"type": "object"})),
        ],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect("run succeeds");

    let requests = server.finish();
    let second = requests[1].json();
    let sent = second["messages"].as_array().unwrap();
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[1]["tool_calls"].as_array().unwrap().len(), 2);
    assert_eq!(sent[1]["tool_calls"][0]["id"], "call_a");
    assert_eq!(
        sent[1]["tool_calls"][0]["function"]["arguments"],
        "{\"a\":1}"
    );
    assert_eq!(sent[1]["tool_calls"][1]["id"], "call_b");
    assert_eq!(
        sent[1]["tool_calls"][1]["function"]["arguments"],
        "{\"start\":5}"
    );
    assert_eq!(sent[2]["role"], "tool");
    assert_eq!(sent[2]["tool_call_id"], "call_a");
    assert_eq!(sent[3]["role"], "tool");
    assert_eq!(sent[3]["tool_call_id"], "call_b");

    let recorded = calls.lock().unwrap();
    let order: Vec<(&str, &str)> = recorded
        .iter()
        .map(|call| (call.id.as_str(), call.function.arguments.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![("call_a", "{\"a\":1}"), ("call_b", "{\"start\":5}")]
    );
    drop(recorded);

    assert_eq!(summary.text, "Both done.");
    assert_eq!(summary.tool_rounds, 1);
    assert_eq!(summary.usage.total_tokens, 12);
}

#[test]
fn invalid_tool_arguments_are_returned_to_the_model() {
    let round_one = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "call_bad", "type": "function", "function": {"name": "get_outline", "arguments": "{not json"}}]}}]}),
    ]);
    let round_two = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "Fixed it."}, "finish_reason": "stop"}]}),
    ]);
    let server = FakeServer::start(2, move |index, _request, stream| {
        let body = if index == 0 { &round_one } else { &round_two };
        write_sse(stream, &split_bytes(body, 17));
    });

    let executor_calls = Arc::new(Mutex::new(0usize));
    let counter = Arc::clone(&executor_calls);
    let mut executor = move |_call: &ToolCall| -> Result<String, String> {
        *counter.lock().unwrap() += 1;
        Ok("should not run".to_owned())
    };
    let mut messages = vec![Message::user("Get outline")];
    let mut on_event = |_event: Event| {};
    let cancel = AtomicBool::new(false);

    let summary = run(
        &config_for(&server),
        &ApiKey::new("sk-test"),
        &mut messages,
        &[outline_tool()],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect("invalid arguments are not fatal");

    let requests = server.finish();
    assert_eq!(*executor_calls.lock().unwrap(), 0);
    let second = requests[1].json();
    let sent = second["messages"].as_array().unwrap();
    let tool_message = sent.last().unwrap();
    assert_eq!(tool_message["role"], "tool");
    assert_eq!(tool_message["tool_call_id"], "call_bad");
    let content: Value = serde_json::from_str(tool_message["content"].as_str().unwrap())
        .expect("tool error is JSON");
    let error_text = content["error"].as_str().expect("error field");
    assert!(error_text.contains("JSON"), "error was {error_text}");
    assert_eq!(summary.text, "Fixed it.");
}

#[test]
fn error_statuses_map_to_actionable_errors() {
    type StatusCase<'a> = (u16, &'a [(&'a str, &'a str)], Error, &'a str);

    let cases: Vec<StatusCase<'_>> = vec![
        (401, &[], Error::BadKey, "API key was rejected (401)"),
        (402, &[], Error::OutOfCredit, "out of credit (402)"),
        (
            429,
            &[("Retry-After", "17")],
            Error::RateLimited {
                retry_after: Some(17),
            },
            "Try again in 17 seconds",
        ),
        (
            429,
            &[],
            Error::RateLimited { retry_after: None },
            "Wait a moment",
        ),
        (
            502,
            &[],
            Error::ModelUnavailable { status: 502 },
            "unavailable right now (502)",
        ),
        (
            503,
            &[],
            Error::ModelUnavailable { status: 503 },
            "unavailable right now (503)",
        ),
    ];

    for (status, headers, expected, expected_text) in cases {
        let body = json!({"error": {"code": status, "message": "server said no"}}).to_string();
        let headers_owned: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let server = FakeServer::start(1, move |_index, _request, stream| {
            let header_refs: Vec<(&str, &str)> = headers_owned
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            write_json_response(stream, status, &header_refs, &body);
        });

        let mut executor = |_call: &ToolCall| Ok(String::new());
        let mut messages = vec![Message::user("Hi")];
        let mut on_event = |_event: Event| {};
        let cancel = AtomicBool::new(false);
        let error = run(
            &config_for(&server),
            &ApiKey::new("sk-or-test-key"),
            &mut messages,
            &[],
            &mut executor,
            &mut on_event,
            &cancel,
        )
        .expect_err("status is an error");
        let requests = server.finish();
        assert_eq!(requests.len(), 1);
        assert_eq!(error, expected, "status {status} mapped to {error:?}");
        let text = error.to_string();
        assert!(text.contains(expected_text), "status {status}: {text}");
    }
}

#[test]
fn mid_stream_error_is_reported() {
    let round = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "Partial "}}]}),
        json!({
            "id": "gen-1",
            "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "error"}],
            "error": {"code": 502, "message": "Provider disconnected unexpectedly"}
        }),
    ]);
    let server = FakeServer::start(1, move |_index, _request, stream| {
        write_sse(stream, &split_bytes(&round, 31));
    });

    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Write a story")];
    let mut texts = Vec::new();
    let mut on_event = |event: Event| {
        if let Event::Text(text) = event {
            texts.push(text);
        }
    };
    let cancel = AtomicBool::new(false);
    let error = run(
        &config_for(&server),
        &ApiKey::new("sk-or-test-key"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("mid-stream error is returned");
    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(error, Error::ModelUnavailable { status: 502 });
    assert!(error.to_string().contains("unavailable"));
    assert_eq!(texts, vec!["Partial ".to_owned()]);
}

#[test]
fn mid_stream_error_as_first_chunk_is_not_success() {
    let round = sse_body(&[json!({"error": {"code": 429, "message": "Rate limit exceeded"}})]);
    let server = FakeServer::start(1, move |_index, _request, stream| {
        write_sse(stream, std::slice::from_ref(&round));
    });

    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Hi")];
    let mut on_event = |_event: Event| {};
    let cancel = AtomicBool::new(false);
    let error = run(
        &config_for(&server),
        &ApiKey::new("sk-or-test-key"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("error chunk is an error");
    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(error, Error::RateLimited { retry_after: None });
}

#[test]
fn cancel_stops_the_stream_and_prevents_start() {
    let round = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "one"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "two"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "three"}}]}),
    ]);
    let server = FakeServer::start(1, move |_index, _request, stream| {
        write_sse(stream, &split_bytes(&round, 13));
    });

    let cancel = AtomicBool::new(false);
    let mut texts = Vec::new();
    let mut on_event = |event: Event| {
        if let Event::Text(text) = event {
            texts.push(text);
            cancel.store(true, Ordering::SeqCst);
        }
    };
    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Count")];
    let error = run(
        &config_for(&server),
        &ApiKey::new("sk-or-test-key"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("cancelled");
    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(error, Error::Cancelled);
    assert_eq!(texts, vec!["one".to_owned()]);

    let cancel = AtomicBool::new(true);
    let mut on_event = |_event: Event| {};
    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Never sent")];
    let error = run(
        &Config::new("test/model"),
        &ApiKey::new("sk-or-test-key"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("already cancelled");
    assert_eq!(error, Error::Cancelled);
}

#[test]
fn round_limit_stops_the_loop() {
    let server = FakeServer::start(3, move |index, _request, stream| {
        let body = sse_body(&[json!({
            "choices": [{"index": 0, "delta": {"tool_calls": [{
                "index": 0,
                "id": format!("call_{index}"),
                "type": "function",
                "function": {"name": "get_outline", "arguments": "{}"}
            }]}}]
        })]);
        write_sse(stream, &split_bytes(&body, 29));
    });

    let count = Arc::new(Mutex::new(0usize));
    let counter = Arc::clone(&count);
    let mut executor = move |_call: &ToolCall| -> Result<String, String> {
        *counter.lock().unwrap() += 1;
        Ok("{}".to_owned())
    };
    let mut config = config_for(&server);
    config.max_tool_rounds = 2;
    let mut messages = vec![Message::user("Loop forever")];
    let mut on_event = |_event: Event| {};
    let cancel = AtomicBool::new(false);

    let error = run(
        &config,
        &ApiKey::new("sk-test"),
        &mut messages,
        &[outline_tool()],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("round limit is reached");
    let requests = server.finish();
    assert_eq!(requests.len(), 3);
    assert_eq!(*count.lock().unwrap(), 2);
    assert_eq!(error, Error::TooManyRounds { limit: 2 });
    let text = error.to_string();
    assert!(text.contains("2"), "{text}");
    assert!(text.contains("tool"), "{text}");
}

#[test]
fn key_never_appears_in_debug_or_errors() {
    let secret = "sk-or-v1-super-secret-key";
    let key = ApiKey::new(secret);
    let debug = format!("{key:?}");
    assert!(!debug.contains(secret), "{debug}");
    assert!(debug.contains("redacted"), "{debug}");
    assert_eq!(key.expose_secret(), secret);

    let echo = format!("request failed for key {secret}");
    let body = json!({"error": {"code": 400, "message": echo}}).to_string();
    let server = FakeServer::start(1, move |_index, _request, stream| {
        write_json_response(stream, 400, &[], &body);
    });
    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Hi")];
    let mut on_event = |_event: Event| {};
    let cancel = AtomicBool::new(false);
    let error = run(
        &config_for(&server),
        &key,
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("400 is an error");
    let requests = server.finish();
    assert_eq!(
        requests[0].headers.get("authorization").map(String::as_str),
        Some(format!("Bearer {secret}").as_str())
    );
    let display = error.to_string();
    let debug = format!("{error:?}");
    assert!(!display.contains(secret), "{display}");
    assert!(!debug.contains(secret), "{debug}");
    assert!(display.contains("[redacted]"), "{display}");
    assert!(matches!(error, Error::BadRequest { .. }));
}

#[test]
fn no_connection_is_reported() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let addr = listener.local_addr().unwrap();
    drop(listener);

    let config = Config {
        endpoint: format!("http://{addr}/api/v1/chat/completions"),
        model: "test/model".to_owned(),
        connect_timeout: std::time::Duration::from_secs(1),
        request_timeout: std::time::Duration::from_secs(2),
        ..Config::default()
    };
    let mut executor = |_call: &ToolCall| Ok(String::new());
    let mut messages = vec![Message::user("Hi")];
    let mut on_event = |_event: Event| {};
    let cancel = AtomicBool::new(false);
    let error = run(
        &config,
        &ApiKey::new("sk-test"),
        &mut messages,
        &[],
        &mut executor,
        &mut on_event,
        &cancel,
    )
    .expect_err("closed port is unreachable");
    assert_eq!(error, Error::NoConnection);
    assert!(error.to_string().contains("internet connection"));
}

#[test]
fn list_models_returns_only_tool_capable_models() {
    let body = json!({
        "data": [
            {
                "id": "openai/gpt-4o",
                "name": "OpenAI: GPT-4o",
                "context_length": 128000,
                "supported_parameters": ["temperature", "tools"]
            },
            {
                "id": "other/no-tools",
                "name": "Other: No Tools",
                "supported_parameters": ["temperature"]
            },
            {
                "id": "bare/model"
            }
        ]
    })
    .to_string();
    let server = FakeServer::start(1, move |_index, _request, stream| {
        write_json_response(stream, 200, &[], &body);
    });
    let config = Config {
        endpoint: server.endpoint(),
        model: String::new(),
        ..Config::default()
    };
    let models = list_models(&config).expect("models list");
    let requests = server.finish();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].path,
        "/api/v1/models?supported_parameters=tools"
    );
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "openai/gpt-4o");
    assert_eq!(models[0].name, "OpenAI: GPT-4o");
    assert_eq!(models[0].context_length, Some(128000));
    assert_eq!(models[1].id, "bare/model");
    assert_eq!(models[1].name, "bare/model");
    assert_eq!(models[1].context_length, None);
}
