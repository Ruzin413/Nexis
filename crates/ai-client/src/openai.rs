//! The OpenAI chat completions format: request bodies, streamed chunks and
//! model lists. Most services speak it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::client::{ApiError, Event, ModelInfo, Round, Stream, map_api_error};
use crate::config::Config;
use crate::error::Error;
use crate::pictures::{Sent, sent};
use crate::price::Price;
use crate::provider::{AnswerLimit, Listing, StreamUsage};
use crate::routing;
use crate::web::{self, Searched};

/// Most entries read from one model list.
pub(crate) const MAX_MODELS: usize = 5000;
use crate::types::{FunctionCall, Message, Thinking, ToolCall, ToolDefinition, Usage};

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: String,
    messages: Vec<Sent<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Offered<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
    /// Who may run the model; sent only where the service has such options.
    #[serde(flatten)]
    routing: Map<String, Value>,
    /// Sent only to services that document it.
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

/// A tool of ours, or the search of the service.
#[derive(Serialize)]
#[serde(untagged)]
enum Offered<'a> {
    Ours(&'a ToolDefinition),
    Web(Value),
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

/// `longest` limits the answer, under the name the service knows.
/// `searches` of the web may still be made.
pub(crate) fn request_body(
    config: &Config,
    messages: &[Message],
    tools: &[ToolDefinition],
    searches: u32,
    (name, longest): (AnswerLimit, u32),
    most: Option<Price>,
) -> Result<String, Error> {
    let provider = &config.provider;
    let request = ChatRequest {
        model: routing::model_name(config),
        messages: sent(messages, provider.privacy_routing),
        tools: tools
            .iter()
            .map(Offered::Ours)
            .chain(web::tool(config, searches).map(Offered::Web))
            .collect(),
        stream: true,
        max_tokens: (name == AnswerLimit::MaxTokens).then_some(longest),
        max_completion_tokens: (name == AnswerLimit::MaxCompletionTokens).then_some(longest),
        routing: routing::request_fields(config, most),
        stream_options: (provider.stream_usage == StreamUsage::Ask).then_some(StreamOptions {
            include_usage: true,
        }),
    };
    serde_json::to_string(&request).map_err(|_| Error::Config {
        message: "Could not encode the request.".to_owned(),
    })
}

#[derive(Debug, Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Option<Vec<StreamChoice>>,
    #[serde(default)]
    usage: Option<UsageWire>,
    /// Groq puts usage here.
    #[serde(default)]
    x_groq: Option<GroqExtra>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
struct GroqExtra {
    #[serde(default)]
    usage: Option<UsageWire>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: Option<StreamDelta>,
    /// Non-streamed responses carry `message` instead of `delta`.
    #[serde(default)]
    message: Option<StreamDelta>,
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<ToolCallDelta>>,
    // Read as any JSON: a service may use the name for something else, and
    // the answer must not fail for it.
    #[serde(default)]
    reasoning: Option<Value>,
    #[serde(default)]
    reasoning_content: Option<Value>,
    #[serde(default)]
    reasoning_details: Option<Value>,
    /// The pages an answer rests on, after a search of the web.
    #[serde(default)]
    annotations: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ToolCallDelta {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<FunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct FunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "de_arguments")]
    arguments: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct UsageWire {
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens: Option<u64>,
    #[serde(default)]
    total_tokens: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    cost: Option<f64>,
    #[serde(default)]
    server_tool_use_details: Option<Value>,
}

impl UsageWire {
    fn into_usage(self) -> Usage {
        let prompt_tokens = self.prompt_tokens.unwrap_or(0);
        let completion_tokens = self.completion_tokens.unwrap_or(0);
        let cost = self.cost.filter(|cost| cost.is_finite() && *cost >= 0.0);
        Usage {
            prompt_tokens,
            completion_tokens,
            total_tokens: self
                .total_tokens
                .unwrap_or(prompt_tokens.saturating_add(completion_tokens)),
            cost: cost.unwrap_or(0.0),
            cost_reported: cost.is_some(),
        }
    }
}

fn de_opt_f64<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    })
}

