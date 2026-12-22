//! Changing text without losing the formatting of what stays: a comparison
//! word by word, and the format new words take.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use ed_model::doc::{CharFormat, OBJECT, RichText, allowed_char};

/// Largest comparison table, in entries; beyond it the differing middle is
/// replaced whole.
const MAX_TABLE: usize = 1_000_000;

/// Longest text one paragraph takes from a tool call, in characters.
pub(crate) const MAX_PARAGRAPH_CHARS: usize = 20_000;

/// Characters of a changed text that its tool result shows, so that the model
/// sees its own mistakes.
pub(crate) const SHOWN_CHARS: usize = 400;

/// Replaces `range` of the old text (bytes) with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
}

/// Runs of spaces and runs of anything else, with their positions.
fn tokens(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut last_space = None;
    for (i, c) in text.char_indices() {
        let space = c.is_whitespace();
        let end = i + c.len_utf8();
        match out.last_mut() {
            Some(t) if last_space == Some(space) => t.end = end,
            _ => out.push(i..end),
        }
        last_space = Some(space);
    }
    out
}

/// The word-level edits that turn `old` into `new`, in order and apart.
pub fn diff_words(old: &str, new: &str) -> Vec<TextEdit> {
    let (a, b) = (tokens(old), tokens(new));
    let same = |i: usize, j: usize| old[a[i].clone()] == new[b[j].clone()];
    let mut start = 0;
    while start < a.len() && start < b.len() && same(start, start) {
        start += 1;
    }
    let (mut ea, mut eb) = (a.len(), b.len());
    while ea > start && eb > start && same(ea - 1, eb - 1) {
        ea -= 1;
        eb -= 1;
    }
    let (n, m) = (ea - start, eb - start);
    let at = |tokens: &[Range<usize>], i: usize, len: usize| tokens.get(i).map_or(len, |t| t.start);
    if n == 0 && m == 0 {
        return Vec::new();
    }
    let whole = |i0: usize, i1: usize, j0: usize, j1: usize| TextEdit {
        range: at(&a, i0, old.len())..at(&a, i1, old.len()),
        text: new[at(&b, j0, new.len())..at(&b, j1, new.len())].to_owned(),
    };
    if n == 0 || m == 0 || (n + 1).saturating_mul(m + 1) > MAX_TABLE {
        return vec![whole(start, ea, start, eb)];
    }
    // Longest common subsequence from each pair of positions to the end.
    let w = m + 1;
    let mut table = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i * w + j] = if same(start + i, start + j) {
                table[(i + 1) * w + j + 1] + 1
            } else {
                table[(i + 1) * w + j].max(table[i * w + j + 1])
            };
        }
    }
    let mut edits = Vec::new();
    // Only spaces are left of the old text, and it has another number of
    // words: which new word stands for which old one is not known.
    let mut rewritten = n != m;
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let (i0, j0) = (i, j);
        while i < n || j < m {
            if i < n && j < m && same(start + i, start + j) {
                break;
            }
            if j == m || (i < n && table[(i + 1) * w + j] >= table[i * w + j + 1]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        if (i0, j0) != (i, j) {
            edits.push(whole(start + i0, start + i, start + j0, start + j));
        }
        while i < n && j < m && same(start + i, start + j) {
            rewritten &= old[a[start + i].clone()].trim().is_empty();
            i += 1;
            j += 1;
        }
    }
    if rewritten && edits.len() > 1 {
        return vec![whole(start, ea, start, eb)];
    }
    edits
}

/// The edits that make `old` read `new`, leaving every object in place.
/// Both must hold the same number of [`OBJECT`]s.
pub(crate) fn rewrite(old: &str, new: &str) -> Result<Vec<TextEdit>, String> {
    let count = |t: &str| t.chars().filter(|c| *c == OBJECT).count();
    let (had, has) = (count(old), count(new));
    if had != has {
        return Err(if had == 0 {
            "The new text holds the character U+FFFC, which stands for a picture or other object. Leave it out.".to_owned()
        } else {
            format!(
                "This text holds {had} picture or other object, shown as the character U+FFFC (\u{FFFC}), and the new text holds {has}. Keep each one in its place, or use find to change only some words."
            )
        });
    }
    let mut edits = Vec::new();
    let mut at = 0;
    for (a, b) in old.split(OBJECT).zip(new.split(OBJECT)) {
        for e in diff_words(a, b) {
            edits.push(TextEdit {
                range: at + e.range.start..at + e.range.end,
                text: e.text,
            });
        }
        at += a.len() + OBJECT.len_utf8();
    }
    Ok(edits)
}

