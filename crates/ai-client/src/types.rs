//! Chat message, tool and usage types in the Chat Completions wire format.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Pictures a tool shows with its answer, encoded. They count for the
    /// run they are made in and are not kept.
    #[serde(skip)]
    pub pictures: Vec<std::sync::Arc<[u8]>>,
    /// The model's thinking as the service sent it. [`crate::run`] sends it
    /// back unchanged where the service asks for it, and nowhere else.
    #[serde(flatten)]
    pub thinking: Thinking,
    /// The parts of an answer in which Anthropic searched the web. They go
    /// back as they came while the same question is answered, and are not
    /// kept.
    #[serde(skip)]
    pub parts: Vec<serde_json::Value>,
}

/// Thinking that belongs to an assistant message, under the names services
/// use for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Thinking {
    /// OpenRouter's blocks, in the order they came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_details: Vec<serde_json::Value>,
    /// OpenRouter's plain text, for models that send no blocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// DeepSeek's name for the plain text, which others took over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    /// The address of the service it came from.
    #[serde(skip)]
    pub from: String,
}

impl Thinking {
    pub fn is_empty(&self) -> bool {
        self.reasoning_details.is_empty()
            && self.reasoning.is_none()
            && self.reasoning_content.is_none()
    }

    /// Drops what a new request to `service` must not carry: thinking from
    /// another service, and OpenRouter's, which belongs to one round of tool
    /// calls. DeepSeek refuses a conversation without its own.
    pub(crate) fn for_new_request(&mut self, service: &str) {
        self.reasoning_details = Vec::new();
        self.reasoning = None;
        if self.from != service {
            self.reasoning_content = None;
        }
    }
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Self::text(Role::System, content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::text(Role::User, content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::text(Role::Assistant, content)
    }

    pub fn assistant_with_tool_calls(content: Option<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: Role::Assistant,
            content,
            tool_calls,
            tool_call_id: None,
            pictures: Vec::new(),
            thinking: Thinking::default(),
            parts: Vec::new(),
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            pictures: Vec::new(),
            thinking: Thinking::default(),
            parts: Vec::new(),
        }
    }

    fn text(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: Some(content.into()),
            tool_calls: Vec::new(),
            tool_call_id: None,
            pictures: Vec::new(),
            thinking: Thinking::default(),
            parts: Vec::new(),
        }
    }
}

fn function_kind() -> String {
    "function".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_kind")]
    pub kind: String,
    pub function: FunctionCall,
}

impl ToolCall {
    /// A list of calls as JSON, as stored with a chat message.
    pub fn list_to_json(calls: &[ToolCall]) -> serde_json::Value {
        serde_json::to_value(calls).unwrap_or_default()
    }

    /// Reads a list written by [`ToolCall::list_to_json`]. `None` if it is
    /// not one.
    pub fn list_from_json(value: &serde_json::Value) -> Option<Vec<ToolCall>> {
        Vec::<ToolCall>::deserialize(value).ok()
    }

    pub fn function(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: function_kind(),
            function: FunctionCall {
                name: name.into(),
                arguments: arguments.into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    #[serde(rename = "type", default = "function_kind")]
    pub kind: String,
    pub function: FunctionDefinition,
}

impl ToolDefinition {
    pub fn function(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: serde_json::Value,
    ) -> Self {
        Self {
            kind: function_kind(),
            function: FunctionDefinition {
                name: name.into(),
                description: description.into(),
                parameters,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// Token usage and cost reported for one response or a whole run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    /// Cost in US dollars, as reported in `usage.cost`; 0 when not reported.
    pub cost: f64,
    /// The service reported a cost. Most report tokens only.
    pub cost_reported: bool,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
        self.cost += other.cost;
        self.cost_reported |= other.cost_reported;
    }
}

/// Runs the tool calls the model asks for. Return the result as text (usually JSON);
/// an `Err` is sent back to the model as a tool error rather than ending the run.
pub trait ToolExecutor {
    fn execute(&mut self, call: &ToolCall) -> Result<String, String>;

    /// Tools to offer from now on besides those there are, asked for after
    /// every round of calls.
    fn more_tools(&mut self) -> Vec<ToolDefinition> {
        Vec::new()
    }

    /// Pictures that go with the answer just given.
    fn pictures(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

impl<F> ToolExecutor for F
where
    F: FnMut(&ToolCall) -> Result<String, String>,
{
    fn execute(&mut self, call: &ToolCall) -> Result<String, String> {
        self(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_call_lists_round_trip_through_json() {
        let calls = vec![
            ToolCall::function("c1", "read_range", r#"{"range":"A1:B2"}"#),
            ToolCall::function("c2", "set_cells", "{}"),
        ];
        let json = ToolCall::list_to_json(&calls);
        assert_eq!(
            json,
            serde_json::json!([
                {"id": "c1", "type": "function", "function": {"name": "read_range", "arguments": "{\"range\":\"A1:B2\"}"}},
                {"id": "c2", "type": "function", "function": {"name": "set_cells", "arguments": "{}"}},
            ])
        );
        assert_eq!(ToolCall::list_from_json(&json), Some(calls));
        assert_eq!(
            ToolCall::list_from_json(&serde_json::json!({"id": 1})),
            None
        );
    }
}