/// Arguments are a JSON string, but some servers send the object itself.
fn de_arguments<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text),
        Some(other) => Some(other.to_string()),
    })
}

/// Tool calls as their pieces arrive.
///
/// Pieces are matched by `index`. Some servers repeat an index for a second
/// call or leave it out, so a new `id` at a used index starts a new call, and
/// a piece without an index goes to the call with its id, or else to the
/// latest call.
#[derive(Default)]
struct ToolCalls {
    parts: Vec<ToolCallBuilder>,
    by_index: HashMap<usize, usize>,
}

#[derive(Default)]
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

impl ToolCalls {
    fn add(&mut self, delta: ToolCallDelta) {
        let id = delta.id.filter(|id| !id.is_empty());
        let slot = match delta.index {
            Some(index) => match self.by_index.get(&index) {
                Some(&slot)
                    if id.as_ref().is_none_or(|id| {
                        self.parts[slot].id.is_empty() || self.parts[slot].id == *id
                    }) =>
                {
                    slot
                }
                _ => {
                    let slot = self.new_part();
                    self.by_index.insert(index, slot);
                    slot
                }
            },
            None => match &id {
                Some(id) => match self.parts.iter().position(|part| part.id == *id) {
                    Some(slot) => slot,
                    None => self.new_part(),
                },
                None => match self.parts.len() {
                    0 => self.new_part(),
                    n => n - 1,
                },
            },
        };
        let part = &mut self.parts[slot];
        if let Some(id) = id {
            part.id = id;
        }
        if let Some(function) = delta.function {
            if let Some(name) = function.name.filter(|name| !name.is_empty()) {
                // Usually sent once; some servers repeat it with every piece.
                if part.name != name {
                    part.name.push_str(&name);
                }
            }
            if let Some(arguments) = function.arguments {
                part.arguments.push_str(&arguments);
            }
        }
    }

    fn new_part(&mut self) -> usize {
        self.parts.push(ToolCallBuilder::default());
        self.parts.len() - 1
    }

    fn finish(self, round: u32) -> Vec<ToolCall> {
        self.parts
            .into_iter()
            .enumerate()
            .map(|(n, part)| ToolCall {
                id: if part.id.is_empty() {
                    format!("call_r{round}_{n}")
                } else {
                    part.id
                },
                kind: "function".to_owned(),
                function: FunctionCall {
                    name: part.name,
                    // A tool without parameters may get no arguments at all.
                    arguments: if part.arguments.trim().is_empty() {
                        "{}".to_owned()
                    } else {
                        part.arguments
                    },
                },
            })
            .collect()
    }
}

/// Adds a block of thinking to those before it. Streamed blocks come in
/// pieces: a text or summary piece goes on the block before it when both
/// have the same type and index.
fn add_reasoning_detail(blocks: &mut Vec<Value>, piece: Value) {
    let field = match piece.get("type").and_then(Value::as_str) {
        Some("reasoning.text") => "text",
        Some("reasoning.summary") => "summary",
        _ => return blocks.push(piece),
    };
    let continues = |last: &&mut Value| {
        piece.get("index").is_some()
            && last.get("type") == piece.get("type")
            && last.get("index") == piece.get("index")
    };
    let last = blocks.last_mut().filter(continues);
    let (Some(last), Some(new)) = (last.and_then(Value::as_object_mut), piece.as_object()) else {
        return blocks.push(piece);
    };
    for (name, value) in new {
        match (last.get_mut(name), value) {
            (Some(Value::String(text)), Value::String(more)) if name == field => {
                text.push_str(more);
            }
            (Some(Value::Null) | None, _) => {
                last.insert(name.clone(), value.clone());
            }
            _ => {}
        }
    }
}

