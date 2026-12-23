//! Each service's request fields, the Anthropic format, model lists and
//! where keys go, against fake local servers.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};

use common::*;
use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, Provider, ToolCall, Usage, list_models, run,
};
use serde_json::{Value, json};

/// The preset `id`, with its address moved to the fake server.
fn preset_at(id: &str, server: &FakeServer) -> Config {
    Config {
        connect_timeout: std::time::Duration::from_secs(2),
        idle_timeout: std::time::Duration::from_secs(5),
        retries: 0,
        ..Config::for_provider(
            Provider {
                base_url: server.base(),
                ..Provider::by_id(id).unwrap()
            },
            "test/model",
        )
    }
}

fn text_round(text: &str) -> Vec<u8> {
    sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": text}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 7, "completion_tokens": 3, "total_tokens": 10}}),
    ])
}

fn ask(
    config: &Config,
    key: &ApiKey,
    tools: bool,
) -> (Result<ed_ai_client::RunSummary, Error>, Vec<Message>) {
    let mut messages = vec![Message::system("Be brief."), Message::user("Hi")];
    let mut executor = |_call: &ToolCall| Ok("{}".to_owned());
    let definitions = if tools {
        vec![outline_tool()]
    } else {
        Vec::new()
    };
    let result = run(
        config,
        key,
        &mut messages,
        &definitions,
        &mut executor,
        &mut |_event: Event| {},
        &AtomicBool::new(false),
    );
    (result, messages)
}

#[test]
fn each_service_gets_only_the_fields_it_documents() {
    // (preset, routing object, stream_options)
    let cases = [
        ("openrouter", true, false),
        ("openai", false, true),
        ("gemini", false, true),
        ("deepseek", false, true),
        ("mistral", false, false),
        ("groq", false, false),
        ("ollama", false, true),
        ("lmstudio", false, false),
    ];
    for (id, routing, stream_options) in cases {
        let body = text_round("ok");
        let server = FakeServer::start(1, move |_, _, stream| {
            write_sse(stream, std::slice::from_ref(&body))
        });
        let (result, _) = ask(&preset_at(id, &server), &ApiKey::new("sk-test"), true);
        assert_eq!(result.unwrap().text, "ok", "{id}");
        let request = &server.finish()[0];
        assert_eq!(request.path, "/api/v1/chat/completions", "{id}");
        let body = request.json();
        assert_eq!(body.get("provider").is_some(), routing, "{id}");
        assert_eq!(body.get("stream_options").is_some(), stream_options, "{id}");
        // Every answer has a limit, under one name.
        let (name, other) = match id {
            "openai" => ("max_completion_tokens", "max_tokens"),
            _ => ("max_tokens", "max_completion_tokens"),
        };
        assert_eq!(body[name], 16_000, "{id}");
        for field in [other, "usage"] {
            assert!(body.get(field).is_none(), "{id} sent {field}");
        }
        let auth = request.headers.get("authorization").map(String::as_str);
        if id == "ollama" {
            assert_eq!(auth, None, "Ollama takes no key");
        } else {
            assert_eq!(auth, Some("Bearer sk-test"), "{id}");
        }
    }
}

#[test]
fn usage_without_a_cost_is_not_a_cost_of_zero() {
    let body = text_round("ok");
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let (result, _) = ask(&preset_at("openai", &server), &ApiKey::new("k"), false);
    server.finish();
    let usage = result.unwrap().usage;
    assert_eq!(usage.total_tokens, 10);
    assert!(!usage.cost_reported);

    let body = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "ok"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 1, "completion_tokens": 1, "cost": 0.0}}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let (result, _) = ask(&preset_at("openrouter", &server), &ApiKey::new("k"), false);
    server.finish();
    let usage = result.unwrap().usage;
    assert!(usage.cost_reported, "OpenRouter reported a cost of $0");
    assert_eq!(usage.cost, 0.0);
}

