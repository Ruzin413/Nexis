//! Models that never stop. Real one on 2026-12-23: one answer of 131,072
//! tokens in 273 seconds, for $0.0316 where $0.006 were allowed.

mod common;

use std::io::Write;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::*;
use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, Money, Provider, RunSummary, ToolCall, Usage, run,
};
use serde_json::{Value, json};

/// Far more than any test may let through.
const FAR: usize = 40_000_000;

/// Writes pieces until the other side hangs up; how much went out is
/// counted.
fn without_end(stream: &mut TcpStream, sent: &AtomicUsize, piece: impl Fn(usize) -> Value) {
    let head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(head);
    for n in 0.. {
        let line = format!(
            "data: {}\n\n",
            json!({"choices": [{"index": 0, "delta": piece(n)}]})
        );
        if stream.write_all(line.as_bytes()).is_err() || sent.load(Ordering::Relaxed) > FAR {
            return;
        }
        sent.fetch_add(line.len(), Ordering::Relaxed);
    }
}

struct Outcome {
    result: Result<RunSummary, Error>,
    usage: Vec<Usage>,
    took: Duration,
}

fn ask(config: &Config) -> Outcome {
    let mut usage = Vec::new();
    let began = Instant::now();
    let result = run(
        config,
        &ApiKey::new("sk-test"),
        &mut vec![Message::user("An invitation with gold ornaments")],
        &[outline_tool()],
        &mut |_: &ToolCall| Ok("{}".to_owned()),
        &mut |event| {
            if let Event::Usage(u) = event {
                usage.push(u);
            }
        },
        &AtomicBool::new(false),
    );
    Outcome {
        result,
        usage,
        took: began.elapsed(),
    }
}

fn endless(
    piece: impl Fn(usize) -> Value + Send + 'static,
    change: impl FnOnce(&mut Config),
) -> Outcome {
    let sent = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&sent);
    let server = FakeServer::start(1, move |_, _, stream| without_end(stream, &count, &piece));
    let mut config = config_for(&server);
    change(&mut config);
    let got = ask(&config);
    // The connection was closed: the service could not go on.
    server.finish();
    assert!(sent.load(Ordering::Relaxed) < FAR, "nobody hung up");
    assert!(got.took < Duration::from_secs(20), "{:?}", got.took);
    got
}

fn varied(n: usize) -> Value {
    json!({"content": format!("Ornament {n} is gold and stands beside {}. ", n * 7)})
}

const PRICES: Money = Money {
    limit: 0.006,
    prompt: Some(1e-7),
    completion: Some(2.4e-7),
};

#[test]
fn the_same_words_again_and_again_are_stopped() {
    let pieces: [fn(usize) -> Value; 3] = [
        |_| json!({"content": "I will draw the ornament now. "}),
        |_| json!({"reasoning": "सुनको बुट्टा फेरि। "}),
        // The arguments of a tool, filled with blanks.
        |n| match n {
            0 => {
                json!({"tool_calls": [{"index": 0, "id": "c", "function": {"name": "draw", "arguments": "{\"shapes\": ["}}]})
            }
            _ => json!({"tool_calls": [{"index": 0, "function": {"arguments": "\n   "}}]}),
        },
    ];
    for piece in pieces {
        let got = endless(piece, |c| c.money = Some(PRICES));
        assert_eq!(got.result, Err(Error::Stuck));
        // What it cost until then is told, and it is little.
        assert_eq!(got.usage.len(), 1);
        assert!(
            got.usage[0].cost_reported && got.usage[0].cost < 0.001,
            "{:?}",
            got.usage
        );
        assert!(
            (400..4_000).contains(&got.usage[0].completion_tokens),
            "{:?}",
            got.usage
        );
    }
}

#[test]
fn the_money_ends_an_answer_while_it_arrives() {
    let got = endless(varied, |c| {
        c.money = Some(PRICES);
        c.max_output_tokens = 1_000_000;
    });
    assert_eq!(got.result, Err(Error::MoneyLimit { limit: 0.006 }));
    let cost = got.usage[0].cost;
    assert!((0.006..0.0066).contains(&cost), "{cost}");
}

#[test]
fn without_a_price_the_length_ends_it() {
    let got = endless(varied, |c| c.max_output_tokens = 2_000);
    assert_eq!(got.result, Err(Error::Stuck));
    let tokens = got.usage[0].completion_tokens;
    assert!((2_000..5_000).contains(&tokens), "{tokens}");
    assert!(!got.usage[0].cost_reported);
}

