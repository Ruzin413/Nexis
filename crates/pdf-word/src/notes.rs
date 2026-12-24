//! Footnotes and endnotes: text at the end of a page or of the file that
//! starts with a number or sign, which stands raised in the text above too.

use std::collections::HashMap;

use ed_model::doc::{NoteKind, NoteNumbers, NoteRestart, NoteSetup, NumFormat, format_number};

use crate::layout::{Chunk, Line, Parts, Run, lines};
use crate::page::Rule;

const SIGNS: &str = "*∗†‡§¶";
/// More lines than this at the end of a page are no footnotes.
const MAX_LINES: usize = 60;
/// Units that a raised 2 or 3 belongs to.
const UNITS: [&str; 16] = [
    "m", "cm", "mm", "km", "dm", "ft", "in", "yd", "mi", "s", "x", "y", "n", "r", "a", "b",
];

/// What a note is called by.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    /// 0 for a sign.
    pub value: u32,
    pub format: NumFormat,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub kind: NoteKind,
    pub label: Label,
    /// Its lines without the number, by the pages that they are on.
    pub pages: Vec<Vec<Line>>,
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub all: Vec<Note>,
    pub setup: NoteSetup,
}

impl Label {
    pub fn is_sign(&self) -> bool {
        self.value == 0
    }

    fn of(text: &str) -> Option<Self> {
        let text = text.trim();
        let first = text.chars().next()?;
        if text.chars().count() > 4 {
            return None;
        }
        let digits = |zero: u32| {
            text.chars().try_fold(0u32, |value, c| {
                let digit = (c as u32).checked_sub(zero).filter(|digit| *digit < 10)?;
                Some(value * 10 + digit)
            })
        };
        let (value, format) = if SIGNS.contains(first) && text.chars().all(|c| c == first) {
            (0, NumFormat::Decimal)
        } else if let Some(value) = digits('0' as u32) {
            (value, NumFormat::Decimal)
        } else if let Some(value) = digits(0x966) {
            (value, NumFormat::Devanagari)
        } else if text.chars().all(|c| "ivxl".contains(c)) {
            let roman = NumFormat::LowerRoman;
            let value = (1..=80).find(|n| format_number(*n, &roman) == text)?;
            (value, roman)
        } else {
            return None;
        };
        let is_number = value > 0 && value < 1000 && !text.starts_with(['0', '०']);
        (is_number || SIGNS.contains(first)).then(|| Self {
            text: text.into(),
            value,
            format,
        })
    }
}

/// The label that a raised run is.
fn raised(run: &Run) -> Option<Label> {
    (run.extras.rise > 0 && run.extras.note.is_none())
        .then(|| Label::of(&run.text))
        .flatten()
}

/// The label that a line starts with and its length. Where a line is drawn
/// above the notes, it need not be raised.
fn start_label(line: &Line, is_below_rule: bool) -> Option<(Label, usize)> {
    let run = line.chunks.first()?.runs.first()?;
    if let Some(label) = raised(run) {
        return Some((label, run.text.len()));
    }
    let word = run.text.split(' ').next().unwrap_or_default();
    let has_more = line.chunks.len() > 1
        || line.chunks[0].runs.len() > 1
        || run.text.trim_end().len() > word.len();
    if is_below_rule && has_more {
        let bare = word.trim_end_matches(['.', ')']);
        return Some((Label::of(bare)?, word.len()));
    }
    // A sign may stand right before its text, whatever is above.
    let signs = run.text.chars().take_while(|c| SIGNS.contains(*c)).count();
    let len: usize = run.text.chars().take(signs).map(char::len_utf8).sum();
    (signs > 0 && has_more).then(|| Some((Label::of(&run.text[..len])?, len)))?
}

/// A label in the text.
struct Found {
    label: Label,
    /// The cell of a table, or `None` for the text of the page.
    cell: Option<(usize, usize)>,
    line: usize,
    chunk: usize,
    run: usize,
    /// The part of the run, for a sign that is not raised.
    part: Option<(usize, usize)>,
    /// It may as well be a part of a unit: m².
    is_weak: bool,
}

