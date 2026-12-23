//! Who runs the model: what is sent for each choice, compared with the
//! examples in the services' documentation (read on 2026-12-23), and the
//! lists of companies, read from answers the services gave that day.

mod common;

use std::sync::atomic::AtomicBool;

use common::*;
use ed_ai_client::{
    ApiKey, Config, Error, Event, Message, NoRunner, Provider, Runner, RunnerChoice, RunnerOffer,
    ToolCall, Wish, list_models, list_runners, run,
};
use serde_json::{Value, json};

const OPENROUTER: &str = include_str!("answers/openrouter-endpoints.json");
const VERCEL: &str = include_str!("answers/vercel-endpoints.json");
const HUGGING_FACE: &str = include_str!("answers/huggingface-models.json");

fn at(service: &str, model: &str, server: &FakeServer) -> Config {
    Config {
        provider: Provider {
            base_url: server.base(),
            ..Provider::by_id(service).unwrap()
        },
        model: model.to_owned(),
        ..config_for(server)
    }
}

fn wish(wish: Wish) -> RunnerChoice {
    RunnerChoice {
        wish,
        ..Default::default()
    }
}

fn own(used: &[&str], never: &[&str], others: bool) -> RunnerChoice {
    let list = |ids: &[&str]| {
        let runner = |id: &&str| Runner {
            id: (*id).to_owned(),
            name: (*id).to_owned(),
        };
        ids.iter().map(runner).collect()
    };
    RunnerChoice {
        wish: Wish::Own,
        used: list(used),
        never: list(never),
        others,
        keep_nothing: false,
    }
}

fn ask(config: &Config) -> (Result<String, Error>, Vec<Event>) {
    let mut events = Vec::new();
    let result = run(
        config,
        &ApiKey::new("sk-test"),
        &mut vec![Message::user("Hello")],
        &[],
        &mut |_: &ToolCall| Ok(String::new()),
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    );
    (result.map(|summary| summary.text), events)
}

/// The request a choice leads to.
fn sent(service: &str, choice: RunnerChoice, private: bool) -> Value {
    let body = sse_body(&[
        json!({"choices": [{"index": 0, "delta": {"content": "ok"}, "finish_reason": "stop"}]}),
    ]);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let config = Config {
        runners: choice,
        deny_data_collection: private,
        ..at(service, "maker/model", &server)
    };
    assert_eq!(ask(&config).0.as_deref(), Ok("ok"));
    server.finish()[0].json()
}

#[test]
fn openrouter_gets_the_fields_of_its_documentation() {
    let nothing_kept = |choice: RunnerChoice| RunnerChoice {
        keep_nothing: true,
        ..choice
    };
    // Each choice with the fields of the page's example for it.
    let cases = [
        (RunnerChoice::default(), json!({})),
        (wish(Wish::Cheapest), json!({"sort": "price"})),
        (wish(Wish::Fastest), json!({"sort": "throughput"})),
        (wish(Wish::Quickest), json!({"sort": "latency"})),
        (
            own(&["openai", "deepinfra"], &[], true),
            json!({"order": ["openai", "deepinfra"]}),
        ),
        (
            own(&["openai", "deepinfra"], &[], false),
            json!({"order": ["openai", "deepinfra"], "allow_fallbacks": false}),
        ),
        (
            own(&["deepinfra/turbo"], &[], false),
            json!({"order": ["deepinfra/turbo"], "allow_fallbacks": false}),
        ),
        (
            own(&[], &["deepinfra"], true),
            json!({"ignore": ["deepinfra"]}),
        ),
        (nothing_kept(RunnerChoice::default()), json!({"zdr": true})),
        (
            nothing_kept(wish(Wish::Cheapest)),
            json!({"sort": "price", "zdr": true}),
        ),
        // Nobody ticked: nothing to keep to, so OpenRouter chooses.
        (own(&[], &[], false), json!({})),
    ];
    for (choice, fields) in cases {
        for (private, collection) in [(true, "deny"), (false, "allow")] {
            let mut want = json!({"require_parameters": true, "data_collection": collection});
            want.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let body = sent("openrouter", choice.clone(), private);
            assert_eq!(body["provider"], want, "{choice:?}");
            assert_eq!(body["model"], "maker/model");
        }
    }
    // A choice made before another wish was picked does not leak into it.
    let old = RunnerChoice {
        wish: Wish::Fastest,
        ..own(&["a"], &["b"], false)
    };
    let body = sent("openrouter", old, true);
    assert_eq!(
        body["provider"],
        json!({"require_parameters": true, "data_collection": "deny", "sort": "throughput"})
    );
}