#[test]
fn between_two_steps_the_money_counts_what_the_service_reports() {
    let call = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {"tool_calls":
        [{"index": 0, "id": "c", "function": {"name": "get_outline", "arguments": "{\"section\": 1}"}}]}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15, "cost": 0.004}});
    let server = FakeServer::start(2, move |_, _, stream| {
        write_sse(stream, &[sse_body(std::slice::from_ref(&call))]);
    });
    let mut config = config_for(&server);
    config.money = Some(PRICES);
    let mut messages = vec![Message::user("Go on")];
    let mut done = 0;
    let result = run(
        &config,
        &ApiKey::new("sk-test"),
        &mut messages,
        &[outline_tool()],
        &mut |_: &ToolCall| {
            done += 1;
            Ok("{}".to_owned())
        },
        &mut |_| {},
        &AtomicBool::new(false),
    );
    assert_eq!(result, Err(Error::MoneyLimit { limit: 0.006 }));
    // What the second answer asked for was still done, as it was paid for.
    assert_eq!((done, server.finish().len()), (2, 2));
}

#[test]
fn a_refused_limit_is_asked_for_in_another_way() {
    let refuse = |message: &'static str| (400, json!({"error": {"message": message}}).to_string());
    let ok = || {
        (
            200,
            json!({"choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}]})
                .to_string(),
        )
    };
    let sent = |id: &str, answers: Vec<(u16, String)>| -> Vec<Value> {
        let count = answers.len();
        let server = FakeServer::start(count, move |i, _, stream| {
            let (status, body) = &answers[i];
            write_json_response(stream, *status, &[], body);
        });
        let provider = Provider {
            base_url: server.base(),
            ..Provider::by_id(id).unwrap()
        };
        let config = Config {
            retries: 0,
            ..Config::for_provider(provider, "test/model")
        };
        assert_eq!(ask(&config).result.unwrap().text, "ok");
        let limits = |b: Value| json!([b["max_tokens"], b["max_completion_tokens"]]);
        server.finish().iter().map(|r| limits(r.json())).collect()
    };
    // NVIDIA allows 4,096.
    let small = refuse("max_tokens must be less than or equal to 4096, got 16000");
    assert_eq!(
        sent("nvidia", vec![small, ok()]),
        [json!([16000, null]), json!([4096, null])]
    );
    let name = "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.";
    assert_eq!(
        sent("mistral", vec![refuse(name), ok()]),
        [json!([16000, null]), json!([null, 16000])]
    );
    // A server that knows neither gets none; the watch still counts.
    let none = "Unrecognized argument: max_tokens";
    let neither = "Unrecognized argument: max_completion_tokens";
    assert_eq!(
        sent("groq", vec![refuse(none), refuse(neither), ok()]).last(),
        Some(&json!([null, null]))
    );
}

#[test]
fn a_long_table_is_no_circle() {
    let rows: Vec<Value> = (0..400).map(|_| json!(["", ""])).collect();
    let args = json!({"section": 1, "rows": rows}).to_string();
    assert!(args.len() > 2_500);
    let call = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "delta": {"tool_calls":
        [{"index": 0, "id": "c", "function": {"name": "get_outline", "arguments": args}}]}}]});
    let last =
        json!({"choices": [{"index": 0, "finish_reason": "stop", "delta": {"content": "Done."}}]});
    let answers = [sse_body(&[call]), sse_body(&[last])];
    let server = FakeServer::start(2, move |i, _, stream| {
        write_sse(stream, &split_bytes(&answers[i], 700));
    });
    assert_eq!(ask(&config_for(&server)).result.unwrap().text, "Done.");
    server.finish();
}

/// Most of what was billed in the real case never arrived, so the service
/// itself has to be told where to stop.
#[test]
fn the_service_is_told_how_much_the_money_pays_for() {
    let cut = json!({"choices": [{"index": 0, "finish_reason": "length", "delta": {"content": "Once"}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 4990, "total_tokens": 5000, "cost": 0.0499}});
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, &[sse_body(std::slice::from_ref(&cut))]);
    });
    let mut config = config_for(&server);
    config.money = Some(Money {
        limit: 0.05,
        prompt: Some(1e-6),
        completion: Some(1e-5),
    });
    // Ten dollars a million: five thousand tokens, not sixteen.
    assert_eq!(ask(&config).result, Err(Error::MoneyLimit { limit: 0.05 }));
    let asked = server.finish()[0].json()["max_tokens"].as_u64().unwrap();
    assert!((4_900..=5_000).contains(&asked), "{asked}");
}
