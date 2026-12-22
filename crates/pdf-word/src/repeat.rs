//! Headers, footers and page numbers: what stands at the same place on many
//! pages.

use std::collections::HashMap;

use crate::layout::{Line, Parts, Run};
use crate::page::Shown;

/// Lines at the top and at the bottom that may be repeated.
const MAX_LINES: usize = 5;

/// The header or footer of a page.
#[derive(Clone, Debug, Default)]
pub struct Repeated {
    pub lines: Vec<Line>,
    pub shown: Vec<Shown>,
    /// The page that this is from.
    pub page: usize,
}

/// What a number in a header counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    Page,
    Pages,
}

#[derive(Clone, Debug, Default)]
pub struct Headers {
    /// For the pages that the others are not for.
    pub usual: Option<Repeated>,
    /// For the first page, which may have none.
    pub first: Option<Option<Repeated>>,
    /// For even pages.
    pub even: Option<Option<Repeated>>,
    /// The number of the first page less one.
    pub offset: i64,
}

fn digit(c: char) -> Option<i64> {
    let devanagari = || (c as u32).checked_sub(0x966).filter(|d| *d < 10);
    c.to_digit(10).or_else(devanagari).map(i64::from)
}

/// The numbers in a text with their places.
pub fn numbers(text: &str) -> Vec<(std::ops::Range<usize>, i64)> {
    let mut out: Vec<(std::ops::Range<usize>, i64)> = Vec::new();
    for (at, c) in text.char_indices() {
        let Some(digit) = digit(c) else { continue };
        let end = at + c.len_utf8();
        match out.last_mut() {
            Some((range, value)) if range.end == at => {
                range.end = end;
                *value = value.saturating_mul(10).saturating_add(digit);
            }
            _ => out.push((at..end, digit)),
        }
    }
    out
}

