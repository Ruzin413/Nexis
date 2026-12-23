//! Limits, thinking and answers cut short, with answers OpenRouter gave on
//! 2026-12-22.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, Provider, Retrying, RunSummary, ToolCall,
    ToolDefinition, run,
};
use serde_json::{Value, json};

/// Today's free requests are used up. It came without Retry-After.
const DAILY: &str = r#"{"error":{"message":"Rate limit exceeded: free-models-per-day. Add 5 credits to unlock 1000 free model requests per day: https://openrouter.ai/settings/credits?...","code":429,"metadata":{"headers":{"X-RateLimit-Limit":"50","X-RateLimit-Remaining":"0","X-RateLimit-Reset":"1797984000000"},"limit_source":"openrouter_free_tier_daily","remedy_hint":"..."}}}"#;
const AFFORD: &str = r#"{"error":{"message":"This request requires more credits, or fewer max_tokens. You requested up to 65536 tokens, but can only afford 11385. To increase, visit https://... and adjust the key's total limit","code":402,"metadata":{"limit_source":"openrouter_key_limit","scope":"key_limit","remedy_hint":"..."}}}"#;
const POLICY: &str = r#"{"error":{"message":"No endpoints found matching your data policy (Free model training). Configure: https://openrouter.ai/settings/privacy","code":404}}"#;
const BUSY: &str = r#"{"error":{"message":"Provider returned error","code":429}}"#;

