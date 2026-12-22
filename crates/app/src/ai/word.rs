//! Which page a saved chat belongs to, and small text helpers.

use ed_ui::Kind;

/// How the system prompts of each page begin, the older ones included, so
/// that chats saved by earlier versions still open on their page.
const OPENINGS: [(&str, Kind); 5] = [
    ("You help the user understand a PDF file", Kind::Pdf),
    ("You help the user work on a text document", Kind::Word),
    ("You answer questions about a document open", Kind::Word),
    (
        "You help the user work on a presentation",
        Kind::Presentation,
    ),
    (
        "You answer questions about a presentation open",
        Kind::Presentation,
    ),
];

/// The page a chat with this system prompt is about.
pub fn kind_of_prompt(prompt: &str) -> Kind {
    OPENINGS
        .iter()
        .find(|(opening, _)| prompt.starts_with(opening))
        .map_or(Kind::Excel, |(_, kind)| *kind)
}

/// 12,345
pub fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_name_their_page() {
        use ed_ai_tools::{
            PDF_SYSTEM_PROMPT, SLIDES_SYSTEM_PROMPT, SYSTEM_PROMPT, WORD_SYSTEM_PROMPT,
        };
        assert_eq!(kind_of_prompt(SYSTEM_PROMPT), Kind::Excel);
        assert_eq!(kind_of_prompt(WORD_SYSTEM_PROMPT), Kind::Word);
        assert_eq!(kind_of_prompt(SLIDES_SYSTEM_PROMPT), Kind::Presentation);
        assert_eq!(kind_of_prompt(PDF_SYSTEM_PROMPT), Kind::Pdf);
        // As version 0.0.1 saved them.
        assert_eq!(
            kind_of_prompt("You answer questions about a document open in an office editor. You"),
            Kind::Word
        );
        assert_eq!(
            kind_of_prompt("You answer questions about a presentation open in an office editor."),
            Kind::Presentation
        );
    }

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(40_000), "40,000");
        assert_eq!(group_digits(1_234_567), "1,234,567");
    }
}