/// The text without its numbers.
fn key(line: &Line) -> String {
    let mut out = String::new();
    for c in line.text().chars() {
        if digit(c).is_none() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// Takes the headers (or the footers) out of the pages.
pub fn take(pages: &mut [Parts], is_header: bool) -> Headers {
    let count = pages.len();
    let place = |page: &Parts, y: f32| {
        // Counted from the edge, for pages of several sizes.
        let from_edge = if is_header { y } else { page.height - y };
        (from_edge / 2.0).round() as i32
    };
    let is_near = |page: &Parts, y: f32| {
        let part = y / page.height.max(1.0);
        if is_header { part < 0.2 } else { part > 0.8 }
    };
    let candidates = |page: &Parts| -> Vec<usize> {
        let count = page.lines.len();
        let all = (0..count.min(MAX_LINES)).map(|n| if is_header { n } else { count - 1 - n });
        all.filter(|&n| is_near(page, page.lines[n].y)).collect()
    };

    let mut seen: HashMap<(String, i32), Vec<usize>> = HashMap::new();
    for (index, page) in pages.iter().enumerate() {
        for line in candidates(page) {
            let line = &page.lines[line];
            let list = seen.entry((key(line), place(page, line.y))).or_default();
            list.push(index);
        }
    }
    let times = |page: &Parts, line: &Line| -> usize {
        let key = key(line);
        let place = place(page, line.y);
        let near = (place - 1..=place + 1).filter_map(|place| seen.get(&(key.clone(), place)));
        near.map(Vec::len).sum()
    };
    // On three pages, or on all of a short file; a header of one chapter is
    // on few of all pages.
    let enough = count.clamp(2, 3);
    let mut found: Vec<Repeated> = Vec::with_capacity(count);
    for (index, page) in pages.iter().enumerate() {
        let mut own = Vec::new();
        for line in candidates(page) {
            let is_repeated = count > 1 && times(page, &page.lines[line]) >= enough;
            if !is_repeated && !page.lines[line].is_artifact() {
                break;
            }
            own.push(line);
        }
        own.sort_unstable();
        found.push(Repeated {
            lines: own.into_iter().map(|n| page.lines[n].clone()).collect(),
            shown: Vec::new(),
            page: index,
        });
    }
    // Pictures at one place on most pages.
    let spot = |shown: &Shown| {
        let area = shown.area;
        [area.x0, area.y0, area.x1, area.y1].map(|v| (v / 2.0).round() as i32)
    };
    let mut spots: HashMap<[i32; 4], usize> = HashMap::new();
    for shown in pages.iter().flat_map(|page| &page.shown) {
        *spots.entry(spot(shown)).or_default() += 1;
    }
    for (page, found) in pages.iter_mut().zip(&mut found) {
        for line in &found.lines {
            let at = page.lines.iter().position(|other| other.y == line.y);
            at.map(|at| page.lines.remove(at));
        }
        let height = page.height;
        page.shown.retain(|shown| {
            let middle = (shown.area.y0 + shown.area.y1) / 2.0 / height.max(1.0);
            let is_near = if is_header {
                middle < 0.2
            } else {
                middle > 0.8
            };
            let is_own = is_near && count > 1 && spots[&spot(shown)] >= enough;
            if is_own {
                found.shown.push(shown.clone());
            }
            !is_own
        });
    }
    choose(found)
}

/// Which pages have which header.
fn choose(found: Vec<Repeated>) -> Headers {
    let signature = |repeated: &Repeated| -> String {
        let lines: Vec<String> = repeated.lines.iter().map(key).collect();
        format!("{}\n{}", repeated.shown.len(), lines.join("\n"))
    };
    let signatures: Vec<String> = found.iter().map(signature).collect();
    let most = |pages: &mut dyn Iterator<Item = usize>| -> Option<usize> {
        let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
        for page in pages {
            let entry = counts.entry(&signatures[page]).or_insert((0, page));
            entry.0 += 1;
        }
        let best = counts
            .into_values()
            .max_by_key(|(count, page)| (*count, usize::MAX - page));
        best.map(|(_, page)| page)
    };
    let count = found.len();
    let take = |page: usize| -> Option<Repeated> {
        let own = &found[page];
        (!own.lines.is_empty() || !own.shown.is_empty()).then(|| own.clone())
    };
    let mut out = Headers::default();
    let Some(odd) = most(&mut (0..count).skip(usize::from(count > 2)).step_by(2)) else {
        return out;
    };
    // Counted from 0, so that these are the even pages.
    let even = most(&mut (1..count).step_by(2)).unwrap_or(odd);
    let odd = if count > 2 {
        most(&mut (2..count).step_by(2)).unwrap_or(odd)
    } else {
        odd
    };
    out.usual = take(odd);
    if signatures[odd] != signatures[even] {
        if count > 3 {
            out.even = Some(take(even));
        } else {
            out.usual = take(even);
        }
    }
    let usual = if count > 3 { odd } else { even };
    if count > 1 && signatures[0] != signatures[usual] {
        out.first = Some(take(0));
    }

    // Page numbers are as far from the count of the pages everywhere.
    let mut offsets: HashMap<i64, usize> = HashMap::new();
    for own in &found {
        for (_, value) in own.lines.iter().flat_map(|line| numbers(&line.text())) {
            *offsets.entry(value - own.page as i64 - 1).or_default() += 1;
        }
    }
    let best = offsets.into_iter().max_by_key(|(offset, count)| {
        // Of two that are as good, the plain one.
        (*count, -offset.abs())
    });
    out.offset = best.map_or(0, |(offset, _)| offset);
    out
}

impl Repeated {
    /// What the number `value` in this header counts.
    pub fn counted(&self, value: i64, offset: i64, pages: usize) -> Option<Counted> {
        if value == self.page as i64 + 1 + offset {
            Some(Counted::Page)
        } else if value == pages as i64 && pages > 1 {
            Some(Counted::Pages)
        } else {
            None
        }
    }
}

/// The text of a run with the numbers that count pages taken out.
pub fn split(
    run: &Run,
    counted: impl Fn(i64) -> Option<Counted>,
) -> Vec<(String, Option<Counted>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (range, value) in numbers(&run.text) {
        if let Some(counted) = counted(value) {
            if range.start > at {
                out.push((run.text[at..range.start].to_string(), None));
            }
            out.push((run.text[range.clone()].to_string(), Some(counted)));
            at = range.end;
        }
    }
    if at < run.text.len() {
        out.push((run.text[at..].to_string(), None));
    }
    out
}