fn find_in(line: &Line, index: usize, cell: Option<(usize, usize)>, out: &mut Vec<Found>) {
    let mut before = String::new();
    let mut end = f32::MAX;
    for (chunk_index, chunk) in line.chunks.iter().enumerate() {
        if chunk.is_apart(end) {
            before.push(' ');
        }
        end = chunk.x1;
        for (run_index, run) in chunk.runs.iter().enumerate() {
            let is_start = before.trim().is_empty();
            let mut add = |label: Label, part, is_weak| {
                out.push(Found {
                    label,
                    cell,
                    line: index,
                    chunk: chunk_index,
                    run: run_index,
                    part,
                    is_weak,
                });
            };
            if let Some(label) = raised(run).filter(|_| !is_start) {
                let word = before.rsplit(|c: char| !c.is_alphabetic()).next();
                let word = word.unwrap_or_default().to_lowercase();
                let is_power = matches!(label.value, 1..=9)
                    && (UNITS.contains(&word.as_str())
                        || before.ends_with(|c: char| c.is_ascii_digit()));
                add(label, None, is_power);
            } else if run.extras.rise == 0 && run.text.contains(|c: char| SIGNS.contains(c)) {
                let mut from = None;
                let mut last = ' ';
                let chars = run.text.char_indices().map(|(at, c)| (at, Some(c)));
                for (at, c) in chars.chain([(run.text.len(), None)]) {
                    let is_sign = c.is_some_and(|c| SIGNS.contains(c));
                    if is_sign && from.is_none() && !last.is_whitespace() {
                        from = Some(at);
                    } else if !is_sign && let Some(from) = from.take() {
                        let is_end = c.is_none_or(|c| !c.is_alphanumeric());
                        if let Some(label) = Label::of(&run.text[from..at]).filter(|_| is_end) {
                            add(label, Some((from, at)), false);
                        }
                    }
                    last = c.unwrap_or(' ');
                }
            }
            before.push_str(&run.text);
        }
    }
}

/// The labels in the text of a page, above line `end`.
fn labels(page: &Parts, end: usize) -> Vec<Found> {
    let mut out = Vec::new();
    for (index, line) in page.lines[..end].iter().enumerate() {
        find_in(line, index, None, &mut out);
    }
    for (table_index, table) in page.tables.iter().enumerate() {
        for (cell_index, lines) in table.cells.iter().enumerate() {
            for (index, line) in lines.iter().enumerate() {
                find_in(line, index, Some((table_index, cell_index)), &mut out);
            }
        }
    }
    out
}

/// Makes the label in the text the number of note `note`.
fn refer(page: &mut Parts, found: &Found, note: u32) {
    let lines = match found.cell {
        Some((table, cell)) => &mut page.tables[table].cells[cell],
        None => &mut page.lines,
    };
    let runs = &mut lines[found.line].chunks[found.chunk].runs;
    let mut at = found.run;
    if let Some((from, to)) = found.part {
        let whole = runs[at].clone();
        let part = |text: &str| Run {
            text: text.into(),
            ..whole.clone()
        };
        let parts = [
            &whole.text[..from],
            &whole.text[from..to],
            &whole.text[to..],
        ];
        let parts = parts.map(part);
        at += usize::from(from > 0);
        let parts = parts.into_iter().filter(|run| !run.text.is_empty());
        runs.splice(found.run..=found.run, parts);
    }
    runs[at].extras.note = Some(note);
    runs[at].extras.link = None;
}

/// Takes the first `len` bytes and the space behind them off a line.
fn cut_start(line: &mut Line, mut len: usize) {
    for chunk in &mut line.chunks {
        for run in &mut chunk.runs {
            let own = len.min(run.text.len());
            run.text.drain(..own);
            len -= own;
            if len == 0 {
                let rest = run.text.trim_start().len();
                run.text.drain(..run.text.len() - rest);
            }
            if !run.text.is_empty() {
                break;
            }
        }
        chunk.runs.retain(|run| !run.text.is_empty());
        if !chunk.runs.is_empty() {
            break;
        }
    }
    line.chunks.retain(|chunk| !chunk.runs.is_empty());
}

/// The size of most lines, in points.
fn main_size(pages: &[Parts]) -> f32 {
    let mut counts: HashMap<i32, usize> = HashMap::new();
    for line in pages.iter().flat_map(|page| &page.lines) {
        *counts.entry((line.size * 2.0).round() as i32).or_default() += line.chunks.len();
    }
    let most = counts
        .into_iter()
        .max_by_key(|(size, count)| (*count, *size));
    most.map_or(11.0, |(size, _)| size as f32 / 2.0)
}