#[test]
fn groq_usage_is_read_where_groq_puts_it() {
    let body = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "ok"}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "x_groq": {"usage": {"prompt_tokens": 12, "completion_tokens": 4, "total_tokens": 16}}}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let (result, _) = ask(&preset_at("groq", &server), &ApiKey::new("k"), false);
    server.finish();
    assert_eq!(result.unwrap().usage.total_tokens, 16);
}

#[test]
fn a_key_saved_for_one_host_is_never_sent_to_another() {
    let server = FakeServer::start(0, |_, _, _| {});
    let config = Config {
        provider: local(&server.base()),
        ..Config::new("test/model")
    };
    let key = ApiKey::for_host("sk-for-example", "api.example.com");
    let (result, messages) = ask(&config, &key, false);
    let error = result.unwrap_err();
    assert!(matches!(error, Error::KeyForOtherHost { .. }), "{error:?}");
    assert!(!error.to_string().contains("sk-for-example"));
    assert_eq!(messages.len(), 2, "nothing was added");
    assert!(matches!(
        list_models(&config, &key),
        Err(Error::KeyForOtherHost { .. })
    ));
    assert!(server.finish().is_empty(), "no request reached the server");

    // The same key bound to the server's own host is sent.
    let body = text_round("ok");
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let config = Config {
        provider: local(&server.base()),
        ..Config::new("test/model")
    };
    let (result, _) = ask(&config, &ApiKey::for_host("sk-here", "127.0.0.1"), false);
    assert!(result.is_ok());
    assert_eq!(
        server.finish()[0]
            .headers
            .get("authorization")
            .map(String::as_str),
        Some("Bearer sk-here")
    );
}

#[test]
fn a_required_key_that_is_missing_sends_nothing() {
    let server = FakeServer::start(0, |_, _, _| {});
    let (result, _) = ask(&preset_at("openai", &server), &ApiKey::new(""), false);
    assert_eq!(result.unwrap_err(), Error::MissingKey);
    assert!(server.finish().is_empty());
}

#[test]
fn a_refused_tool_request_says_the_model_cannot_edit() {
    let body =
        json!({"error": {"code": 404, "message": "No endpoints found that support tool use."}})
            .to_string();
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 404, &[], &body)
    });
    let (result, _) = ask(&preset_at("openrouter", &server), &ApiKey::new("k"), true);
    server.finish();
    let error = result.unwrap_err();
    assert!(matches!(error, Error::ToolsRefused { .. }), "{error:?}");
    assert!(error.to_string().contains("cannot edit files"));
}

#[test]
fn model_lists_with_missing_fields() {
    let body = json!({"object": "list", "data": [
        {"id": "mistral-large", "name": "Mistral Large", "max_context_length": 131072,
         "capabilities": {"completion_chat": true, "function_calling": true}},
        {"id": "mistral-embed", "capabilities": {"completion_chat": false, "function_calling": false}},
        {"id": "ministral-old", "capabilities": {"completion_chat": true, "function_calling": false}},
        {"id": "deepseek-flash", "name": "DeepSeek-V4.1-Flash", "context_window": 1048576},
        {"id": "llama3.2", "object": "model", "owned_by": "library"},
        {"id": ""},
        {"name": "no id"},
        {"id": 42},
        "not an object",
    ]})
    .to_string();
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 200, &[], &body)
    });
    let models = list_models(&preset_at("mistral", &server), &ApiKey::new("sk-m")).unwrap();
    let request = &server.finish()[0];
    assert_eq!(request.path, "/api/v1/models");
    assert_eq!(
        request.headers.get("authorization").map(String::as_str),
        Some("Bearer sk-m")
    );
    let summary: Vec<(&str, &str, Option<u64>, Option<bool>)> = models
        .iter()
        .map(|m| (m.id.as_str(), m.name.as_str(), m.context_length, m.tools))
        .collect();
    assert_eq!(
        summary,
        [
            ("mistral-large", "Mistral Large", Some(131072), Some(true)),
            ("ministral-old", "ministral-old", None, Some(false)),
            ("deepseek-flash", "DeepSeek-V4.1-Flash", Some(1048576), None),
            ("llama3.2", "llama3.2", None, None),
        ]
    );
    assert!(
        models
            .iter()
            .all(|m| m.prompt_price.is_none() && !m.is_free())
    );

    for broken in ["{}", "7", "not json", r#"{"data": "x"}"#] {
        let server = FakeServer::start(1, move |_, _, stream| {
            write_json_response(stream, 200, &[], broken)
        });
        let error = list_models(&preset_at("openai", &server), &ApiKey::new("k")).unwrap_err();
        server.finish();
        assert!(
            matches!(error, Error::InvalidResponse { .. }),
            "{broken}: {error:?}"
        );
    }
}

