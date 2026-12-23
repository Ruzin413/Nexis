//! Anthropic's Messages API: request bodies, streamed events and the model
//! list, behind the same [`crate::run`] as the OpenAI format.
//!
//! Checked against platform.claude.com/docs on 2026-12-16 (API version
//! 2026-10-21): the system prompt is a top-level field, tool calls are
//! `tool_use` blocks in the assistant's content, and their results are
//! `tool_result` blocks in the next user message.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::client::{ApiError, Event, ModelInfo, Round, Stream, map_api_error};
use crate::config::Config;
use crate::error::Error;
use crate::openai;
use crate::pictures;
use crate::provider::Listing;
use crate::types::{FunctionCall, Message, Role, Thinking, ToolCall, ToolDefinition, Usage};
use crate::web::{self, Searched};

/// Most parts kept of one answer.
const MOST_PARTS: usize = 500;

pub(crate) fn request_body(
    config: &Config,
    messages: &[Message],
    tools: &[ToolDefinition],
    searches: u32,
    longest: u32,
) -> Result<String, Error> {
    let mut system = Vec::new();
    let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for message in messages {
        let text = message.content.as_deref().unwrap_or("");
        let (role, blocks) = match message.role {
            Role::System => {
                if !text.trim().is_empty() {
                    system.push(text);
                }
                continue;
            }
            Role::User => ("user", text_block(text).into_iter().collect()),
            // With what it found, exactly as it came.
            Role::Assistant if !message.parts.is_empty() => ("assistant", message.parts.clone()),
            Role::Assistant => {
                let mut blocks: Vec<Value> = text_block(text).into_iter().collect();
                for call in &message.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tool_id(&call.id),
                        "name": call.function.name,
                        "input": arguments_object(&call.function.arguments),
                    }));
                }
                ("assistant", blocks)
            }
            Role::Tool => {
                let mut block = json!({
                    "type": "tool_result",
                    "tool_use_id": tool_id(message.tool_call_id.as_deref().unwrap_or("")),
                    "content": pictures::tool_result(text, &message.pictures),
                });
                if is_error_result(text) {
                    block["is_error"] = Value::Bool(true);
                }
                ("user", vec![block])
            }
        };
        if blocks.is_empty() {
            continue;
        }
        // One turn per role in a row: the results of one assistant turn's
        // calls go back together in one user message.
        match turns.last_mut() {
            Some((last, existing)) if *last == role => existing.extend(blocks),
            _ => turns.push((role, blocks)),
        }
    }
    let mut body = Map::new();
    body.insert(
        "model".into(),
        Value::String(config.model.trim().to_owned()),
    );
    body.insert("max_tokens".into(), json!(longest.max(1)));
    body.insert("stream".into(), Value::Bool(true));
    if !system.is_empty() {
        body.insert("system".into(), Value::String(system.join("\n\n")));
    }
    body.insert(
        "messages".into(),
        Value::Array(
            turns
                .into_iter()
                .map(|(role, content)| json!({"role": role, "content": content}))
                .collect(),
        ),
    );
    let ours = tools.iter().map(|tool| {
        json!({
            "name": tool.function.name,
            "description": tool.function.description,
            "input_schema": tool.function.parameters,
        })
    });
    // Results that go back are only sure to be read with the tool in the
    // list, so it stays there for one more search when none are left.
    let found = messages.iter().any(|m| !m.parts.is_empty());
    let searches = searches.max(u32::from(found));
    let tools: Vec<Value> = ours.chain(web::tool(config, searches)).collect();
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
    }
    serde_json::to_string(&Value::Object(body)).map_err(|_| Error::Config {
        message: "Could not encode the request.".to_owned(),
    })
}

fn text_block(text: &str) -> Option<Value> {
    (!text.trim().is_empty()).then(|| json!({"type": "text", "text": text}))
}

/// Tool ids made by another service may hold characters Anthropic does not
/// take in an id. The same id always maps to the same text, so a call and
/// its result still match.
fn tool_id(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "call".to_owned()
    } else {
        clean
    }
}