pub(crate) struct RoundState {
    round: u32,
    text: String,
    thinking: Thinking,
    tool_calls: ToolCalls,
    usage: Usage,
    saw_event: bool,
    done: bool,
    finish_reason: Option<String>,
    /// Where the answer names the company that ran it.
    told_in: &'static [&'static str],
    run_by: Option<String>,
    searched: Searched,
}

impl RoundState {
    pub(crate) fn new(round: u32, told_in: &'static [&'static str]) -> Self {
        Self {
            round,
            text: String::new(),
            thinking: Thinking::default(),
            tool_calls: ToolCalls::default(),
            usage: Usage::default(),
            saw_event: false,
            done: false,
            finish_reason: None,
            told_in,
            run_by: None,
            searched: Searched::default(),
        }
    }

    /// Looks for the company in an answer or a piece of it, until it is
    /// known.
    fn look_for_company(&mut self, data: &[u8]) {
        if self.run_by.is_none() && !self.told_in.is_empty() {
            self.run_by = serde_json::from_slice(data)
                .ok()
                .and_then(|value| routing::told(&value, self.told_in));
        }
    }

    /// Keeps a piece of thinking under each name it came with, and reports
    /// it once.
    fn think(
        &mut self,
        reasoning: Option<Value>,
        content: Option<Value>,
        details: Option<Value>,
        on_event: &mut dyn FnMut(Event),
    ) {
        let text = |value: Option<Value>| match value {
            Some(Value::String(text)) if !text.is_empty() => Some(text),
            _ => None,
        };
        let (reasoning, content) = (text(reasoning), text(content));
        for (kept, piece) in [
            (&mut self.thinking.reasoning, &reasoning),
            (&mut self.thinking.reasoning_content, &content),
        ] {
            if let Some(piece) = piece {
                kept.get_or_insert_default().push_str(piece);
            }
        }
        let details = match details {
            Some(Value::Array(blocks)) => blocks,
            _ => Vec::new(),
        };
        let shown = reasoning.or(content).or_else(|| {
            let parts = details.iter().filter_map(|b| {
                b.get("text")
                    .or_else(|| b.get("summary"))
                    .and_then(Value::as_str)
            });
            Some(parts.collect::<String>()).filter(|t| !t.is_empty())
        });
        for block in details {
            add_reasoning_detail(&mut self.thinking.reasoning_details, block);
        }
        if let Some(shown) = shown {
            on_event(Event::Thinking(shown));
        }
    }

    fn chunk(
        &mut self,
        chunk: StreamChunk,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        if let Some(error) = chunk.error {
            return Err(map_api_error(error, key));
        }
        if let Some(usage) = chunk.usage.or(chunk.x_groq.and_then(|extra| extra.usage)) {
            if let Some(tools) = &usage.server_tool_use_details {
                self.searched
                    .count_in(&serde_json::json!({"server_tool_use_details": tools}));
            }
            self.usage = usage.into_usage();
        }
        let Some(choice) = chunk.choices.and_then(|choices| choices.into_iter().next()) else {
            return Ok(());
        };
        if let Some(error) = choice.error {
            return Err(map_api_error(error, key));
        }
        if let Some(reason) = choice.finish_reason {
            if reason == "error" {
                return Err(Error::StreamError {
                    message: "the model provider stopped responding.".to_owned(),
                });
            }
            self.finish_reason = Some(reason);
        }
        let Some(delta) = choice.delta.or(choice.message) else {
            return Ok(());
        };
        self.think(
            delta.reasoning,
            delta.reasoning_content,
            delta.reasoning_details,
            on_event,
        );
        if let Some(content) = delta.content
            && !content.is_empty()
        {
            self.text.push_str(&content);
            on_event(Event::Text(content));
        }
        if let Some(pages) = &delta.annotations {
            self.searched.add_annotations(pages);
        }
        for call in delta.tool_calls.into_iter().flatten() {
            self.tool_calls.add(call);
        }
        Ok(())
    }
}