/// The format new text at `range` of `text` takes: that of most of the text
/// it replaces, else of the character before it. New text beside a link does
/// not join the link.
pub(crate) fn format_for(text: &RichText, range: &Range<usize>) -> CharFormat {
    if range.start < range.end {
        let mut parts: Vec<(&CharFormat, usize)> = Vec::new();
        let mut at = 0;
        for span in &text.spans {
            let covered = (at + span.len)
                .min(range.end)
                .saturating_sub(at.max(range.start));
            at += span.len;
            match parts.iter_mut().find(|(f, _)| **f == span.format) {
                Some((_, len)) => *len += covered,
                None => parts.push((&span.format, covered)),
            }
        }
        // The first of those that cover the same.
        let most = parts.iter().rev().max_by_key(|(_, len)| *len);
        return most.map(|(f, _)| (*f).clone()).unwrap_or_default();
    }
    let next = text.text[range.start..]
        .chars()
        .next()
        .and_then(|_| text.format_at(range.start));
    let before = text.text[..range.start]
        .char_indices()
        .next_back()
        .and_then(|(i, _)| text.format_at(i));
    let inside_link =
        before.is_some_and(|b| b.link.is_some() && next.is_some_and(|n| n.link == b.link));
    [before, next]
        .into_iter()
        .flatten()
        .find(|f| f.link.is_none() || inside_link)
        .cloned()
        .unwrap_or_default()
}

/// `text` with `edits` applied; they are in order and apart.
pub(crate) fn apply_edits(text: &RichText, edits: &[TextEdit]) -> RichText {
    let mut out = RichText::default();
    let mut at = 0;
    for e in edits {
        out.append(text.slice(at..e.range.start));
        out.push_str(&e.text, format_for(text, &e.range));
        at = e.range.end;
    }
    out.append(text.slice(at..text.len()));
    out
}

/// Whether `c` is drawn on the character before it, so that text must not
/// be cut in front of it.
fn is_mark(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36F}'
        | '\u{900}'..='\u{903}'
        | '\u{93A}'..='\u{93C}'
        | '\u{93E}'..='\u{94F}'
        | '\u{951}'..='\u{957}'
        | '\u{962}'..='\u{963}'
        | '\u{1CD0}'..='\u{1CFF}'
        | '\u{200C}'..='\u{200D}'
        | '\u{A8E0}'..='\u{A8F1}'
        | '\u{FE00}'..='\u{FE0F}')
}

/// Whether cutting `text` at byte `at` leaves whole letters on both sides.
fn letter_edge(text: &str, at: usize) -> bool {
    let next = text[at..].chars().next();
    let before = text[..at].chars().next_back();
    if next.is_some_and(is_mark) {
        return false;
    }
    // A virama or a joiner ties the letters around it into one.
    let joined = matches!(before, Some('\u{94D}' | '\u{200D}'));
    !(joined && next.is_some_and(|c| !c.is_whitespace() && !c.is_ascii_punctuation()))
}

/// Where `find` occurs in `text` as whole letters. An empty `find` occurs
/// nowhere.
pub(crate) fn occurrences(text: &str, find: &str) -> Vec<Range<usize>> {
    if find.is_empty() {
        return Vec::new();
    }
    text.match_indices(find)
        .map(|(i, m)| i..i + m.len())
        .filter(|r| letter_edge(text, r.start) && letter_edge(text, r.end))
        .collect()
}

