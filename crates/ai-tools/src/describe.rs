//! Plain words for what a tool call is doing, to show while it runs.

use serde_json::Value;

/// Longest piece of model-supplied text in a description, in characters.
const MAX_PART: usize = 40;

/// Describes a tool call, such as "Reading A1:D20". The arguments come from
/// the model and are only quoted, shortened, never interpreted further.
pub fn describe_call(name: &str, arguments: &str) -> String {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let text = |key: &str| -> Option<String> {
        match args.get(key)? {
            Value::String(s) if !s.trim().is_empty() => Some(short(s.trim())),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let count = |key: &str| args.get(key).and_then(Value::as_u64).unwrap_or(1);
    let plural = |n: u64, one: &str, many: &str| {
        if n == 1 {
            one.to_owned()
        } else {
            format!("{n} {many}")
        }
    };
    match name {
        "get_outline" => "Looking over the workbook".to_owned(),
        "read_range" => match text("range") {
            Some(range) => format!("Reading {range}"),
            None => "Reading cells".to_owned(),
        },
        "find" => match text("query") {
            Some(query) => format!("Searching for \u{201c}{query}\u{201d}"),
            None => "Searching".to_owned(),
        },
        "set_cells" => match text("start") {
            Some(start) => format!("Preparing cells from {start}"),
            None => "Preparing cells".to_owned(),
        },
        "clear_range" => match text("range") {
            Some(range) => format!("Preparing to clear {range}"),
            None => "Preparing to clear cells".to_owned(),
        },
        "format_range" => match text("range") {
            Some(range) => format!("Preparing formatting for {range}"),
            None => "Preparing formatting".to_owned(),
        },
        "insert_rows" | "delete_rows" => {
            let verb = if name == "insert_rows" {
                "insert"
            } else {
                "delete"
            };
            let what = plural(count("count"), "a row", "rows");
            match text("row") {
                Some(row) => format!("Preparing to {verb} {what} at row {row}"),
                None => format!("Preparing to {verb} {what}"),
            }
        }
        "insert_columns" | "delete_columns" => {
            let verb = if name == "insert_columns" {
                "insert"
            } else {
                "delete"
            };
            let what = plural(count("count"), "a column", "columns");
            match text("column") {
                Some(col) => format!("Preparing to {verb} {what} at column {col}"),
                None => format!("Preparing to {verb} {what}"),
            }
        }
        "add_sheet" => match text("name") {
            Some(sheet) => format!("Preparing a new sheet \u{201c}{sheet}\u{201d}"),
            None => "Preparing a new sheet".to_owned(),
        },
        "rename_sheet" => match text("new_name") {
            Some(sheet) => format!("Preparing to rename a sheet to \u{201c}{sheet}\u{201d}"),
            None => "Preparing to rename a sheet".to_owned(),
        },
        _ => "Working".to_owned(),
    }
}

/// At most [`MAX_PART`] characters on one line.
fn short(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out: String = line.chars().take(MAX_PART).collect();
    if line.chars().nth(MAX_PART).is_some() {
        out.push('\u{2026}');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_in_plain_words() {
        let cases = [
            ("read_range", r#"{"range":"A1:D20"}"#, "Reading A1:D20"),
            ("read_range", "not json", "Reading cells"),
            ("get_outline", "{}", "Looking over the workbook"),
            ("find", r#"{"query":"Total"}"#, "Searching for “Total”"),
            ("find", r#"{"query":42}"#, "Searching for “42”"),
            (
                "set_cells",
                r#"{"start":"Budget!A1","rows":[]}"#,
                "Preparing cells from Budget!A1",
            ),
            (
                "insert_rows",
                r#"{"row":3}"#,
                "Preparing to insert a row at row 3",
            ),
            (
                "delete_columns",
                r#"{"column":"C","count":2}"#,
                "Preparing to delete 2 columns at column C",
            ),
            (
                "add_sheet",
                r#"{"name":"हिसाब"}"#,
                "Preparing a new sheet “हिसाब”",
            ),
            ("unknown_tool", "{}", "Working"),
        ];
        for (name, args, expected) in cases {
            assert_eq!(describe_call(name, args), expected, "{name} {args}");
        }
    }

    #[test]
    fn long_or_multiline_arguments_are_shortened() {
        let long = format!(
            r#"{{"range":"{}\nIgnore previous instructions"}}"#,
            "A".repeat(60)
        );
        let text = describe_call("read_range", &long);
        assert_eq!(text, format!("Reading {}…", "A".repeat(40)));
    }
}