impl Stream for RoundState {
    fn event(
        &mut self,
        data: &str,
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        self.saw_event = true;
        let chunk: StreamChunk =
            serde_json::from_str(data).map_err(|_| Error::InvalidResponse {
                message: "The server sent a stream chunk that was not valid JSON.".to_owned(),
            })?;
        self.look_for_company(data.as_bytes());
        self.chunk(chunk, key, on_event)
    }

    fn whole_response(
        &mut self,
        body: &[u8],
        key: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(), Error> {
        let chunk: StreamChunk =
            serde_json::from_slice(body).map_err(|_| Error::InvalidResponse {
                message: "The server sent a response that could not be read.".to_owned(),
            })?;
        let has_choice = chunk.choices.as_ref().is_some_and(|c| !c.is_empty());
        if chunk.error.is_none() && !has_choice {
            return Err(Error::InvalidResponse {
                message: "The server returned an empty response.".to_owned(),
            });
        }
        self.saw_event = true;
        self.done = true;
        self.look_for_company(body);
        self.chunk(chunk, key, on_event)
    }

    fn growing(&self) -> Vec<(&str, bool)> {
        let thinking = &self.thinking;
        let thought = thinking
            .reasoning
            .as_ref()
            .or(thinking.reasoning_content.as_ref());
        let words = [Some(&self.text), thought].into_iter().flatten();
        let words = words.map(|t| (t.as_str(), false));
        let calls = self
            .tool_calls
            .parts
            .iter()
            .map(|p| (p.arguments.as_str(), true));
        words.chain(calls).collect()
    }

    fn saw_event(&self) -> bool {
        self.saw_event
    }

    fn complete(&self) -> bool {
        self.done || self.finish_reason.is_some()
    }

    fn finish(self: Box<Self>) -> Round {
        Round {
            text: self.text,
            thinking: self.thinking,
            cut_off: self.finish_reason.as_deref() == Some("length"),
            tool_calls: self.tool_calls.finish(self.round),
            usage: self.usage,
            run_by: self.run_by,
            searched: self.searched,
            parts: Vec::new(),
            paused: false,
        }
    }
}

/// Reads a model list. Entries without an id are skipped, and every other
/// field may be missing. Models the list says cannot chat are left out.
pub(crate) fn parse_models(body: &[u8], listing: Listing) -> Result<Vec<ModelInfo>, Error> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse {
        message: "The server sent a model list that could not be read.".to_owned(),
    })?;
    // Together AI sends the bare list.
    let entries = value
        .get("data")
        .unwrap_or(&value)
        .as_array()
        .ok_or_else(|| Error::InvalidResponse {
            message: "The server's answer has no model list.".to_owned(),
        })?;
    Ok(entries
        .iter()
        .take(MAX_MODELS)
        .filter_map(|entry| model_entry(entry, listing))
        .collect())
}