/// The edits replacing `find` in `old`: one occurrence, or each when `all`.
pub(crate) fn replace_found(
    old: &str,
    find: &str,
    new: &str,
    all: bool,
) -> Result<Vec<TextEdit>, String> {
    if find.is_empty() {
        return Err("find is empty. Give the exact words to replace, or leave it out.".into());
    }
    if find.contains(OBJECT) || new.contains(OBJECT) {
        return Err("Leave the object character U+FFFC out of find and text.".into());
    }
    let found = occurrences(old, find);
    if let Some(first) = found.first()
        && let Some(meant) = rewritten_part(old, first, new)
    {
        let edits = diff_words(&old[meant.clone()], new.trim());
        return Ok(moved(edits, meant.start));
    }
    match found.len() {
        0 if old.trim() == new.trim() => return Ok(Vec::new()),
        0 => {
            return Err(format!(
                "\u{201c}{}\u{201d} was not found there. Read the text again and copy the words exactly.",
                short(find, 60)
            ));
        }
        1 => {}
        n if !all => {
            return Err(format!(
                "\u{201c}{}\u{201d} occurs {n} times there. Give more of the words around it, or set all to true.",
                short(find, 60)
            ));
        }
        _ => {}
    }
    Ok(found
        .into_iter()
        .flat_map(|r| moved(diff_words(find, new), r.start))
        .collect())
}

fn moved(edits: Vec<TextEdit>, by: usize) -> Vec<TextEdit> {
    let edits = edits.into_iter().map(|e| TextEdit {
        range: by + e.range.start..by + e.range.end,
        text: e.text,
    });
    edits.collect()
}

/// Sentences looked at on each side of the found words.
const MAX_SENTENCES: usize = 6;

/// Small models often give the whole sentence or paragraph as the new text
/// for one word in it. Replacing only that word would say the rest twice, so
/// this gives the sentences around `found` that `new` rewrites: those whose
/// other words come back in `new`. `None` when `new` is for `found` alone.
fn rewritten_part(old: &str, found: &Range<usize>, new: &str) -> Option<Range<usize>> {
    let new: Vec<&str> = new.split_whitespace().collect();
    let ends = |text: &str| -> Vec<usize> {
        let marks = text.char_indices().filter(|(_, c)| ".!?।॥\n".contains(*c));
        let ends = marks.map(|(i, c)| i + c.len_utf8());
        ends.filter(|end| text[*end..].starts_with(char::is_whitespace))
            .collect()
    };
    let before = ends(&old[..found.start]);
    let before = before.into_iter().rev().take(MAX_SENTENCES - 1);
    let after = ends(&old[found.end..]).into_iter().map(|i| found.end + i);
    let after: Vec<usize> = after.take(MAX_SENTENCES - 1).chain([old.len()]).collect();

    let mut best = None;
    for start in before.chain([0]) {
        for &end in &after {
            let around = old[start..found.start]
                .split_whitespace()
                .chain(old[found.end..end].split_whitespace());
            // More words than twice the new ones cannot come back in them.
            let around: Vec<&str> = around.take(new.len() * 2 + 1).collect();
            let kept = common(&around, &new);
            let likeness = 2.0 * kept as f64 / (around.len() + new.len()) as f64;
            if kept * 2 > around.len() && best.as_ref().is_none_or(|(l, _)| likeness > *l) {
                best = Some((likeness, start..end));
            }
        }
    }
    let (_, part) = best?;
    let text = &old[part.clone()];
    let start = part.start + text.len() - text.trim_start().len();
    Some(start..start + text.trim().len())
}

/// How many words two texts share in the same order.
fn common(a: &[&str], b: &[&str]) -> usize {
    let mut row = vec![0; b.len() + 1];
    for x in a {
        let mut above_left = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y {
                above_left + 1
            } else {
                above.max(row[j])
            };
            above_left = above;
        }
    }
    row[b.len()]
}

