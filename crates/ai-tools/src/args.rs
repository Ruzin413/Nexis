//! Reading the arguments of a tool call. Models get small things wrong: a
//! list sent as text, one id where a list is expected, a number in quotes, a
//! name in another spelling. What is meant is clear from the tool's schema,
//! so [`repair`] puts such things right before the arguments are read. It
//! never chooses between two meanings: what stays unclear is refused, with
//! the fields the tool takes.

use ed_ai_client::ToolDefinition;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Deepest nesting looked at; the schemas here have five levels.
const MAX_DEPTH: usize = 12;

/// The name of a tool as it is offered: models also send `SetCells` or
/// `functions.set_cells`.
pub(crate) fn tool_name<'n>(name: &'n str, offered: &[&'n str]) -> &'n str {
    let last = name.rsplit(['.', ':', '/']).next().unwrap_or(name);
    let found = offered.iter().find(|o| plain(o) == plain(last));
    found.copied().unwrap_or(name)
}

/// A call from the model, with its arguments repaired.
pub(crate) struct Call<'n> {
    /// The name of a tool that is offered, or whatever was sent.
    pub name: &'n str,
    args: Value,
    schema: Value,
}

impl<'n> Call<'n> {
    pub fn read(
        name: &'n str,
        arguments: &str,
        offered: &[&'n str],
        definitions: Vec<ToolDefinition>,
    ) -> Result<Self, String> {
        let name = tool_name(name, offered);
        let mut all = definitions.into_iter();
        let schema = all
            .find(|d| d.function.name == name)
            .map(|d| d.function.parameters)
            .unwrap_or_default();
        let text = arguments.trim();
        let mut args = if text.is_empty() {
            json!({})
        } else {
            parse(text).map_err(|e| {
                let takes = takes(name, &schema);
                format!("The arguments for {name} were not valid JSON: {e}. {takes}")
            })?
        };
        if args.is_null() {
            args = json!({});
        }
        repair(&mut args, &schema, 0);
        Ok(Self { name, args, schema })
    }

    /// The arguments as the tool takes them, or what is wrong and what to
    /// send instead.
    pub fn args<T: DeserializeOwned>(self) -> Result<T, String> {
        serde_json::from_value(self.args).map_err(|e| {
            let takes = takes(self.name, &self.schema);
            format!("Bad arguments for {}: {e}. {takes}", self.name)
        })
    }

    /// The error for a tool that does not exist.
    pub fn unknown(&self, offered: &[&str]) -> String {
        format!(
            "There is no tool named '{}'. The tools are: {}.",
            self.name,
            offered.join(", ")
        )
    }
}

/// JSON, also when it stands in a Markdown code block or has closing
/// brackets too many.
fn parse(text: &str) -> Result<Value, serde_json::Error> {
    let error = match serde_json::from_str(text) {
        Ok(value) => return Ok(value),
        Err(e) => e,
    };
    let inner = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|t| t.strip_suffix("```"))
        .unwrap_or(text);
    let mut values = serde_json::Deserializer::from_str(inner).into_iter::<Value>();
    if let Some(Ok(value)) = values.next()
        && value.is_object()
    {
        let rest = inner.get(values.byte_offset()..).unwrap_or("x");
        if rest.chars().all(|c| c.is_whitespace() || "}]".contains(c)) {
            return Ok(value);
        }
    }
    Err(error)
}

/// A name without what models change about it: case, `_`, `-` and spaces.
pub(crate) fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| !matches!(c, '_' | '-' | ' '));
    letters.flat_map(char::to_lowercase).collect()
}

fn accepts(schema: &Value, kind: &str) -> bool {
    match &schema["type"] {
        Value::String(t) => t == kind,
        Value::Array(all) => all.iter().any(|t| t == kind),
        _ => false,
    }
}