fn model_entry(entry: &Value, listing: Listing) -> Option<ModelInfo> {
    // DeepInfra keeps the details one level down.
    let details = entry.get("metadata").filter(|m| m.is_object());
    let field = |name: &str| {
        [Some(entry), details]
            .into_iter()
            .flatten()
            .find_map(|v| v.get(name).filter(|v| !v.is_null()))
    };
    let text = |name: &str| {
        field(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let number = |name: &str| field(name).and_then(Value::as_u64);
    let flag = |name: &str| field(name).and_then(Value::as_bool);
    let id = text("id")?;
    if !can_chat(entry, details) {
        return None;
    }
    let has = |list: &Value, name: &str| {
        list.as_array()
            .is_some_and(|l| l.iter().any(|p| p.as_str() == Some(name)))
    };
    // Hugging Face: the services that run the model, each with its own
    // price and limits.
    let hosts: Vec<&Value> = entry
        .get("providers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|h| h.get("status").and_then(Value::as_str) != Some("error"))
        .collect();
    let tools = match field("supported_parameters").filter(|p| p.is_array()) {
        Some(parameters) => Some(has(parameters, "tools")),
        None if listing == Listing::OpenRouter => Some(false),
        None if !hosts.is_empty() => all_agree(
            hosts
                .iter()
                .map(|h| h.get("supports_tools").and_then(Value::as_bool)),
        ),
        None => entry
            .get("capabilities")
            .and_then(|c| c.get("function_calling"))
            .and_then(Value::as_bool)
            .or_else(|| flag("supports_tools")),
    };
    // For how many tokens "input" and "output" are.
    let tokens = if listing == Listing::Vercel { 1.0 } else { 1e6 };
    let (prompt_price, completion_price) = if hosts.is_empty() {
        prices(entry, field("pricing"), tokens)
    } else {
        // Which one answers is not known: the dearest, so that no request
        // costs more than was shown.
        let each: Vec<Prices> = hosts
            .iter()
            .map(|h| prices(h, h.get("pricing"), tokens))
            .collect();
        (
            dearest(each.iter().map(|p| p.0)),
            dearest(each.iter().map(|p| p.1)),
        )
    };
    let host_limit = |name: &str| {
        hosts
            .iter()
            .filter_map(|h| h.get(name).and_then(Value::as_u64))
            .min()
    };
    Some(ModelInfo {
        name: text("name")
            .or_else(|| text("display_name"))
            .unwrap_or_else(|| id.clone()),
        context_length: number("context_length")
            .or_else(|| number("context_window"))
            .or_else(|| number("max_context_length"))
            .or_else(|| number("max_input_tokens"))
            .or_else(|| host_limit("context_length")),
        prompt_price,
        completion_price,
        tools,
        max_output: number("max_tokens")
            .or_else(|| number("max_completion_tokens"))
            .or_else(|| host_limit("max_completion_tokens")),
        // OpenRouter and Hugging Face.
        pictures: entry
            .get("architecture")
            .and_then(|a| a.get("input_modalities"))
            .filter(|m| m.is_array())
            .map(|m| has(m, "image")),
        id,
    })
}

/// The answer all give, if all say the same.
fn all_agree(mut answers: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let first = answers.next()??;
    answers.all(|a| a == Some(first)).then_some(first)
}

/// False only when the list says that the model does something else:
/// embeddings, images, speech.
fn can_chat(entry: &Value, details: Option<&Value>) -> bool {
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    // Mistral.
    let mistral = entry
        .get("capabilities")
        .and_then(|c| c.get("completion_chat"));
    // Fireworks AI.
    let fireworks = entry.get("supports_chat");
    if [mistral, fireworks]
        .into_iter()
        .flatten()
        .any(|v| v.as_bool() == Some(false))
    {
        return false;
    }
    // Together AI.
    if let Some(kind) = entry.get("type").and_then(Value::as_str)
        && !matches!(kind, "chat" | "language" | "model" | "code")
    {
        return false;
    }
    // OpenRouter and Hugging Face.
    let output = strings(
        entry
            .get("architecture")
            .and_then(|a| a.get("output_modalities")),
    );
    if !output.is_empty() && !output.iter().any(|m| m == "text") {
        return false;
    }
    // DeepInfra.
    let tags = strings(details.and_then(|d| d.get("tags")));
    let other = ["embed", "image-gen", "video-gen", "tts", "stt"];
    if tags.iter().any(|t| other.contains(&t.as_str())) {
        return false;
    }
    // xAI's image models have a price per image and none for text.
    let number = |name: &str| entry.get(name).and_then(Value::as_f64);
    number("image_price").is_none() || number("completion_text_token_price").is_some()
}

/// The highest price, unless one of them is not known.
fn dearest(mut prices: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    prices.try_fold(0.0, |most: f64, price| price.map(|p| most.max(p)))
}

/// Dollars per token for the prompt and the answer.
type Prices = (Option<f64>, Option<f64>);

/// The prices, from the ways services write them.
fn prices(entry: &Value, pricing: Option<&Value>, tokens: f64) -> Prices {
    let pair = |from: Option<&Value>, prompt: &str, answer: &str, scale: f64| {
        let get = |name: &str| price(from.and_then(|p| p.get(name))).map(|p| p / scale);
        Some((get(prompt), get(answer))).filter(|p| p.0.is_some() || p.1.is_some())
    };
    // OpenRouter and SambaNova: per token.
    pair(pricing, "prompt", "completion", 1.0)
        // Together AI, Hugging Face and Perplexity: per million tokens. Vercel:
        // per token.
        .or_else(|| pair(pricing, "input", "output", tokens))
        // DeepInfra: per million tokens.
        .or_else(|| pair(pricing, "input_tokens", "output_tokens", 1e6))
        // xAI: cents per hundred million tokens.
        .or_else(|| {
            pair(
                Some(entry),
                "prompt_text_token_price",
                "completion_text_token_price",
                1e10,
            )
        })
        .unwrap_or((None, None))
}

/// A price as a number or a decimal string.
fn price(value: Option<&Value>) -> Option<f64> {
    let price = match value? {
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    // OpenRouter marks routers whose price varies with -1.
    (price.is_finite() && price >= 0.0).then_some(price)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn delta(index: Option<usize>, id: Option<&str>, name: Option<&str>, args: &str) -> Value {
        json!({"index": index, "id": id, "function": {"name": name, "arguments": args}})
    }

    fn assemble(deltas: &[Value]) -> Vec<(String, String, String)> {
        let mut calls = ToolCalls::default();
        for d in deltas {
            calls.add(serde_json::from_value(d.clone()).unwrap());
        }
        calls
            .finish(0)
            .into_iter()
            .map(|c| (c.id, c.function.name, c.function.arguments))
            .collect()
    }

    fn call(id: &str, name: &str, args: &str) -> (String, String, String) {
        (id.to_owned(), name.to_owned(), args.to_owned())
    }

    #[test]
    fn tool_calls_interleaved_by_index() {
        let got = assemble(&[
            delta(Some(0), Some("a"), Some("f"), "{\"x\":"),
            delta(Some(1), Some("b"), Some("g"), "{\"y\":"),
            delta(Some(1), None, None, "2}"),
            delta(Some(0), None, None, "1}"),
        ]);
        assert_eq!(
            got,
            [call("a", "f", "{\"x\":1}"), call("b", "g", "{\"y\":2}")]
        );
    }

    #[test]
    fn tool_calls_index_starting_above_zero_and_repeated_name() {
        let got = assemble(&[
            delta(Some(3), Some("a"), Some("f"), "{\"x\""),
            delta(Some(3), Some("a"), Some("f"), ":1}"),
        ]);
        assert_eq!(got, [call("a", "f", "{\"x\":1}")]);
    }

    #[test]
    fn tool_calls_same_index_new_id_is_a_new_call() {
        let got = assemble(&[
            delta(Some(0), Some("a"), Some("f"), "{}"),
            delta(Some(0), Some("b"), Some("g"), "{\"k\":"),
            delta(Some(0), None, None, "1}"),
        ]);
        assert_eq!(got, [call("a", "f", "{}"), call("b", "g", "{\"k\":1}")]);
    }

    #[test]
    fn tool_calls_without_index_or_id_or_arguments() {
        let got = assemble(&[
            delta(None, Some("a"), Some("f"), "{\"x\":"),
            delta(None, None, None, "1}"),
            delta(None, Some("b"), Some("g"), ""),
            json!({"function": {"name": "h", "arguments": {"z": 1}}, "index": 5}),
        ]);
        assert_eq!(
            got,
            [
                call("a", "f", "{\"x\":1}"),
                call("b", "g", "{}"),
                call("call_r0_2", "h", "{\"z\":1}"),
            ]
        );
    }
}

#[cfg(test)]
mod model_list_tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn read(list: Value) -> Vec<ModelInfo> {
        parse_models(list.to_string().as_bytes(), Listing::OpenAi).expect("a list")
    }

    fn close(price: Option<f64>, dollars_per_million: f64) -> bool {
        price.is_some_and(|p| (p * 1e6 - dollars_per_million).abs() < 1e-9)
    }

    /// Entries in the shapes the services answered with or document, with
    /// the prices from their own price pages.
    #[test]
    fn each_services_own_fields_are_read() {
        let xai = &read(json!({"data": [
            {"id": "grok", "context_length": 256000,
             "prompt_text_token_price": 12500, "completion_text_token_price": 25000},
            {"id": "grok-image", "image_price": 200000000}
        ]}));
        assert_eq!(xai.len(), 1);
        assert_eq!(xai[0].context_length, Some(256000));
        assert!(close(xai[0].prompt_price, 1.25) && close(xai[0].completion_price, 2.5));

        let together = &read(json!([
            {"id": "a/chat", "type": "chat", "context_length": 131072,
             "pricing": {"input": 0.88, "output": 0.88}},
            {"id": "a/image", "type": "image"}
        ]));
        assert_eq!(together.len(), 1);
        assert!(close(together[0].prompt_price, 0.88));

        let fireworks = &read(json!({"data": [
            {"id": "f/1", "supports_chat": true, "supports_tools": false},
            {"id": "f/2", "supports_chat": false}
        ]}));
        assert_eq!(fireworks.len(), 1);
        assert_eq!(fireworks[0].tools, Some(false));

        let deepinfra = &read(json!({"data": [
            {"id": "d/1", "metadata": {"context_length": 32768, "max_tokens": 16384,
             "pricing": {"input_tokens": 0.1, "output_tokens": 0.4}, "tags": ["chat"]}},
            {"id": "d/2", "metadata": {"tags": ["embed"]}},
            {"id": "d/3", "metadata": null}
        ]}));
        assert_eq!(deepinfra.len(), 2);
        assert_eq!(deepinfra[0].context_length, Some(32768));
        assert_eq!(deepinfra[0].max_output, Some(16384));
        assert!(close(deepinfra[0].completion_price, 0.4));
    }

    #[test]
    fn hugging_face_shows_the_dearest_of_the_services_that_answer() {
        let host = |status: &str, tools: bool, input: f64, context: u64| {
            json!({"status": status, "supports_tools": tools, "context_length": context,
                   "pricing": {"input": input, "output": 2.0 * input}})
        };
        let models = read(json!({"data": [
            {"id": "h/1", "providers": [
                host("live", true, 0.5, 64000), host("live", true, 0.7, 32000),
                host("error", false, 9.0, 1000)]},
            {"id": "h/2", "providers": [host("live", true, 0.0, 8000), host("live", false, 0.1, 8000)]},
            {"id": "h/3", "providers": [host("live", true, 0.0, 8000), {"status": "live"}]}
        ]}));
        assert!(close(models[0].prompt_price, 0.7) && close(models[0].completion_price, 1.4));
        assert_eq!(models[0].context_length, Some(32000));
        assert_eq!(models[0].tools, Some(true));
        // Whether tools work, or whether it is free, depends on who answers.
        assert_eq!(models[1].tools, None);
        assert!(!models[1].is_free());
        assert_eq!(models[2].prompt_price, None);
    }

    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            ".{0,6}".prop_map(Value::from),
        ];
        let name = prop::sample::select(vec![
            "id",
            "metadata",
            "pricing",
            "providers",
            "status",
            "tags",
            "type",
            "input",
            "output",
            "prompt",
            "supported_parameters",
            "context_length",
            "architecture",
        ]);
        leaf.prop_recursive(4, 40, 6, move |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                prop::collection::vec((name.clone(), inner), 0..6).prop_map(|fields| {
                    fields.into_iter().map(|(n, v)| (n.to_owned(), v)).collect()
                }),
            ]
        })
    }

    proptest! {
        #[test]
        fn odd_lists_never_panic(entries in prop::collection::vec(any_json(), 0..5)) {
            for listing in [Listing::OpenAi, Listing::OpenRouter, Listing::Vercel] {
                let models = parse_models(Value::from(entries.clone()).to_string().as_bytes(), listing);
                prop_assert!(models.unwrap().len() <= entries.len());
            }
        }
    }
}