/// Tool arguments are a JSON text; Anthropic wants the object itself.
fn arguments_object(arguments: &str) -> Value {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value @ Value::Object(_)) => value,
        _ => json!({}),
    }
}

/// Results the loop writes for failed calls look like `{"error": "..."}`.
fn is_error_result(text: &str) -> bool {
    serde_json::from_str::<Value>(text).is_ok_and(|value| {
        value
            .as_object()
            .is_some_and(|map| map.len() == 1 && map.contains_key("error"))
    })
}

#[derive(Default)]
struct ToolUse {
    id: String,
    name: String,
    input: String,
}

/// One streamed answer.
pub(crate) struct Answer {
    round: u32,
    text: String,
    /// Tool calls by block index, in the order they started.
    tools: Vec<ToolUse>,
    by_index: HashMap<u64, usize>,
    input_tokens: u64,
    output_tokens: u64,
    saw_event: bool,
    stopped: bool,
    stop_reason: Option<String>,
    /// All parts as they came, by their numbers, with the text of the
    /// arguments that is still arriving.
    parts: Vec<(u64, Value, String)>,
    searched: Searched,
}

impl Answer {
    pub(crate) fn new(round: u32) -> Self {
        Self {
            round,
            text: String::new(),
            tools: Vec::new(),
            by_index: HashMap::new(),
            input_tokens: 0,
            output_tokens: 0,
            saw_event: false,
            stopped: false,
            stop_reason: None,
            parts: Vec::new(),
            searched: Searched::default(),
        }
    }