/// Whether `rule` is the line above notes that start with `line`.
fn is_above(rule: &Rule, line: &Line) -> bool {
    rule.at < line.y - line.size * 0.5
        && rule.at > line.y - line.size * 3.5
        && (rule.from - line.x0).abs() < 8.0
}

/// Takes the notes out of the pages, and marks their numbers in the text.
pub fn take(pages: &mut [Parts]) -> Notes {
    let mut out = Notes::default();
    let size = main_size(pages);
    let mut last_page = usize::MAX;
    for (index, page) in pages.iter_mut().enumerate() {
        let goes_on = last_page.checked_add(1) == Some(index);
        column_notes(page, size, &mut out);
        if footnotes(page, size, goes_on, &mut out) {
            last_page = index;
        }
    }
    endnotes(pages, &mut out);
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let own = out.all.iter().filter(|note| note.kind == kind);
        let numbers: Vec<&Label> = own
            .map(|note| &note.label)
            .filter(|label| !label.is_sign())
            .collect();
        let Some(first) = numbers.first() else {
            continue;
        };
        let restarts = numbers[1..].iter().any(|label| label.value == 1);
        *out.setup.of_mut(kind) = NoteNumbers {
            format: first.format.clone(),
            start: first.value,
            restart: if restarts {
                NoteRestart::Page
            } else {
                NoteRestart::Never
            },
        };
    }
    out
}

/// Takes the footnotes of a page; `goes_on` if the page before has some, the
/// last of which may go on here. Says whether there are any.
fn footnotes(page: &mut Parts, size: f32, goes_on: bool, out: &mut Notes) -> bool {
    let count = page.lines.len();
    if count == 0 {
        return false;
    }
    let small = page.lines.iter().rev();
    let small = small.take_while(|line| line.size < size - 0.4).count();
    let small = count - small.min(MAX_LINES);
    let known = labels(page, count);
    let is_known = |at: usize, label: &Label| {
        let mut above = known.iter();
        above.any(|found| found.label == *label && (found.cell.is_some() || found.line < at))
    };
    // Notes may be as large as the text if a line is drawn above them.
    let first_below = |rule: &Rule| {
        let below = |line: &Line| line.y - line.size * 0.5 > rule.at;
        let at = page.lines.iter().position(below)?;
        is_above(rule, &page.lines[at]).then_some(at)
    };
    let ruled = page.rules.iter().filter_map(first_below).max();
    let ruled = ruled.filter(|at| count - at <= MAX_LINES);
    let is_first = |at: usize| {
        let is_below_rule = ruled.is_some_and(|ruled| ruled <= at);
        let label = start_label(&page.lines[at], is_below_rule);
        label.is_some_and(|(label, _)| is_known(at, &label))
    };
    let from = ruled.filter(|at| is_first(*at)).unwrap_or(small).min(small);
    let first = (from..count).find(|at| is_first(*at));
    // Between the line and the first number the last note goes on.
    let rest = ruled.filter(|at| goes_on && *at >= small && first.is_none_or(|first| *at < first));
    let Some(start) = rest.or(first) else {
        return false;
    };
    let top = page.lines[start].clone();
    let bottom = page.lines[count - 1].area().y1;
    page.notes = Some((top.area().y0 - top.size * 0.8, bottom));
    page.rules.retain(|rule| !is_above(rule, &top));
    if start > 0 {
        // That line belongs to the notes, not to the last text.
        page.lines[start - 1].rule = None;
    }

    let lines = page.lines.split_off(start);
    let (found, rest) = collect(lines, ruled.is_some(), &known, out);
    page.lines.extend(rest);
    let end = start.min(page.lines.len());
    refer_all(page, end, found);
    true
}

/// Finds the notes for these numbers in the text of a page above line `end`.
fn refer_all(page: &mut Parts, end: usize, found: Vec<(Label, usize)>) {
    for (label, note) in found {
        // A number after a unit is one only if there is no other.
        let all = labels(page, end);
        let own = all.iter().filter(|found| found.label == label);
        if let Some(own) = own.min_by_key(|found| found.is_weak) {
            refer(page, own, note as u32);
        }
    }
}