#[test]
fn vercel_gets_the_fields_of_its_documentation() {
    let kept = RunnerChoice {
        keep_nothing: true,
        ..Default::default()
    };
    let cases = [
        (wish(Wish::Cheapest), json!({"sort": "cost"})),
        (wish(Wish::Fastest), json!({"sort": "tps"})),
        (wish(Wish::Quickest), json!({"sort": "ttft"})),
        (
            own(&["bedrock", "anthropic"], &[], true),
            json!({"order": ["bedrock", "anthropic"]}),
        ),
        (
            own(&["bedrock", "anthropic"], &[], false),
            json!({"order": ["bedrock", "anthropic"], "only": ["bedrock", "anthropic"]}),
        ),
        (kept, json!({"zeroDataRetention": true})),
    ];
    for (choice, fields) in cases {
        let body = sent("vercel", choice.clone(), false);
        assert_eq!(
            body["providerOptions"],
            json!({"gateway": fields}),
            "{choice:?}"
        );
        assert!(body.get("provider").is_none());
        let body = sent("vercel", choice, true);
        let gateway = &body["providerOptions"]["gateway"];
        assert_eq!(gateway["disallowPromptTraining"], true);
    }
    let body = sent("vercel", RunnerChoice::default(), false);
    assert!(body.get("providerOptions").is_none());
}

#[test]
fn hugging_face_gets_a_suffix() {
    let cases = [
        (RunnerChoice::default(), "maker/model"),
        (wish(Wish::Cheapest), "maker/model:cheapest"),
        (wish(Wish::Fastest), "maker/model:fastest"),
        (own(&["novita"], &[], true), "maker/model:novita"),
        (own(&[], &[], true), "maker/model"),
    ];
    for (choice, model) in cases {
        let body = sent("huggingface", choice, true);
        assert_eq!(body["model"], model);
        assert!(body.get("provider").is_none() && body.get("providerOptions").is_none());
    }
}

#[test]
fn other_services_get_nothing_of_it() {
    for service in ["openai", "groq", "perplexity"] {
        let body = sent(service, own(&["a"], &["b"], false), true);
        let names: Vec<&String> = body.as_object().unwrap().keys().collect();
        let known = [
            "messages",
            "model",
            "stream",
            "stream_options",
            // The limit of the answer goes to all.
            "max_tokens",
            "max_completion_tokens",
        ];
        assert!(
            names.iter().all(|n| known.contains(&n.as_str())),
            "{service}: {names:?}"
        );
        assert_eq!(body["model"], "maker/model");
    }
}

/// The list, read from a saved answer, and the path and key it was asked with.
fn read(
    service: &str,
    model: &str,
    key: &str,
    answer: &'static str,
) -> (Vec<RunnerOffer>, String, Option<String>) {
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 200, &[], answer)
    });
    let offers = list_runners(&at(service, model, &server), &ApiKey::new(key)).unwrap();
    let request = server.finish().remove(0);
    let auth = request.headers.get("authorization").cloned();
    (offers, request.path, auth)
}

fn close(value: Option<f64>, want: f64) -> bool {
    value.is_some_and(|v| (v - want).abs() < want * 1e-9)
}