#[test]
fn local_service_not_running_is_no_connection() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let config = Config {
        connect_timeout: std::time::Duration::from_secs(1),
        ..Config::for_provider(
            Provider {
                base_url: format!("http://{addr}/v1"),
                ..Provider::by_id("ollama").unwrap()
            },
            "",
        )
    };
    assert_eq!(
        list_models(&config, &ApiKey::new("")).unwrap_err(),
        Error::NoConnection
    );
}

// ---------------------------------------------------------------------------
// Anthropic

fn anthropic_events(events: &[Value]) -> Vec<u8> {
    let mut body = String::new();
    for event in events {
        let kind = event["type"].as_str().unwrap();
        body.push_str(&format!("event: {kind}\ndata: {event}\n\n"));
    }
    body.into_bytes()
}

fn anthropic_text(text: &str) -> Vec<u8> {
    anthropic_events(&[
        json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "content": [], "usage": {"input_tokens": 20, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "ping"}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 6}}),
        json!({"type": "message_stop"}),
    ])
}

#[test]
fn anthropic_tool_conversation() {
    let first = anthropic_events(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 100, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Looking."}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "toolu_01", "name": "get_outline", "input": {}}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"sect"}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "ion\": 1}"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 30}}),
        json!({"type": "message_stop"}),
    ]);
    let second = anthropic_text("तीन शीर्षक हैं।");
    let server = FakeServer::start(2, move |index, _, stream| {
        let body = if index == 0 { &first } else { &second };
        write_sse(stream, &split_bytes(body, 17));
    });
    let mut messages = vec![
        Message::system("You edit documents."),
        Message::user("Headings?"),
    ];
    let mut calls = Vec::new();
    let mut executor = |call: &ToolCall| {
        calls.push(call.clone());
        Ok(r#"{"blocks":3}"#.to_owned())
    };
    let mut texts = Vec::new();
    let summary = run(
        &preset_at("anthropic", &server),
        &ApiKey::new("sk-ant-test"),
        &mut messages,
        &[outline_tool()],
        &mut executor,
        &mut |event| {
            if let Event::Text(t) = event {
                texts.push(t)
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = server.finish();
    assert_eq!(summary.text, "तीन शीर्षक हैं।");
    assert_eq!(summary.tool_rounds, 1);
    assert_eq!(
        summary.usage,
        Usage {
            prompt_tokens: 120,
            completion_tokens: 36,
            total_tokens: 156,
            cost: 0.0,
            cost_reported: false,
        }
    );
    assert_eq!(texts, ["Looking.", "तीन शीर्षक हैं।"]);
    assert_eq!(
        calls,
        [ToolCall::function(
            "toolu_01",
            "get_outline",
            "{\"section\": 1}"
        )]
    );

    for request in &requests {
        assert_eq!(request.path, "/api/v1/messages");
        assert_eq!(
            request.headers.get("x-api-key").map(String::as_str),
            Some("sk-ant-test")
        );
        assert_eq!(
            request.headers.get("anthropic-version").map(String::as_str),
            Some("2026-10-21")
        );
        assert!(!request.headers.contains_key("authorization"));
        let body = request.json();
        assert_eq!(body["system"], "You edit documents.");
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["tools"][0]["name"], "get_outline");
        assert_eq!(
            body["tools"][0]["input_schema"]["required"],
            json!(["section"])
        );
        for field in [
            "temperature",
            "top_p",
            "top_k",
            "provider",
            "stream_options",
        ] {
            assert!(body.get(field).is_none(), "sent {field}");
        }
    }
    let second_body = requests[1].json();
    assert_eq!(
        second_body["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "Headings?"}]},
            {"role": "assistant", "content": [
                {"type": "text", "text": "Looking."},
                {"type": "tool_use", "id": "toolu_01", "name": "get_outline", "input": {"section": 1}},
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "toolu_01", "content": "{\"blocks\":3}"},
            ]},
        ])
    );
}