/// Footnotes below one of several columns: the lines there go over all columns.
fn column_notes(page: &mut Parts, size: f32, out: &mut Notes) {
    let rules: Vec<Rule> = page.rules.clone();
    for rule in rules {
        let width = rule.to - rule.from;
        if !(24.0..page.width * 0.3).contains(&width) || rule.at < page.height * 0.3 {
            continue;
        }
        let wide = rule.from + page.width * 0.55;
        let is_across = |chunk: &Chunk| {
            // The first line starts behind the number of its note.
            chunk.y > rule.at && (chunk.x0 - rule.from).abs() < 30.0 && chunk.x1 >= wide
        };
        if page
            .lines
            .iter()
            .flat_map(|line| &line.chunks)
            .any(is_across)
        {
            continue;
        }
        // The column ends where the lines do that start at the rule.
        let chunks = page.lines.iter().flat_map(|line| &line.chunks);
        let starts = chunks.filter(|chunk| (chunk.x0 - rule.from).abs() < 12.0);
        let ends = starts.map(|chunk| chunk.x1);
        let right = ends.filter(|end| *end < wide);
        let right = right.fold(rule.to, f32::max) + 3.0;
        if rule.from < page.width * 0.4 && right > page.width * 0.6 {
            continue;
        }
        let mut chunks = page.lines.iter().flat_map(|line| &line.chunks);
        let has_others = if rule.from < page.width * 0.4 {
            chunks.any(|chunk| chunk.y > rule.at - 60.0 && chunk.x0 > right)
        } else {
            chunks.any(|chunk| chunk.x1 < rule.from)
        };
        if !has_others {
            continue;
        }
        let is_own =
            |chunk: &Chunk| chunk.y > rule.at && chunk.x0 > rule.from - 6.0 && chunk.x1 < right;
        let own = page.lines.iter().flat_map(|line| &line.chunks);
        let own: Vec<Chunk> = own.filter(|chunk| is_own(chunk)).cloned().collect();
        let lines = lines(own);
        let count = page.lines.len();
        let known = labels(page, count);
        let is_note = lines.len() <= MAX_LINES
            && lines.iter().all(|line| line.size < size - 0.4)
            && lines.first().is_some_and(|line| {
                let label = start_label(line, true);
                label.is_some_and(|(label, _)| known.iter().any(|found| found.label == label))
            });
        if !is_note {
            continue;
        }
        let (changed, kept): (Vec<Line>, Vec<Line>) = std::mem::take(&mut page.lines)
            .into_iter()
            .partition(|line| line.chunks.iter().any(is_own));
        let rest = changed.into_iter().flat_map(|line| line.chunks);
        let rest: Vec<Chunk> = rest.filter(|chunk| !is_own(chunk)).collect();
        page.lines = kept;
        page.lines.extend(self::lines(rest));
        page.lines.sort_by(|a, b| a.y.total_cmp(&b.y));
        page.rules.retain(|other| *other != rule);
        let (found, rest) = collect(lines, true, &known, out);
        page.lines.extend(rest);
        let end = page.lines.len();
        refer_all(page, end, found);
    }
}

/// Makes notes of lines that start with their numbers, and gives back what is
/// none.
fn collect(
    lines: Vec<Line>,
    has_rule: bool,
    known: &[Found],
    out: &mut Notes,
) -> (Vec<(Label, usize)>, Vec<Line>) {
    let mut found: Vec<(Label, usize)> = Vec::new();
    let mut rest = Vec::new();
    let mut is_new_page = true;
    let mut last_y: Option<f32> = None;
    let mut lines = lines.into_iter();
    while let Some(mut line) = lines.next() {
        let own = start_label(&line, has_rule).filter(|(label, _)| {
            let is_next = match found.iter().rev().find(|(known, _)| !known.is_sign()) {
                Some((known, _)) if !label.is_sign() => label.value > known.value,
                _ => true,
            };
            let is_new = found.iter().all(|(known, _)| known != label);
            is_next && is_new && known.iter().any(|found| found.label == *label)
        });
        // Something else at the end of the page, such as its number.
        let is_far = last_y.is_some_and(|y| line.y - y > line.size * 2.5);
        if own.is_none() && is_far {
            rest.push(line);
            rest.extend(lines);
            break;
        }
        last_y = Some(line.y);
        line.rule = None;
        if let Some((label, len)) = own {
            cut_start(&mut line, len);
            found.push((label.clone(), out.all.len()));
            out.all.push(Note {
                kind: NoteKind::Footnote,
                label,
                pages: Vec::new(),
            });
            is_new_page = true;
        }
        if let Some(note) = out.all.last_mut().filter(|_| !line.chunks.is_empty()) {
            if is_new_page {
                note.pages.push(Vec::new());
            }
            is_new_page = false;
            if let Some(lines) = note.pages.last_mut() {
                lines.push(line);
            }
        }
    }
    (found, rest)
}