#[test]
fn the_companies_of_openrouter() {
    let (offers, path, auth) = read("openrouter", "openai/gpt-oss-120b", "sk-or", OPENROUTER);
    assert_eq!(path, "/api/v1/models/openai/gpt-oss-120b/endpoints");
    assert_eq!(auth.as_deref(), Some("Bearer sk-or"));
    assert_eq!(offers.len(), 19);
    let first = &offers[0];
    assert_eq!(
        (first.id.as_str(), first.name.as_str()),
        ("near-ai/fp4", "Near AI")
    );
    assert!(close(first.prompt_price, 0.03e-6) && close(first.completion_price, 0.15e-6));
    assert_eq!((first.bits, first.uptime), (Some(4), Some(100.0)));
    // It was asked without a key, so it says nothing of these.
    assert_eq!((first.speed, first.start), (None, None));
    let bedrock = offers.iter().find(|o| o.id == "amazon-bedrock").unwrap();
    assert_eq!(bedrock.bits, None);

    // A free variant has a colon in its name. No key is needed.
    let (_, path, auth) = read("openrouter", "a/b:free", "", OPENROUTER);
    assert_eq!(path, "/api/v1/models/a/b%3Afree/endpoints");
    assert_eq!(auth, None);
}

#[test]
fn the_companies_of_vercel() {
    let (offers, path, _) = read("vercel", "openai/gpt-oss-120b", "k", VERCEL);
    assert_eq!(path, "/api/v1/models/openai/gpt-oss-120b/endpoints");
    let ids: Vec<&str> = offers.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "baseten", "bedrock", "cerebras", "groq", "nebius", "parasail"
        ]
    );
    let bedrock = &offers[1];
    assert!(close(bedrock.prompt_price, 0.15e-6) && close(bedrock.start, 0.3705));
    assert!(close(bedrock.speed, 142.72604755353652) && close(bedrock.uptime, 99.9801));
    assert_eq!(bedrock.keeps_nothing, Some(true));
    assert_eq!(offers[2].keeps_nothing, Some(false));
    assert_eq!((offers[2].speed, offers[0].bits), (None, Some(4)));
}

#[test]
fn the_companies_of_hugging_face() {
    let (offers, path, _) = read("huggingface", "Qwen/Qwen3.8-27B", "k", HUGGING_FACE);
    assert_eq!(path, "/api/v1/models");
    assert_eq!(offers.len(), 16);
    let first = &offers[0];
    assert_eq!(
        (first.id.as_str(), first.name.as_str()),
        ("cerebras", "Cerebras")
    );
    assert!(close(first.prompt_price, 0.99e-6) && close(first.completion_price, 1.49e-6));
    assert!(close(first.speed, 638.0) && close(first.start, 0.137));
    assert_eq!((first.bits, first.uptime), (Some(16), Some(100.0)));
}