    fn usage(&mut self, usage: Option<&Value>) {
        let Some(usage) = usage else { return };
        self.searched.count_in(usage);
        let count = |name: &str| usage.get(name).and_then(Value::as_u64);
        let input = [
            "input_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]
        .iter()
        .filter_map(|name| count(name))
        .fold(None, |sum: Option<u64>, n| {
            Some(sum.unwrap_or(0).saturating_add(n))
        });
        if let Some(input) = input {
            self.input_tokens = input;
        }
        // Counts in message_delta are totals so far, not additions.
        if let Some(output) = count("output_tokens") {
            self.output_tokens = output;
        }
    }

    /// A part of the answer begins.
    fn part(&mut self, index: u64, block: &Value) {
        if self.parts.len() >= MOST_PARTS {
            return;
        }
        if block["type"] == "web_search_tool_result" {
            for page in block["content"].as_array().into_iter().flatten() {
                let text = |name: &str| page[name].as_str().unwrap_or_default();
                self.searched.add_page(text("url"), text("title"));
            }
        }
        if block["type"] == "server_tool_use"
            && let Some(words) = block["input"]["query"].as_str()
        {
            self.searched.add_words(words);
        }
        self.parts.push((index, block.clone(), String::new()));
    }

    /// More of a part that has begun.
    fn grow(&mut self, index: u64, delta: &Value) {
        let Some((_, block, input)) = self.parts.iter_mut().rev().find(|p| p.0 == index) else {
            return;
        };
        let piece = |name: &str| delta[name].as_str().unwrap_or_default();
        match delta["type"].as_str() {
            Some("text_delta") => {
                if let Some(Value::String(text)) = block.get_mut("text") {
                    text.push_str(piece("text"));
                }
            }
            Some("input_json_delta") => input.push_str(piece("partial_json")),
            Some("citations_delta") => {
                if let Some(block) = block.as_object_mut() {
                    let list = block.entry("citations").or_insert(Value::Null);
                    if list.is_null() {
                        *list = json!([]);
                    }
                    if let Some(list) = list.as_array_mut() {
                        list.push(delta["citation"].clone());
                    }
                }
            }
            _ => {}
        }
    }

    /// The whole answer to send back, when it searched the web, and the
    /// words of the searches.
    fn whole(&mut self) -> Vec<Value> {
        let parts = std::mem::take(&mut self.parts);
        let web = |b: &Value| {
            matches!(
                b["type"].as_str(),
                Some("server_tool_use" | "web_search_tool_result")
            )
        };
        if !parts.iter().any(|(_, b, _)| web(b)) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (_, mut block, input) in parts {
            if !input.trim().is_empty() {
                block["input"] = arguments_object(&input);
            }
            if block["type"] == "server_tool_use"
                && let Some(words) = block["input"]["query"].as_str()
            {
                self.searched.add_words(words);
            }
            // An empty text is refused when it comes back.
            let empty = block["text"].as_str().is_some_and(|t| t.trim().is_empty());
            if !(block["type"] == "text" && empty) {
                out.push(block);
            }
        }
        out
    }

    fn text(&mut self, text: &str, on_event: &mut dyn FnMut(Event)) {
        if !text.is_empty() {
            self.text.push_str(text);
            on_event(Event::Text(text.to_owned()));
        }
    }

    fn handle(
        &mut self,
        event: &Value,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        let text_of = |value: &Value, name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        match event.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => self.usage(event.pointer("/message/usage")),
            "content_block_start" => {
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                let block = event.get("content_block").unwrap_or(&Value::Null);
                self.part(index, block);
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => self.text(&text_of(block, "text"), on_event),
                    Some("tool_use") => {
                        self.tools.push(ToolUse {
                            id: text_of(block, "id"),
                            name: text_of(block, "name"),
                            input: String::new(),
                        });
                        self.by_index.insert(index, self.tools.len() - 1);
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                let delta = event.get("delta").unwrap_or(&Value::Null);
                self.grow(index, delta);
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => self.text(&text_of(delta, "text"), on_event),
                    Some("input_json_delta") => {
                        if let Some(&slot) = self.by_index.get(&index) {
                            self.tools[slot]
                                .input
                                .push_str(&text_of(delta, "partial_json"));
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = event.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(reason.to_owned());
                }
                self.usage(event.get("usage"));
            }
            "message_stop" => self.stopped = true,
            "error" => {
                let error: ApiError =
                    serde_json::from_value(event.get("error").cloned().unwrap_or(Value::Null))
                        .map_err(|_| Error::StreamError {
                            message: "the service stopped responding.".to_owned(),
                        })?;
                return Err(map_api_error(error, key));
            }
            // ping, content_block_stop and event types added later.
            _ => {}
        }
        Ok(())
    }
}

impl Stream for Answer {
    fn event(
        &mut self,
        data: &str,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        self.saw_event = true;
        let event: Value = serde_json::from_str(data).map_err(|_| Error::InvalidResponse {
            message: "The server sent a stream event that was not valid JSON.".to_owned(),
        })?;
        self.handle(&event, key, on_event)
    }

    fn whole_response(
        &mut self,
        body: &[u8],
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        let message: Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse {
            message: "The server sent a response that could not be read.".to_owned(),
        })?;
        if message.get("type").and_then(Value::as_str) == Some("error") {
            return self.handle(&message, key, on_event);
        }
        let Some(content) = message.get("content").and_then(Value::as_array) else {
            return Err(Error::InvalidResponse {
                message: "The server returned an empty response.".to_owned(),
            });
        };
        self.saw_event = true;
        self.stopped = true;
        self.stop_reason = message
            .get("stop_reason")
            .and_then(Value::as_str)
            .map(str::to_owned);
        self.usage(message.get("usage"));
        for (index, block) in content.iter().enumerate() {
            self.part(index as u64, block);
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                    self.text(text, on_event);
                }
                Some("tool_use") => self.tools.push(ToolUse {
                    id: block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    name: block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    input: block.get("input").map(Value::to_string).unwrap_or_default(),
                }),
                _ => {}
            }
        }
        Ok(())
    }

    fn growing(&self) -> Vec<(&str, bool)> {
        let calls = self.tools.iter().map(|t| (t.input.as_str(), true));
        std::iter::once((self.text.as_str(), false))
            .chain(calls)
            .collect()
    }

    fn saw_event(&self) -> bool {
        self.saw_event
    }

    fn complete(&self) -> bool {
        self.stopped || self.stop_reason.is_some()
    }

    fn finish(mut self: Box<Self>) -> Round {
        let round = self.round;
        let parts = self.whole();
        let searched = std::mem::take(&mut self.searched);
        let tool_calls = self
            .tools
            .into_iter()
            .enumerate()
            .map(|(n, tool)| ToolCall {
                id: if tool.id.is_empty() {
                    format!("call_r{round}_{n}")
                } else {
                    tool.id
                },
                kind: "function".to_owned(),
                function: FunctionCall {
                    name: tool.name,
                    // A tool without parameters may get no input at all.
                    arguments: if tool.input.trim().is_empty() {
                        "{}".to_owned()
                    } else {
                        tool.input
                    },
                },
            })
            .collect();
        Round {
            text: self.text,
            // Thinking is not asked for, so none comes.
            thinking: Thinking::default(),
            cut_off: self.stop_reason.as_deref() == Some("max_tokens"),
            tool_calls,
            run_by: None,
            searched,
            parts,
            paused: self.stop_reason.as_deref() == Some("pause_turn"),
            usage: Usage {
                prompt_tokens: self.input_tokens,
                completion_tokens: self.output_tokens,
                total_tokens: self.input_tokens.saturating_add(self.output_tokens),
                cost: 0.0,
                cost_reported: false,
            },
        }
    }
}