/// Takes the notes at the end of the file, which count from 1.
fn endnotes(pages: &mut [Parts], out: &mut Notes) {
    let mut starts: Vec<(usize, usize, Label, usize)> = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        for (at, line) in page.lines.iter().enumerate() {
            if let Some((label, len)) = start_label(line, false).filter(|(l, _)| !l.is_sign()) {
                starts.push((index, at, label, len));
            }
        }
    }
    let Some(first) = starts.iter().rposition(|start| start.2.value == 1) else {
        return;
    };
    let starts = starts.split_off(first);
    let (page, line) = (starts[0].0, starts[0].1);
    let mut numbers = starts.iter().zip(1..);
    let format = starts[0].2.format.clone();
    if !numbers.all(|(start, number)| start.2.value == number && start.2.format == format) {
        return;
    }
    // Everything to the end is as small as they are.
    let size = pages[page].lines[line].size + 0.4;
    let end = pages[page].lines[line..].iter();
    let end = end.chain(pages[page + 1..].iter().flat_map(|page| &page.lines));
    let head = &pages[page].lines[line];
    let has_rule = pages[page].rules.iter().any(|rule| is_above(rule, head));
    if end.clone().any(|line| line.size > size) || starts.len() < 2 && !has_rule {
        return;
    }
    // Each has a place in the text above, in this order.
    let mut all = Vec::new();
    for (index, own) in pages[..=page].iter().enumerate() {
        let end = if index == page { line } else { own.lines.len() };
        all.extend(labels(own, end).into_iter().map(|found| (index, found)));
    }
    let mut places = Vec::with_capacity(starts.len());
    let mut from = 0;
    for start in &starts {
        let is_own = |found: &(usize, Found)| found.1.label == start.2;
        let next = |is_strong: bool| {
            let mut rest = all.iter().enumerate().skip(from);
            rest.position(|(_, found)| is_own(found) && !(is_strong && found.1.is_weak))
        };
        let Some(at) = next(true).or_else(|| next(false)) else {
            return;
        };
        places.push(from + at);
        from += at + 1;
    }
    let base = out.all.len();
    for (index, place) in places.into_iter().enumerate() {
        let (page, found) = &all[place];
        refer(&mut pages[*page], found, (base + index) as u32);
    }
    let head = pages[page].lines[line].clone();
    pages[page].rules.retain(|rule| !is_above(rule, &head));
    if line > 0 {
        pages[page].lines[line - 1].rule = None;
    }
    let mut starts = starts.into_iter().peekable();
    for (index, own) in pages.iter_mut().enumerate().skip(page) {
        let from = if index == page { line } else { 0 };
        let mut is_new_page = true;
        for (at, mut line) in own.lines.split_off(from).into_iter().enumerate() {
            line.rule = None;
            if let Some(start) = starts.next_if(|start| (start.0, start.1) == (index, from + at)) {
                cut_start(&mut line, start.3);
                out.all.push(Note {
                    kind: NoteKind::Endnote,
                    label: start.2,
                    pages: Vec::new(),
                });
                is_new_page = true;
            }
            if let Some(note) = out.all.last_mut().filter(|_| !line.chunks.is_empty()) {
                if is_new_page {
                    note.pages.push(Vec::new());
                }
                is_new_page = false;
                if let Some(lines) = note.pages.last_mut() {
                    lines.push(line);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_numbers_and_signs() {
        let value = |text: &str| Label::of(text).map(|label| (label.value, label.format));
        assert_eq!(value("12 "), Some((12, NumFormat::Decimal)));
        assert_eq!(value("१२"), Some((12, NumFormat::Devanagari)));
        assert_eq!(value("iv"), Some((4, NumFormat::LowerRoman)));
        assert_eq!(value("**"), Some((0, NumFormat::Decimal)));
        assert_eq!(value("†"), Some((0, NumFormat::Decimal)));
        for text in [
            "", "st", "nd", "th", "0", "05", "2a", "-1", "*a", "2,3", "12345",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }
}