/// Changes `value` to the one thing it can mean under `schema`; leaves it
/// alone when that is not certain.
fn repair(value: &mut Value, schema: &Value, depth: usize) {
    // A schema of several types takes the value as it is: a cell may hold
    // the text "12".
    if depth > MAX_DEPTH || !schema["type"].is_string() {
        return;
    }
    if (accepts(schema, "object") || accepts(schema, "array"))
        && let Value::String(text) = value
        && text.trim_start().starts_with(['{', '['])
        && let Ok(inner @ (Value::Object(_) | Value::Array(_))) = parse(text.trim())
    {
        *value = inner;
    }
    if accepts(schema, "array") {
        if value.is_null() {
            return;
        }
        let item = &schema["items"];
        if !value.is_array() {
            *value = Value::Array(vec![value.take()]);
        }
        // Whether ["a", "b"] is one row or two of one cell is not clear.
        let flat = |a: &Vec<Value>| a.len() > 1 && !a.iter().any(|v| v.is_array() || is_list(v));
        if accepts(item, "array") && value.as_array().is_some_and(flat) {
            return;
        }
        for v in value.as_array_mut().into_iter().flatten() {
            repair(v, item, depth + 1);
        }
        return;
    }
    if let Value::Array(list) = value
        && let [_] = list.as_slice()
        && let Some(only) = list.pop()
    {
        *value = only;
    }
    if accepts(schema, "object") {
        if let Value::Object(map) = value {
            repair_fields(map, schema, depth);
        }
    } else if accepts(schema, "integer") || accepts(schema, "number") {
        let number = match &*value {
            Value::String(t) => t.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            Value::Number(n) if !n.is_u64() && !n.is_i64() => n.as_f64(),
            _ => None,
        };
        if let Some(n) = number {
            let whole = n.fract() == 0.0 && n.abs() < 9e15;
            *value = if whole { json!(n as i64) } else { json!(n) };
        }
    } else if accepts(schema, "boolean") {
        if let Value::String(t) = &*value {
            match t.trim().to_ascii_lowercase().as_str() {
                "true" => *value = json!(true),
                "false" => *value = json!(false),
                _ => {}
            }
        }
    } else if accepts(schema, "string") {
        if let Value::Number(n) = &*value {
            *value = json!(n.to_string());
        }
        if let (Value::String(t), Some(options)) = (&*value, schema["enum"].as_array()) {
            let wanted = plain(t.trim());
            let mut same = options
                .iter()
                .filter(|o| o.as_str().is_some_and(|o| plain(o) == wanted));
            if let (Some(option), None) = (same.next(), same.next()) {
                *value = option.clone();
            }
        }
    }
}

/// Text that holds a JSON list.
fn is_list(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|t| t.trim_start().starts_with('[') && t.trim_end().ends_with(']'))
}

fn repair_fields(map: &mut Map<String, Value>, schema: &Value, depth: usize) {
    let Some(fields) = schema["properties"].as_object() else {
        return;
    };
    let required = |name: &str| {
        let all = schema["required"].as_array();
        all.is_some_and(|r| r.iter().any(|x| x == name))
    };
    // null stands for a field left out.
    map.retain(|name, v| !v.is_null() || required(name));
    // Names in another spelling, or in the singular or plural.
    let unknown: Vec<String> = map
        .keys()
        .filter(|k| !fields.contains_key(*k))
        .cloned()
        .collect();
    for name in unknown {
        let wanted = plain(&name);
        let near = |f: &&String| {
            let f = plain(f);
            f == wanted
                || f.strip_suffix('s') == Some(&wanted)
                || wanted.strip_suffix('s') == Some(&f)
        };
        let mut free = fields.keys().filter(|f| !map.contains_key(*f)).filter(near);
        if let (Some(field), None) = (free.next(), free.next())
            && let Some(v) = map.remove(&name)
        {
            map.insert(field.clone(), v);
        }
    }
    lift(map, schema, depth);
    for (name, v) in map.iter_mut() {
        if let Some(field) = fields.get(name) {
            repair(v, field, depth + 1);
        }
    }
}