/// Text from the model for one paragraph, or why it cannot be used.
pub(crate) fn checked_text(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(c) = text.chars().find(|c| !allowed_char(*c)) {
        return Err(format!(
            "The text holds the control character U+{:04X}, which a file cannot keep. Leave it out.",
            c as u32
        ));
    }
    if text.chars().nth(MAX_PARAGRAPH_CHARS).is_some() {
        return Err(format!(
            "One paragraph takes at most {MAX_PARAGRAPH_CHARS} characters. Split the text into several."
        ));
    }
    Ok(text)
}

/// `text` on one line, cut after `max` characters.
pub(crate) fn short(text: &str, max: usize) -> String {
    let line: String = text
        .chars()
        .filter(|c| *c != OBJECT)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .take(max + 1)
        .collect();
    let line = line.trim();
    match line.char_indices().nth(max) {
        Some((cut, _)) => format!("{}\u{2026}", line[..cut].trim_end()),
        None => line.to_owned(),
    }
}

/// Room between the ids of two proposals.
const ID_STEP: u64 = 1_000_000;
static NEXT_IDS: AtomicU64 = AtomicU64::new(ID_STEP);

/// The first of a range of ids for what one proposal creates. The user goes
/// on editing while proposals wait, and the document hands out ids counting
/// up from the highest it has seen; ranges far apart keep the two from
/// meeting. `next` is the id the document would hand out now.
pub(crate) fn fresh_ids(next: u64) -> u64 {
    let after = |n: u64| (n / ID_STEP + 2) * ID_STEP;
    let update = |n: u64| Some(after(n.max(next)));
    match NEXT_IDS.try_update(Ordering::Relaxed, Ordering::Relaxed, update) {
        Ok(n) | Err(n) => after(n.max(next)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::doc::Inline;
    use ed_model::doc::{Link, Opaque};

    fn edit(range: Range<usize>, text: &str) -> TextEdit {
        TextEdit {
            range,
            text: text.into(),
        }
    }

    fn bold() -> CharFormat {
        CharFormat {
            bold: Some(true),
            ..CharFormat::default()
        }
    }

    #[test]
    fn only_changed_words_are_edited() {
        assert_eq!(diff_words("a b c", "a b c"), []);
        assert_eq!(
            diff_words("the quick brown fox", "the slow brown cat"),
            [edit(4..9, "slow"), edit(16..19, "cat")]
        );
        assert_eq!(diff_words("one", "one two"), [edit(3..3, " two")]);
        assert_eq!(diff_words("one two", "two"), [edit(0..4, "")]);
        assert_eq!(diff_words("", "नमस्ते"), [edit(0..0, "नमस्ते")]);
        // नमस्ते is 6 code points of 3 bytes.
        assert_eq!(diff_words("नमस्ते संसार", "नमस्ते नेपाल"), [edit(19..34, "नेपाल")]);
    }

    #[test]
    fn unchanged_words_keep_their_format() {
        let mut t = RichText::plain("Pay ", CharFormat::default());
        t.push_str("now", bold());
        t.push_str(" please", CharFormat::default());
        let edits = rewrite(&t.text, "Pay now, please sir").unwrap();
        let new = apply_edits(&t, &edits);
        assert_eq!(new.text, "Pay now, please sir");
        assert_eq!(new.format_at(4), Some(&bold()));
        assert_eq!(new.format_at(9), Some(&CharFormat::default()));
        new.check().unwrap();
    }

    #[test]
    fn objects_stay_and_must_be_kept() {
        let mut t = RichText::plain("See ", CharFormat::default());
        t.push_object(
            Inline::Opaque(Opaque {
                kind: "field".into(),
                text: "3".into(),
                raw: "<x/>".into(),
            }),
            CharFormat::default(),
        );
        t.push_str(" below", CharFormat::default());
        assert!(
            rewrite(&t.text, "See below")
                .unwrap_err()
                .contains("U+FFFC")
        );
        let edits = rewrite(&t.text, "Look at \u{FFFC} above").unwrap();
        let new = apply_edits(&t, &edits);
        assert_eq!(new.text, "Look at \u{FFFC} above");
        assert_eq!(new.objects, t.objects);
        assert!(rewrite("plain", "\u{FFFC}").is_err());
    }

    #[test]
    fn text_after_a_link_does_not_join_it() {
        let link = CharFormat {
            link: Some(Link {
                url: Some("https://example.com".into()),
                ..Link::default()
            }),
            ..CharFormat::default()
        };
        let t = RichText::plain("site", link.clone());
        assert_eq!(format_for(&t, &(4..4)), CharFormat::default());
        assert_eq!(format_for(&t, &(2..2)), link);
        assert_eq!(format_for(&t, &(0..4)), link);
    }

    #[test]
    fn finding_respects_letters() {
        // क is found alone but not inside कि or क्ष.
        assert_eq!(occurrences("कि क क्ष", "क").len(), 1);
        assert!(occurrences("नमस्ते", "नमस्").is_empty());
        assert_eq!(occurrences("नमस्ते संसार", "संसार").first(), Some(&(19..34)));
        let e = replace_found("a b a", "a", "c", false).unwrap_err();
        assert!(e.contains("2 times"), "{e}");
        assert_eq!(
            replace_found("a b a", "a", "c", true).unwrap(),
            [edit(0..1, "c"), edit(4..5, "c")]
        );
        assert!(replace_found("a", "z", "c", false).is_err());
        assert!(replace_found("a", "", "c", false).is_err());
    }

    /// `old` with `find` replaced by `new`, as the tools do it.
    fn replaced(old: &str, find: &str, new: &str) -> String {
        let edits = replace_found(old, find, new, false).unwrap();
        apply_edits(&RichText::plain(old, CharFormat::default()), &edits).text
    }

    #[test]
    fn a_whole_sentence_given_for_one_word_is_not_said_twice() {
        let old = "Our sales grew by twelve percent this quater, mostly becuase of the shop.";
        let right = "Our sales grew by twelve percent this quarter, mostly because of the shop.";
        // What Nemotron 3.5 Lightning sends.
        assert_eq!(replaced(old, "quater", right), right);
        assert_eq!(replaced(old, "becuase", right), right);
        assert_eq!(
            replaced("We payed a lot.", "payed", "We paid a lot."),
            "We paid a lot."
        );
        assert_eq!(
            replaced("Teh shop is opne now", "Teh", "The shop is open now"),
            "The shop is open now"
        );
        // Only one of three sentences, or two of them.
        let text = format!("Hello all. {old} The rent went up as well, by two percent.");
        let fixed = format!("Hello all. {right} The rent went up as well, by two percent.");
        assert_eq!(replaced(&text, "quater", right), fixed);
        assert_eq!(
            replaced(&text, "quater", &format!("Hello all. {right}")),
            fixed
        );
        assert_eq!(replaced(&text, "quater", &fixed), fixed);
        let old = "हामी पोखरामा नया पसल खोल्छौं। त्यो ठूलो छ।";
        let right = "हामी पोखरामा नयाँ पसल खोल्छौं।";
        assert_eq!(replaced(old, "नया", right), format!("{right} त्यो ठूलो छ।"));
        // The change is made already.
        assert_eq!(replace_found(right, "नया", right, false), Ok(Vec::new()));
    }

    #[test]
    fn words_given_for_words_replace_only_those() {
        let old = "We sell tea and milk in Pokhara. The shop opens at seven.";
        for (find, new) in [
            ("tea", "tea and coffee"),
            ("Pokhara", "Pokhara and in Kathmandu"),
            ("seven", "eight. It closes at seven"),
            ("tea and milk", "milk and tea"),
            ("The shop", "Our new shop in Lakeside"),
            ("sell", ""),
        ] {
            assert_eq!(
                replaced(old, find, new),
                old.replacen(find, new, 1),
                "{find}"
            );
        }
        assert_eq!(
            replaced("one and two", "two", "two and three"),
            "one and two and three"
        );
    }

    #[test]
    fn id_ranges_are_far_apart() {
        let a = fresh_ids(5);
        let b = fresh_ids(a + 10);
        assert!(a >= ID_STEP && b >= a + ID_STEP);
        let c = fresh_ids(b * 50);
        assert!(c > b * 50 + ID_STEP);
    }
}