/// An answer of the fake server: a status with headers and a body, or a
/// stream of events.
#[derive(Clone)]
enum Say {
    Status(u16, &'static [(&'static str, &'static str)], String),
    Stream(Vec<Value>),
}

fn words(text: &str) -> Say {
    Say::Stream(vec![
        json!({"choices": [{"delta": {"content": text}, "finish_reason": "stop"}],
               "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7, "cost": 0.001}}),
    ])
}

struct Outcome {
    result: Result<RunSummary, Error>,
    events: Vec<Event>,
    messages: Vec<Message>,
    /// The request bodies.
    sent: Vec<Value>,
    took: Duration,
}

impl Outcome {
    fn retries(&self) -> Vec<Retrying> {
        let retry = |e: &Event| match e {
            Event::Retrying(r) => Some(*r),
            _ => None,
        };
        self.events.iter().filter_map(retry).collect()
    }
}

/// Runs one request with a tool against a server that gives these answers
/// in turn. It must be asked exactly that often.
fn against(answers: Vec<Say>, change: impl FnOnce(&mut Config)) -> Outcome {
    let server = FakeServer::start(answers.len(), move |index, _, stream| {
        match &answers[index] {
            Say::Status(status, headers, body) => {
                write_json_response(stream, *status, headers, body);
            }
            Say::Stream(events) => write_sse(stream, &split_bytes(&sse_body(events), 19)),
        }
    });
    let mut config = Config {
        retries: 3,
        retry_pause: Duration::from_millis(20),
        ..config_for(&server)
    };
    config.provider = Provider {
        base_url: server.base(),
        ..Provider::openrouter()
    };
    change(&mut config);
    let mut events = Vec::new();
    let mut messages = vec![Message::user("नमस्ते")];
    let began = Instant::now();
    let result = run(
        &config,
        &ApiKey::new("sk-or-test-key"),
        &mut messages,
        &[outline_tool()],
        &mut |_: &ToolCall| Ok("{}".to_owned()),
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    );
    Outcome {
        result,
        events,
        messages,
        took: began.elapsed(),
        sent: server.finish().iter().map(|r| r.json()).collect(),
    }
}

fn status(code: u16, body: &str) -> Say {
    Say::Status(code, &[], body.to_owned())
}

#[test]
fn a_used_up_day_is_told_and_not_waited_for() {
    let limit = Error::DailyLimit {
        free: true,
        resets_at: Some(1_797_984_000_000),
        unlock: Some((5, 1000)),
    };
    let got = against(vec![status(429, DAILY)], |_| {});
    assert_eq!(got.result, Err(limit.clone()));
    assert_eq!(got.retries(), []);

    // The same limit, with the time only in the header.
    let bare = r#"{"error":{"message":"Rate limit exceeded: free-models-per-day. ","code":429}}"#;
    let header: &[_] = &[("X-RateLimit-Reset", "1797984000000")];
    let got = against(vec![Say::Status(429, header, bare.into())], |_| {});
    assert_eq!(
        got.result,
        Err(Error::DailyLimit {
            free: true,
            resets_at: Some(1_797_984_000_000),
            unlock: None
        })
    );
}

#[test]
fn a_short_limit_is_waited_for_at_most_three_times() {
    let busy = status(429, BUSY);
    let got = against(vec![busy.clone(), busy.clone(), words("Done.")], |_| {});
    assert_eq!(got.result.as_ref().unwrap().text, "Done.");
    let waits: Vec<_> = got
        .retries()
        .iter()
        .map(|r| (r.attempt, r.of, r.wait))
        .collect();
    let ms = Duration::from_millis;
    assert_eq!(waits, [(1, 3, ms(20)), (2, 3, ms(40))]);
    assert_eq!(got.sent[0], got.sent[2]);
    assert_eq!(got.messages.len(), 2);

    let got = against(vec![busy; 4], |_| {});
    assert_eq!(got.result, Err(Error::RateLimited { retry_after: None }));
    assert_eq!(got.retries().len(), 3);
}

#[test]
fn the_services_own_waiting_time_counts_up_to_a_minute() {
    let one: &[_] = &[("Retry-After", "1")];
    let got = against(
        vec![Say::Status(429, one, BUSY.into()), words("Done.")],
        |_| {},
    );
    assert!(got.result.is_ok());
    assert!(got.took >= Duration::from_secs(1), "{:?}", got.took);
    assert_eq!(got.retries()[0].wait, Duration::from_secs(1));

    let long: &[_] = &[("Retry-After", "61")];
    let got = against(vec![Say::Status(429, long, BUSY.into())], |_| {});
    let limited = Error::RateLimited {
        retry_after: Some(61),
    };
    assert_eq!(got.result, Err(limited));
}

#[test]
fn an_unavailable_model_is_tried_again_before_words_only() {
    let down = r#"{"error":{"message":"No instances available","code":503}}"#;
    let in_stream = json!({"error": {"code": 502, "message": "Provider disconnected"},
                           "choices": [{"delta": {"content": ""}, "finish_reason": "error"}]});
    let thought = json!({"choices": [{"delta": {"reasoning": "Let me see"}}]});
    let got = against(
        vec![
            status(503, down),
            status(502, down),
            Say::Stream(vec![thought, in_stream.clone()]),
            words("Done."),
        ],
        |_| {},
    );
    assert_eq!(got.result.as_ref().unwrap().text, "Done.");
    let codes: Vec<_> = got.retries().iter().map(|r| r.status).collect();
    assert_eq!(codes, [503, 502, 502]);

    let begun = json!({"choices": [{"delta": {"content": "The first"}}]});
    let got = against(vec![Say::Stream(vec![begun, in_stream])], |_| {});
    assert_eq!(got.result, Err(Error::ModelUnavailable { status: 502 }));
}

#[test]
fn stop_works_during_the_wait() {
    let long: &[_] = &[("Retry-After", "50")];
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 429, long, BUSY);
    });
    let cancel = AtomicBool::new(false);
    let began = Instant::now();
    let config = Config {
        retries: 3,
        ..config_for(&server)
    };
    let result = run(
        &config,
        &ApiKey::new("sk"),
        &mut vec![Message::user("Hi")],
        &[],
        &mut |_: &ToolCall| Ok(String::new()),
        &mut |event| {
            if let Event::Retrying(r) = event {
                assert_eq!(r.wait, Duration::from_secs(50));
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn with_little_credit_a_shorter_answer_is_asked_for_once() {
    let got = against(vec![status(402, AFFORD), words("Short.")], |_| {});
    assert_eq!(got.result.as_ref().unwrap().text, "Short.");
    assert!(got.sent[0].get("max_tokens").is_none());
    let limit = got.sent[1]["max_tokens"].as_u64().unwrap();
    assert!((10_000..11_385).contains(&limit), "{limit}");
    let told = Event::LowCredit {
        max_tokens: limit as u32,
    };
    assert_eq!(got.events.iter().filter(|e| **e == told).count(), 1);

    let got = against(vec![status(402, AFFORD); 2], |_| {});
    let error = Error::LowCredit {
        affordable: 11385,
        key_limit: true,
    };
    assert_eq!(got.result, Err(error));

    // Enough for a few words only, or for nothing.
    let few = AFFORD.replace("11385", "999");
    let got = against(vec![status(402, &few)], |_| {});
    assert!(matches!(
        got.result,
        Err(Error::LowCredit {
            affordable: 999,
            ..
        })
    ));
    let none = r#"{"error":{"message":"Key limit exceeded","code":402,"metadata":{"limit_source":"openrouter_key_limit"}}}"#;
    assert_eq!(
        against(vec![status(402, none)], |_| {}).result,
        Err(Error::KeyLimit)
    );
    // A real answer of 2026-12-23, without the address of the key.
    let real = r#"{"error":{"message":"Key limit exceeded (total limit). Manage it using https://openrouter.ai/workspaces/default/keys/... $0.13 of $0.12 used; does not reset. Limit: Per-API key limit.","code":403}}"#;
    assert_eq!(
        against(vec![status(403, real)], |_| {}).result,
        Err(Error::KeyLimit)
    );
    let account = r#"{"error":{"message":"Insufficient credits","code":402}}"#;
    assert_eq!(
        against(vec![status(402, account)], |_| {}).result,
        Err(Error::OutOfCredit)
    );
}

#[test]
fn a_model_that_needs_shared_data_is_named_as_such() {
    let got = against(vec![status(404, POLICY)], |_| {});
    assert_eq!(got.result, Err(Error::DataPolicy));
    assert_eq!(got.sent[0]["provider"]["data_collection"], "deny");
    let got = against(vec![words("Hello")], |c| c.deny_data_collection = false);
    assert_eq!(got.sent[0]["provider"]["data_collection"], "allow");
}

fn tool_call(delta: Value) -> Value {
    let mut delta = delta;
    delta["tool_calls"] = json!([{"index": 0, "id": "c1", "type": "function",
        "function": {"name": "get_outline", "arguments": "{\"section\":1}"}}]);
    json!({"choices": [{"delta": delta, "finish_reason": "tool_calls"}]})
}

fn thoughts(events: &[Event]) -> String {
    let text = |e: &Event| match e {
        Event::Thinking(t) => Some(t.clone()),
        _ => None,
    };
    events.iter().filter_map(text).collect()
}

#[test]
fn thinking_is_shown_and_goes_back_unchanged_in_the_tool_loop() {
    let piece = |text: &str| {
        json!({"choices": [{"delta": {"content": "", "reasoning": text, "reasoning_details": [
            {"type": "reasoning.text", "text": text, "format": "unknown", "index": 0}]}}]})
    };
    let signed = json!({"choices": [{"delta": {"reasoning_details": [
        {"type": "reasoning.text", "signature": "c2ln", "format": "unknown", "index": 0},
        {"type": "reasoning.encrypted", "data": "QUJD", "id": "rs_1", "index": 1}]}}]});
    let got = against(
        vec![
            Say::Stream(vec![
                piece("The user "),
                piece("greets.\n"),
                signed,
                tool_call(json!({})),
            ]),
            words("Hello"),
        ],
        |_| {},
    );
    assert_eq!(thoughts(&got.events), "The user greets.\n");
    let back = &got.sent[1]["messages"][1];
    assert_eq!(back["role"], "assistant");
    assert_eq!(
        back["reasoning_details"],
        json!([
            {"type": "reasoning.text", "text": "The user greets.\n", "signature": "c2ln", "format": "unknown", "index": 0},
            {"type": "reasoning.encrypted", "data": "QUJD", "id": "rs_1", "index": 1}
        ])
    );
    assert!(back.get("reasoning").is_none());
    assert_eq!(got.result.unwrap().text, "Hello");

    // A model that sends plain text only gets that back.
    let plain = tool_call(json!({"reasoning": "Hm."}));
    let got = against(vec![Say::Stream(vec![plain]), words("Hello")], |_| {});
    assert_eq!(got.sent[1]["messages"][1]["reasoning"], "Hm.");
}

#[test]
fn other_services_get_only_what_they_know() {
    // DeepSeek refuses a conversation without the reasoning_content it sent;
    // others refuse fields they do not know.
    let thinks = tool_call(json!({"reasoning_content": "Hm.", "reasoning": "Hm."}));
    let server = FakeServer::start(4, move |index, _, stream| {
        let events = match index {
            0 => vec![thinks.clone()],
            _ => vec![json!({"choices": [{"delta": {"content": "x"}, "finish_reason": "stop"}]})],
        };
        write_sse(stream, &[sse_body(&events)]);
    });
    let mut messages = vec![Message::user("Hi")];
    let ask = |config: &Config, messages: &mut Vec<Message>| {
        messages.push(Message::user("Go on"));
        let tools: [ToolDefinition; 1] = [outline_tool()];
        run(
            config,
            &ApiKey::new("sk"),
            messages,
            &tools,
            &mut |_: &ToolCall| Ok(String::new()),
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    let config = config_for(&server);
    ask(&config, &mut messages);
    ask(&config, &mut messages);
    let mut other = config.clone();
    other.provider.base_url = other.provider.base_url.replace("/v1", "/v2");
    ask(&other, &mut messages);
    let sent: Vec<Value> = server.finish().iter().map(|r| r.json()).collect();
    for body in &sent[1..3] {
        assert_eq!(body["messages"][2]["reasoning_content"], "Hm.");
        assert!(body["messages"][2].get("reasoning").is_none());
    }
    assert!(!sent[3].to_string().contains("reasoning"));
}

#[test]
fn an_answer_cut_off_says_so() {
    let cut = json!({"choices": [{"delta": {"content": "The first"}, "finish_reason": "length"}]});
    let got = against(vec![Say::Stream(vec![cut])], |_| {});
    let summary = got.result.unwrap();
    assert!(summary.cut_off);
    assert_eq!(summary.text, "The first");
    assert!(!against(vec![words("All.")], |_| {}).result.unwrap().cut_off);

    // Cut off inside the arguments of a tool: the model is told why.
    let half = json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
        "function": {"name": "get_outline", "arguments": "{\"sec"}}]}, "finish_reason": "length"}]});
    let got = against(vec![Say::Stream(vec![half]), words("Sorry.")], |_| {});
    let told = got.sent[1]["messages"][2]["content"].as_str().unwrap();
    assert!(told.contains("length limit"), "{told}");
}

#[test]
fn odd_thinking_fields_do_not_break_the_answer() {
    let odd = [
        json!({"reasoning": {"effort": "high"}, "content": "x"}),
        json!({"reasoning_details": "text", "content": "x"}),
        json!({"reasoning_details": [1, null, {"type": "reasoning.text"}, {"type": "reasoning.text", "index": 0}, {"type": "reasoning.text", "index": 0, "text": 5}], "content": "x"}),
        json!({"reasoning_content": 5, "reasoning": null, "content": "x"}),
    ];
    for delta in odd {
        let event = json!({"choices": [{"delta": delta, "finish_reason": "stop"}]});
        let got = against(vec![Say::Stream(vec![event])], |_| {});
        assert_eq!(got.result.unwrap().text, "x");
    }
}