/// One change sent without the list of changes it belongs in: its fields
/// become the only item of the one list the tool needs.
fn lift(map: &mut Map<String, Value>, schema: &Value, depth: usize) {
    let fields = &schema["properties"];
    let mut needed = schema["required"].as_array().into_iter().flatten();
    let (Some(Value::String(list)), None) = (needed.next(), needed.next()) else {
        return;
    };
    let item = &fields[list]["items"];
    if depth > 0 || map.contains_key(list) || !accepts(item, "object") {
        return;
    }
    let own = map.iter().filter(|(k, _)| fields[k.as_str()].is_null());
    let mut one: Map<String, Value> = own.map(|(k, v)| (k.clone(), v.clone())).collect();
    let taken: Vec<String> = one.keys().cloned().collect();
    repair_fields(&mut one, item, depth + 1);
    let fits = one.keys().all(|k| !item["properties"][k].is_null());
    if fits && !one.is_empty() {
        map.retain(|k, _| !taken.contains(k));
        map.insert(list.clone(), json!([one]));
    }
}

/// The fields of a tool in one line, for a model whose call was refused.
fn takes(name: &str, schema: &Value) -> String {
    if schema.is_null() {
        return String::new();
    }
    format!("{name} takes {}.", shape(schema, 0))
}

fn shape(schema: &Value, depth: usize) -> String {
    if depth > 4 {
        return "a value".into();
    }
    if let Some(options) = schema["enum"].as_array() {
        let all: Vec<String> = options.iter().map(Value::to_string).collect();
        return all.join(" or ");
    }
    if let Some(types) = schema["type"].as_array() {
        let all: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
        return all.join(" or ");
    }
    match schema["type"].as_str() {
        Some("array") => format!("[{}, ...]", shape(&schema["items"], depth + 1)),
        Some("object") => {
            let required = schema["required"].as_array();
            let Some(fields) = schema["properties"].as_object().filter(|f| !f.is_empty()) else {
                return "no fields: {}".into();
            };
            let fields = fields.iter().map(|(name, s)| {
                let needed = required.is_some_and(|r| r.iter().any(|x| x == name));
                let optional = if needed { "" } else { " (optional)" };
                format!("\"{name}\": {}{optional}", shape(s, depth + 1))
            });
            format!("{{{}}}", fields.collect::<Vec<_>>().join(", "))
        }
        Some("boolean") => "true or false".into(),
        Some(other) => other.into(),
        None => "a value".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Vec<ToolDefinition> {
        vec![ToolDefinition::function(
            "change",
            "",
            json!({
                "type": "object",
                "properties": {
                    "blocks": {"type": "array", "items": {"type": "integer"}},
                    "number_format": {"type": "string"},
                    "align": {"type": "string", "enum": ["left", "center"]},
                    "bold": {"type": "boolean"},
                    "size": {"type": "number"},
                    "row": {"type": "integer"},
                    "rows": {"type": "array", "items": {"type": "array", "items": {"type": ["string", "number", "null"]}}},
                    "list": {"type": "array", "items": {
                        "type": "object",
                        "properties": {"text": {"type": "string"}, "level": {"type": "integer"}},
                        "required": ["text"],
                    }},
                },
                "required": ["blocks"],
            }),
        )]
    }

    fn read(arguments: &str) -> Result<Call<'static>, String> {
        Call::read("change", arguments, &["change"], tool())
    }

    fn fixed(arguments: &str) -> Value {
        read(arguments).unwrap().args
    }

    #[test]
    fn what_is_clear_is_put_right() {
        for (sent, meant) in [
            (r#"{"blocks": 5}"#, json!({"blocks": [5]})),
            (r#"{"blocks": "[5, 6]"}"#, json!({"blocks": [5, 6]})),
            (r#"{"blocks": ["5", 6.0]}"#, json!({"blocks": [5, 6]})),
            (r#"{"block": "7"}"#, json!({"blocks": [7]})),
            (r#""{\"blocks\": [5]}""#, json!({"blocks": [5]})),
            ("```json\n{\"blocks\": [5]}\n```", json!({"blocks": [5]})),
            (r#"{"blocks": [5]}}"#, json!({"blocks": [5]})),
            (
                r#"{"bold": "True", "size": "11.5"}"#,
                json!({"bold": true, "size": 11.5}),
            ),
            (r#"{"align": " Center"}"#, json!({"align": "center"})),
            (
                r#"{"numberFormat": "0%", "bold": null}"#,
                json!({"number_format": "0%"}),
            ),
            (
                r#"{"list": {"text": 2026, "level": "1"}}"#,
                json!({"list": [{"text": "2026", "level": 1}]}),
            ),
            (
                r#"{"list": "[{\"text\": \"a\"}]"}"#,
                json!({"list": [{"text": "a"}]}),
            ),
            (r#"{"row": [3]}"#, json!({"row": 3})),
            // The cells stay as they are.
            (
                r#"{"rows": [["12", 3, null]]}"#,
                json!({"rows": [["12", 3, null]]}),
            ),
            (r#"{"rows": "[[1], [2]]"}"#, json!({"rows": [[1], [2]]})),
            (r#"{"rows": 7}"#, json!({"rows": [[7]]})),
            (
                r#"{"rows": [["[1]", "{}"]]}"#,
                json!({"rows": [["[1]", "{}"]]}),
            ),
            ("null", json!({})),
            ("", json!({})),
        ] {
            assert_eq!(fixed(sent), meant, "{sent}");
        }
    }

    #[test]
    fn what_is_unclear_stays_as_it_was() {
        for sent in [
            json!({"row": [3, 4]}),
            json!({"row": "3 to 4"}),
            json!({"bold": "yes"}),
            json!({"align": "middle"}),
            json!({"colour": "red"}),
            // One row of two cells, or two rows of one?
            json!({"rows": [1, 2]}),
            // Both spellings were given.
            json!({"block": 5, "blocks": [6]}),
        ] {
            assert_eq!(fixed(&sent.to_string()), sent);
        }
        assert!(read("{\"blocks\": [5").is_err());
        assert!(read("{\"blocks\": [5]} and more").is_err());
    }

    #[test]
    fn a_refusal_says_what_to_send() {
        #[derive(serde::Deserialize, Debug)]
        #[allow(dead_code)]
        struct Args {
            blocks: Vec<u64>,
        }
        let e = read("{}").unwrap().args::<Args>().unwrap_err();
        assert!(e.contains("missing field `blocks`"), "{e}");
        assert!(e.contains("\"blocks\": [integer, ...], "), "{e}");
        assert!(
            e.contains("\"align\": \"left\" or \"center\" (optional)"),
            "{e}"
        );
    }

    #[test]
    fn one_change_alone_goes_into_the_list() {
        let schema = json!({
            "type": "object",
            "properties": {
                "changes": {"type": "array", "items": {
                    "type": "object",
                    "properties": {"block": {"type": "integer"}, "text": {"type": "string"}},
                    "required": ["block", "text"],
                }},
                "after": {"type": "integer"},
            },
            "required": ["changes"],
        });
        let tool = || vec![ToolDefinition::function("edit", "", schema.clone())];
        let fixed = |sent: Value| {
            let call = Call::read("edit", &sent.to_string(), &["edit"], tool());
            call.unwrap().args
        };
        assert_eq!(
            fixed(json!({"Block": "5", "text": "a", "after": 2})),
            json!({"changes": [{"block": 5, "text": "a"}], "after": 2})
        );
        // The error then names the field that is missing.
        assert_eq!(
            fixed(json!({"block": 5})),
            json!({"changes": [{"block": 5}]})
        );
        let unclear = json!({"block": 5, "text": "a", "x": 1});
        assert_eq!(fixed(unclear.clone()), unclear);
    }

    #[test]
    fn names_of_tools_in_other_spellings() {
        let offered = ["set_cells", "find"];
        assert_eq!(tool_name("SetCells", &offered), "set_cells");
        assert_eq!(tool_name("functions.find", &offered), "find");
        assert_eq!(tool_name("nothing", &offered), "nothing");
    }
}
