//! The OpenAI chat completions format: request bodies, streamed chunks and
//! model lists. Most services speak it.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::{ApiError, Event, ModelInfo, Round, Stream, map_api_error};
use crate::config::Config;
use crate::error::Error;
use crate::provider::{Listing, StreamUsage};

/// Most entries read from one model list.
pub(crate) const MAX_MODELS: usize = 5000;
use crate::types::{FunctionCall, Message, ToolCall, ToolDefinition, Usage};

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: &'a [Message],
    #[serde(skip_serializing_if = "<[ToolDefinition]>::is_empty")]
    tools: &'a [ToolDefinition],
    stream: bool,
    /// OpenRouter's routing options; sent only where the service has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<ProviderRouting>,
    /// Sent only to services that document it.
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
}

#[derive(Serialize)]
struct ProviderRouting {
    require_parameters: bool,
    data_collection: &'static str,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

pub(crate) fn request_body(
    config: &Config,
    messages: &[Message],
    tools: &[ToolDefinition],
) -> Result<String, Error> {
    let provider = &config.provider;
    let request = ChatRequest {
        model: config.model.trim(),
        messages,
        tools,
        stream: true,
        provider: provider.privacy_routing.then_some(ProviderRouting {
            require_parameters: true,
            data_collection: if config.deny_data_collection {
                "deny"
            } else {
                "allow"
            },
        }),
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

pub(crate) struct RoundState {
    round: u32,
    text: String,
    tool_calls: ToolCalls,
    usage: Usage,
    saw_event: bool,
    done: bool,
    finish_reason: Option<String>,
}

impl RoundState {
    pub(crate) fn new(round: u32) -> Self {
        Self {
            round,
            text: String::new(),
            tool_calls: ToolCalls::default(),
            usage: Usage::default(),
            saw_event: false,
            done: false,
            finish_reason: None,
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
        if let Some(content) = delta.content
            && !content.is_empty()
        {
            self.text.push_str(&content);
            on_event(Event::Text(content));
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
        self.chunk(chunk, key, on_event)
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
            tool_calls: self.tool_calls.finish(self.round),
            usage: self.usage,
        }
    }
}
/// Reads a model list. Entries without an id are skipped, and every other
/// field may be missing. Models the list says cannot chat or use tools are
/// left out.
pub(crate) fn parse_models(body: &[u8], listing: Listing) -> Result<Vec<ModelInfo>, Error> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse {
        message: "The server sent a model list that could not be read.".to_owned(),
    })?;
    let entries =
        value
            .get("data")
            .and_then(Value::as_array)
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
    let text = |name: &str| {
        entry
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let number = |name: &str| entry.get(name).and_then(Value::as_u64);
    let id = text("id")?;
    let capabilities = entry.get("capabilities");
    let capability = |name: &str| {
        capabilities
            .and_then(|c| c.get(name))
            .and_then(Value::as_bool)
    };
    // Mistral lists embedding and moderation models too.
    if capability("completion_chat") == Some(false) {
        return None;
    }
    let tools = match entry.get("supported_parameters").and_then(Value::as_array) {
        Some(parameters) => Some(parameters.iter().any(|p| p.as_str() == Some("tools"))),
        None if listing == Listing::OpenRouter => Some(true),
        None => capability("function_calling"),
    };
    if tools == Some(false) {
        return None;
    }
    let pricing = entry.get("pricing");
    Some(ModelInfo {
        name: text("name")
            .or_else(|| text("display_name"))
            .unwrap_or_else(|| id.clone()),
        context_length: number("context_length")
            .or_else(|| number("context_window"))
            .or_else(|| number("max_context_length"))
            .or_else(|| number("max_input_tokens")),
        prompt_price: price(pricing.and_then(|p| p.get("prompt"))),
        completion_price: price(pricing.and_then(|p| p.get("completion"))),
        tools,
        max_output: number("max_tokens"),
        id,
    })
}

/// OpenRouter sends prices as decimal strings, in dollars per token.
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