/// One page of the model list, and the id to continue after if there are
/// more.
pub(crate) fn parse_models(body: &[u8]) -> Result<(Vec<ModelInfo>, Option<String>), Error> {
    let mut models = openai::parse_models(body, Listing::Anthropic)?;
    // Every one of them sees; the list does not say it.
    models.iter_mut().for_each(|m| m.pictures = Some(true));
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let more = value.get("has_more").and_then(Value::as_bool) == Some(true);
    let next = value
        .get("last_id")
        .and_then(Value::as_str)
        .filter(|id| more && !id.is_empty())
        .map(str::to_owned);
    Ok((models, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::Provider;

    fn config() -> Config {
        Config {
            max_output_tokens: 1000,
            ..Config::for_provider(Provider::by_id("anthropic").unwrap(), "claude-x")
        }
    }

    #[test]
    fn conversation_becomes_turns_with_blocks() {
        let messages = vec![
            Message::system("Be brief."),
            Message::user("Total B?"),
            Message::assistant_with_tool_calls(
                Some("Reading.".into()),
                vec![
                    ToolCall::function("call:1", "read_range", r#"{"range":"B1:B3"}"#),
                    ToolCall::function("t2", "get_outline", "not json"),
                ],
            ),
            Message::tool("call:1", "[[1],[2]]"),
            Message::tool("t2", r#"{"error":"bad arguments"}"#),
            Message::assistant("It is 3."),
            Message::user("Thanks"),
        ];
        let tools = [ToolDefinition::function(
            "read_range",
            "Read cells",
            json!({"type": "object", "properties": {}}),
        )];
        let body: Value =
            serde_json::from_str(&request_body(&config(), &messages, &tools, 0, 1000).unwrap())
                .unwrap();
        assert_eq!(
            body,
            json!({
                "model": "claude-x",
                "max_tokens": 1000,
                "stream": true,
                "system": "Be brief.",
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "Total B?"}]},
                    {"role": "assistant", "content": [
                        {"type": "text", "text": "Reading."},
                        {"type": "tool_use", "id": "call_1", "name": "read_range", "input": {"range": "B1:B3"}},
                        {"type": "tool_use", "id": "t2", "name": "get_outline", "input": {}},
                    ]},
                    {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "call_1", "content": "[[1],[2]]"},
                        {"type": "tool_result", "tool_use_id": "t2", "content": "{\"error\":\"bad arguments\"}", "is_error": true},
                    ]},
                    {"role": "assistant", "content": [{"type": "text", "text": "It is 3."}]},
                    {"role": "user", "content": [{"type": "text", "text": "Thanks"}]},
                ],
                "tools": [{"name": "read_range", "description": "Read cells", "input_schema": {"type": "object", "properties": {}}}],
            })
        );
    }

    #[test]
    fn stream_events_build_text_tools_and_usage() {
        let events = [
            r#"{"type":"message_start","message":{"usage":{"input_tokens":470,"cache_read_input_tokens":30,"output_tokens":2}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"नमस्ते "}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"read_range","input":{}}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"range\":"}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"A1\"}"}}"#,
            r#"{"type":"content_block_stop","index":1}"#,
            r#"{"type":"some_future_event"}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":89}}"#,
            r#"{"type":"message_stop"}"#,
        ];
        let mut answer = Box::new(Answer::new(0));
        let mut texts = Vec::new();
        for event in events {
            answer
                .event(event, "", &mut |e| {
                    if let Event::Text(t) = e {
                        texts.push(t)
                    }
                })
                .unwrap();
        }
        assert!(answer.complete());
        let round = answer.finish();
        assert_eq!(texts, ["नमस्ते "]);
        assert_eq!(round.text, "नमस्ते ");
        assert_eq!(
            round.tool_calls,
            [ToolCall::function(
                "toolu_1",
                "read_range",
                r#"{"range":"A1"}"#
            )]
        );
        assert_eq!(
            round.usage,
            Usage {
                prompt_tokens: 500,
                completion_tokens: 89,
                total_tokens: 589,
                cost: 0.0,
                cost_reported: false,
            }
        );
    }

    #[test]
    fn error_event_is_an_error() {
        let mut answer = Answer::new(0);
        let error = answer
            .event(
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
                "",
                &mut |_| {},
            )
            .unwrap_err();
        assert_eq!(error, Error::ModelUnavailable { status: 529 });
    }

    #[test]
    fn model_pages() {
        let body = br#"{"data":[{"type":"model","id":"claude-a","display_name":"Claude A","max_tokens":64000},{"display_name":"no id"}],"has_more":true,"last_id":"claude-a"}"#;
        let (models, next) = parse_models(body).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "Claude A");
        assert_eq!(models[0].max_output, Some(64000));
        assert_eq!(models[0].tools, None);
        assert_eq!(next.as_deref(), Some("claude-a"));
        let (_, next) = parse_models(br#"{"data":[],"has_more":false,"last_id":null}"#).unwrap();
        assert_eq!(next, None);
    }

    proptest::proptest! {
        #[test]
        fn random_input_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..400)) {
            let text = String::from_utf8_lossy(&bytes);
            let mut answer = Box::new(Answer::new(0));
            let _ = answer.event(&text, "", &mut |_| {});
            let _ = answer.whole_response(&bytes, "", &mut |_| {});
            let _ = answer.finish();
            let _ = parse_models(&bytes);
            let _ = openai::parse_models(&bytes, Listing::OpenAi);
        }

        #[test]
        fn random_events_never_panic(
            kinds in proptest::collection::vec(0usize..8, 0..20),
            index in 0u64..4,
            piece in "[a-z{}\":, ]{0,12}",
        ) {
            let names = [
                "message_start", "content_block_start", "content_block_delta",
                "message_delta", "message_stop", "error", "ping", "x",
            ];
            let mut answer = Box::new(Answer::new(0));
            for kind in kinds {
                let event = json!({
                    "type": names[kind],
                    "index": index,
                    "content_block": {"type": if index % 2 == 0 { "text" } else { "tool_use" }, "text": piece, "id": piece},
                    "delta": {"type": if index % 2 == 0 { "text_delta" } else { "input_json_delta" }, "text": piece, "partial_json": piece, "stop_reason": piece},
                    "usage": {"input_tokens": index, "output_tokens": index},
                    "error": {"type": piece},
                });
                let _ = answer.event(&event.to_string(), "", &mut |_| {});
            }
            let _ = answer.finish();
        }
    }
}
