//! Which text is Nepali: Word takes the font, size, bold and italic of a run
//! from the properties for complex scripts only where the run is marked as
//! such, and else shows its letters in a font of its own choice. Text is
//! marked when it comes into a document, never when it is only opened.

use super::{CharFormat, RichText};

/// The language of new Nepali text, for proofing.
pub const NEPALI: &str = "ne-NP";

pub fn is_devanagari(c: char) -> bool {
    matches!(c, '\u{0900}'..='\u{097F}' | '\u{A8E0}'..='\u{A8FF}' | '\u{1CD0}'..='\u{1CFF}')
}

/// Characters that take the complex-script properties in text without a mark,
/// as Office gives them to Devanagari. Spaces, digits and signs do not, not
/// even between two such words; what joins letters goes with what precedes it.
pub fn is_complex(c: char, previous: bool) -> bool {
    is_devanagari(c) || previous && matches!(c, '\u{300}'..='\u{36F}' | '\u{200C}' | '\u{200D}')
}

/// Whether a letter is complex script. Spaces, digits and signs go with what
/// precedes them, as Word has it: `None`.
fn kind(c: char) -> Option<bool> {
    if is_devanagari(c) {
        Some(true)
    } else {
        c.is_alphabetic().then_some(false)
    }
}

/// Marks a format as that of Nepali text, or takes the mark away.
pub fn mark(format: &mut CharFormat, complex: bool) {
    if complex {
        format.complex = Some(true);
        format.language_cs.get_or_insert_with(|| NEPALI.into());
    } else if format.complex == Some(true) {
        format.complex = None;
        if format.language_cs.as_deref() == Some(NEPALI) {
            format.language_cs = None;
        }
    }
}

/// Cuts new text where its script changes, and marks the Nepali pieces: with
/// the spaces, digits and signs in them, a sentence is one piece. What has a
/// mark keeps it. `before` says whether the text goes on in Nepali text.
pub fn mark_scripts(text: &mut RichText, before: bool) {
    // Most text has none.
    if !before && !text.text.chars().any(is_devanagari) {
        return;
    }
    let mut out = RichText::default();
    let mut complex = before;
    let mut at = 0;
    for span in &text.spans {
        let own = &text.text[at..at + span.len];
        at += span.len;
        if let Some(known) = span.format.complex {
            complex = known;
            out.push_str(own, span.format.clone());
            continue;
        }
        let mut put = |piece: &str, complex: bool| {
            if !piece.is_empty() {
                let mut format = span.format.clone();
                mark(&mut format, complex);
                out.push_str(piece, format);
            }
        };
        let mut from = 0;
        for (i, c) in own.char_indices() {
            let next = kind(c).unwrap_or(complex);
            if next != complex {
                put(&own[from..i], complex);
                from = i;
                complex = next;
            }
        }
        put(&own[from..], complex);
    }
    out.objects = std::mem::take(&mut text.objects);
    out.normalize();
    *text = out;
}

/// Text put in at a place of a paragraph, in the format of what is there.
pub fn plain(piece: &str, format: &CharFormat, goes_on: Option<bool>) -> RichText {
    let mut format = format.clone();
    mark(&mut format, false);
    let Some(before) = goes_on else {
        // The rest of a word without a mark has none either.
        let end = piece.find(|c: char| !is_devanagari(c));
        let (word, rest) = piece.split_at(end.unwrap_or(piece.len()));
        let mut out = RichText::plain(word, format.clone());
        if !rest.is_empty() {
            out.append(plain(rest, &format, Some(false)));
        }
        return out;
    };
    let mut out = RichText::plain(piece, format);
    mark_scripts(&mut out, before);
    out
}

/// Whether text put in at `offset` of a paragraph goes on in Nepali text:
/// `None` inside a word that has no mark, as in many files, for a word is not
/// to be cut in two.
pub fn goes_on(text: &RichText, offset: usize) -> Option<bool> {
    let (before, after) = text.text.split_at_checked(offset)?;
    let has_mark = |at: usize| {
        let format = text.format_at(at);
        format.is_some_and(|format| format.complex == Some(true))
    };
    let last = before.char_indices().next_back();
    let is_bare = |at: usize, c: char| is_devanagari(c) && !has_mark(at);
    let is_inside = last.is_some_and(|(at, c)| is_bare(at, c))
        || last.is_none_or(|(_, c)| !c.is_alphabetic())
            && after.chars().next().is_some_and(|c| is_bare(offset, c));
    if is_inside {
        return None;
    }
    Some(last.is_some_and(|(at, _)| has_mark(at)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str, before: bool) -> Vec<(String, bool)> {
        let mut text = RichText::plain(text, CharFormat::default());
        mark_scripts(&mut text, before);
        text.check().unwrap();
        let mut at = 0;
        let spans = text.spans.iter().map(|span| {
            at += span.len;
            let own = text.text[at - span.len..at].to_owned();
            (own, span.format.complex == Some(true))
        });
        spans.collect()
    }

    #[test]
    fn text_is_cut_where_word_cuts_it() {
        let own = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
            list.iter()
                .map(|(text, mark)| (text.to_string(), *mark))
                .collect()
        };
        // As real Word saved what was typed into it.
        assert_eq!(
            pieces("Class 8 का १२ students and 5 शिक्षक (teachers) गए।", false),
            own(&[
                ("Class 8 ", false),
                ("का १२ ", true),
                ("students and 5 ", false),
                ("शिक्षक (", true),
                ("teachers) ", false),
                ("गए।", true),
            ])
        );
        // A sentence is one piece.
        let whole = "नेपाल सरकारको सूचना। १२ जना विद्यार्थी, (कक्षा ८) \"राम\" र सीता – काठमाडौँ।";
        assert_eq!(pieces(whole, false), own(&[(whole, true)]));
        assert_eq!(pieces("2026, only English.", false).len(), 1);
        // What goes on in Nepali text.
        assert_eq!(pieces(" 12", true), own(&[(" 12", true)]));
        assert_eq!(pieces("abc", true), own(&[("abc", false)]));
    }

    #[test]
    fn a_mark_has_its_language_and_both_go() {
        let mut format = CharFormat::default();
        mark(&mut format, true);
        assert_eq!(format.language_cs.as_deref(), Some("ne-NP"));
        mark(&mut format, false);
        assert_eq!(format, CharFormat::default());
        // Hindi stays Hindi.
        format.language_cs = Some("hi-IN".into());
        mark(&mut format, true);
        assert_eq!(format.language_cs.as_deref(), Some("hi-IN"));
    }

    #[test]
    fn words_without_a_mark_are_not_cut() {
        let bare = RichText::plain("नेपाल xy", CharFormat::default());
        let end = "नेपाल".len();
        assert_eq!(goes_on(&bare, end), None);
        assert_eq!(goes_on(&bare, 0), None);
        assert_eq!(goes_on(&bare, end + 1), Some(false));
        let mut marked = bare.clone();
        mark_scripts(&mut marked, false);
        assert_eq!(goes_on(&marked, end), Some(true));
        assert_eq!(goes_on(&marked, end + 1), Some(true));
        assert_eq!(goes_on(&marked, marked.len()), Some(false));
    }
}