#[test]
fn anthropic_errors() {
    let body = json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}, "request_id": "req_1"}).to_string();
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 529, &[], &body)
    });
    let (result, _) = ask(&preset_at("anthropic", &server), &ApiKey::new("k"), false);
    server.finish();
    assert_eq!(result.unwrap_err(), Error::ModelUnavailable { status: 529 });

    let body = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}).to_string();
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 401, &[], &body)
    });
    let (result, _) = ask(&preset_at("anthropic", &server), &ApiKey::new("k"), false);
    server.finish();
    assert_eq!(result.unwrap_err(), Error::BadKey);

    // An error after the answer began, with status 200.
    let stream_body = anthropic_events(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Part"}}),
        json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&stream_body))
    });
    let (result, messages) = ask(&preset_at("anthropic", &server), &ApiKey::new("k"), false);
    server.finish();
    assert_eq!(result.unwrap_err(), Error::ModelUnavailable { status: 529 });
    assert_eq!(messages.len(), 2);

    // The connection closes before message_stop.
    let cut = anthropic_events(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Part"}}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&cut))
    });
    let (result, _) = ask(&preset_at("anthropic", &server), &ApiKey::new("k"), false);
    server.finish();
    assert_eq!(result.unwrap_err(), Error::ConnectionLost);
}

#[test]
fn anthropic_cancel_stops_the_stream() {
    let body = anthropic_events(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "one"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "two"}}),
        json!({"type": "message_stop"}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, &split_bytes(&body, 11))
    });
    let cancel = AtomicBool::new(false);
    let mut texts = Vec::new();
    let mut messages = vec![Message::user("Count")];
    let error = run(
        &preset_at("anthropic", &server),
        &ApiKey::new("k"),
        &mut messages,
        &[],
        &mut |_: &ToolCall| Ok(String::new()),
        &mut |event| {
            if let Event::Text(t) = event {
                texts.push(t);
                cancel.store(true, Ordering::SeqCst);
            }
        },
        &cancel,
    )
    .unwrap_err();
    server.finish();
    assert_eq!(error, Error::Cancelled);
    assert_eq!(texts, ["one"]);
    assert_eq!(messages.len(), 1);
}

#[test]
fn anthropic_model_list_is_read_page_by_page() {
    let server = FakeServer::start(2, |index, _, stream| {
        let body = if index == 0 {
            json!({"data": [{"type": "model", "id": "claude-b", "display_name": "Claude B", "max_tokens": 64000}], "has_more": true, "first_id": "claude-b", "last_id": "claude-b"})
        } else {
            json!({"data": [{"type": "model", "id": "claude-a"}], "has_more": false, "last_id": "claude-a"})
        };
        write_json_response(stream, 200, &[], &body.to_string());
    });
    let models = list_models(&preset_at("anthropic", &server), &ApiKey::new("sk-ant")).unwrap();
    let requests = server.finish();
    assert_eq!(requests[0].path, "/api/v1/models?limit=1000");
    assert_eq!(
        requests[1].path,
        "/api/v1/models?limit=1000&after_id=claude-b"
    );
    for request in &requests {
        assert_eq!(
            request.headers.get("x-api-key").map(String::as_str),
            Some("sk-ant")
        );
        assert!(request.headers.contains_key("anthropic-version"));
    }
    let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Claude B", "claude-a"]);
    assert_eq!(models[0].max_output, Some(64000));
    assert!(models.iter().all(|m| m.tools.is_none()));
}