#[test]
fn a_list_that_cannot_be_read_is_an_error() {
    let cases = [
        ("openrouter", 200, r#"{"data": {"id": "x"}}"#),
        ("openrouter", 200, "<html>"),
        ("huggingface", 200, HUGGING_FACE),
    ];
    for (service, status, answer) in cases {
        let server = FakeServer::start(1, move |_, _, stream| {
            write_json_response(stream, status, &[], answer)
        });
        let config = at(service, "nobody/nothing", &server);
        let error = list_runners(&config, &ApiKey::new("k")).unwrap_err();
        server.finish();
        assert!(matches!(error, Error::InvalidResponse { .. }), "{error:?}");
    }
    // A service without the choice is not asked.
    let server = FakeServer::start(0, |_, _, _| {});
    let config = at("openai", "gpt", &server);
    assert_eq!(list_runners(&config, &ApiKey::new("k")), Ok(Vec::new()));
    assert!(server.finish().is_empty());
}

#[test]
fn vercel_prices_are_for_one_token() {
    // The first model of its list, shortened.
    let body = r#"{"object":"list","data":[{"id":"alibaba/qwen-3-14b","name":"Qwen3-14B","context_window":40960,"max_tokens":16384,"type":"language","supported_parameters":["max_tokens","tools"],"pricing":{"input":"0.00000012","output":"0.00000024"}},{"id":"alibaba/happywan","type":"video","pricing":{}}]}"#;
    let server = FakeServer::start(1, move |_, _, stream| {
        write_json_response(stream, 200, &[], body)
    });
    let models = list_models(&at("vercel", "", &server), &ApiKey::new("k")).unwrap();
    server.finish();
    assert_eq!(models.len(), 1);
    assert!(close(models[0].prompt_price, 0.12e-6));
    assert!(close(models[0].completion_price, 0.24e-6));
    assert_eq!(
        (models[0].tools, models[0].max_output),
        (Some(true), Some(16384))
    );
}

fn told(service: &str, chunks: &[Value]) -> Vec<String> {
    let body = sse_body(chunks);
    let server = FakeServer::start(1, move |_, _, stream| {
        write_sse(stream, std::slice::from_ref(&body))
    });
    let (result, events) = ask(&at(service, "maker/model", &server));
    server.finish();
    assert!(result.is_ok(), "{result:?}");
    events
        .into_iter()
        .filter_map(|e| match e {
            Event::RunBy(company) => Some(company),
            _ => None,
        })
        .collect()
}

#[test]
fn an_answer_says_who_ran_it() {
    let piece = |provider: Value| {
        json!({"id": "gen-abc123", "object": "chat.completion.chunk", "model": "openai/gpt-4o",
               "provider": provider, "choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": null}]})
    };
    let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
    let answer = |provider: Value| [piece(provider.clone()), piece(provider), end.clone()];
    assert_eq!(told("openrouter", &answer("OpenAI".into())), ["OpenAI"]);
    assert!(told("openrouter", &answer(7.into())).is_empty());
    assert!(told("openrouter", &answer("\n ".into())).is_empty());
    // Elsewhere the field means something else, or nothing.
    assert!(told("openai", &answer("OpenAI".into())).is_empty());
    let last = json!({"choices": [{"index": 0, "finish_reason": "stop", "delta": {
        "content": "a", "provider_metadata": {"gateway": {"routing": {"finalProvider": "bedrock"}}}}}]});
    assert_eq!(told("vercel", &[last]), ["bedrock"]);
}

#[test]
fn a_choice_that_leaves_nobody_says_what_to_change() {
    let refused = |service: &str, choice: RunnerChoice, status: u16, body: Value| {
        let body = body.to_string();
        let server = FakeServer::start(1, move |_, _, stream| {
            write_json_response(stream, status, &[], &body)
        });
        let config = Config {
            runners: choice,
            ..at(service, "maker/model", &server)
        };
        let error = ask(&config).0.unwrap_err();
        server.finish();
        error
    };
    // The example of openrouter.ai/docs/guides/routing/routers/router-metadata.
    let nobody = json!({"error": {"code": 404, "message": "No allowed providers are available for the selected model. Providers serving openai/gpt-4o-mini: openai, but your request's provider.only preference permits only: azure."}});
    let error = refused("openrouter", own(&["azure"], &[], false), 404, nobody);
    assert_eq!(
        error,
        Error::NoRunner {
            why: NoRunner::Chosen,
            status: 404
        }
    );
    assert!(error.to_string().contains("Tick another one"), "{error}");
    let kept = RunnerChoice {
        keep_nothing: true,
        ..Default::default()
    };
    // Vercel writes its reason as text: security-and-compliance/zdr.
    let vercel = json!({"error": "No ZDR providers available for model: example/model-name.", "type": "invalid_request_error", "statusCode": 400});
    let error = refused("vercel", kept, 400, vercel);
    assert!(
        matches!(
            error,
            Error::NoRunner {
                why: NoRunner::KeepNothing,
                ..
            }
        ),
        "{error:?}"
    );
    let down = json!({"error": {"code": 503, "message": "Provider returned error"}});
    let alone = own(&["novita"], &[], true);
    let error = refused("huggingface", alone, 503, down.clone());
    assert!(
        matches!(
            error,
            Error::NoRunner {
                why: NoRunner::Down,
                ..
            }
        ),
        "{error:?}"
    );
    let error = refused("openrouter", own(&["a"], &[], true), 503, down);
    assert_eq!(error, Error::ModelUnavailable { status: 503 });
}
