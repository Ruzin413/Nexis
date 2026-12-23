//! Headers, footers and page numbers: what stands at the same place on many
//! pages.

use std::collections::HashMap;

use ed_model::doc::{NumFormat, format_number};

use crate::layout::{Line, Parts, Run};
use crate::page::{Rule, Shown};

/// Lines at the top and at the bottom that may be repeated.
const MAX_LINES: usize = 5;

/// The header or footer of a page.
#[derive(Clone, Debug, Default)]
pub struct Repeated {
    pub lines: Vec<Line>,
    pub shown: Vec<Shown>,
    /// The page that this is from.
    pub page: usize,
    /// What the numbers in each line count, in their order.
    pub fields: Vec<Vec<Option<Counted>>>,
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
    /// The pages have Roman numbers.
    pub is_roman: bool,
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

/// Small Roman numbers that stand alone, such as those of a preface.
fn roman_numbers(text: &str) -> Vec<(std::ops::Range<usize>, i64)> {
    let mut out = Vec::new();
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_alphanumeric() {
            from.get_or_insert(at);
            continue;
        }
        let Some(from) = from.take() else { continue };
        let word = &text[from..at];
        if word.len() > 7 || !word.chars().all(|c| "ivxlc".contains(c)) {
            continue;
        }
        let value = (1..=200).find(|n| format_number(*n, &NumFormat::LowerRoman) == word);
        out.extend(value.map(|value| (from..at, i64::from(value))));
    }
    out
}

/// All numbers of a header.
fn all_numbers(text: &str) -> Vec<(std::ops::Range<usize>, i64)> {
    let mut out = numbers(text);
    out.extend(roman_numbers(text));
    out.sort_by_key(|(range, _)| range.start);
    out
}

/// The text without its numbers.
fn key(line: &Line) -> String {
    let text = line.text();
    let mut out = String::new();
    let mut at = 0;
    for (range, _) in all_numbers(&text) {
        out.push_str(&text[at..range.start]);
        out.push('#');
        at = range.end;
    }
    out.push_str(&text[at..]);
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
        // The first page may have a footer of its own below a line.
        if index == 0 && !is_header && own.is_empty() {
            own = below_rule(page);
        }
        own.sort_unstable();
        found.push(Repeated {
            lines: own.into_iter().map(|n| page.lines[n].clone()).collect(),
            shown: Vec::new(),
            page: index,
            fields: Vec::new(),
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
        // A line above the footer is none below the text.
        if !is_header
            && let Some(first) = found.lines.first_mut()
            && let Some(last) = page.lines.last_mut()
        {
            let is_own = |rule: &Rule| (last.y + last.size..first.y).contains(&rule.at);
            if let Some(rule) = last.rule.take_if(|rule| is_own(rule)) {
                first.over.get_or_insert(rule);
            }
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
    let runs = Runs::of(&found);
    for own in &mut found {
        let lines = own.lines.iter();
        own.fields = lines
            .map(|line| runs.fields(line, own.page, count))
            .collect();
    }
    let signatures: Vec<String> = found.iter().map(|own| runs.signature(own)).collect();
    let mut out = choose(&found, &signatures);
    out.offset = runs.offset;
    // Only the pages before number 1 if there are some.
    let is_roman = |own: &Repeated| {
        own.lines.iter().zip(&own.fields).any(|(line, fields)| {
            let text = line.text();
            let mut all = all_numbers(&text).into_iter().zip(fields);
            all.any(|((range, _), field)| {
                *field == Some(Counted::Page)
                    && text[range].starts_with(|c: char| c.is_alphabetic())
            })
        })
    };
    let front = usize::try_from(-runs.offset).ok().filter(|page| *page > 0);
    let mut front = found.iter().take(front.unwrap_or(count));
    out.is_roman = front.any(is_roman);
    // A page that would show the header of others keeps its own as text.
    let of = |header: &Option<Repeated>| header.as_ref().map(|own| own.page);
    let shown_on = |page: usize| match (&out.first, &out.even) {
        (Some(first), _) if page == 0 => of(first),
        (_, Some(even)) if page % 2 == 1 => of(even),
        _ => of(&out.usual),
    };
    let keeps: Vec<bool> = (0..count)
        .map(|page| shown_on(page).is_none_or(|from| signatures[from] != signatures[page]))
        .collect();
    for ((page, own), keeps) in pages.iter_mut().zip(found).zip(keeps) {
        if keeps && !(own.lines.is_empty() && own.shown.is_empty()) {
            page.lines.extend(own.lines);
            page.lines.sort_by(|a, b| a.y.total_cmp(&b.y));
            page.shown.extend(own.shown);
        }
    }
    out
}

/// The last lines of a page below a line across all of its text.
fn below_rule(page: &Parts) -> Vec<usize> {
    let is_wide = |rule: &&crate::page::Rule| {
        rule.to - rule.from > page.width * 0.6 && rule.at > page.height * 0.85
    };
    let Some(rule) = page.rules.iter().filter(is_wide).next_back() else {
        return Vec::new();
    };
    let own = page.lines.iter().enumerate();
    let own: Vec<usize> = own
        .filter(|(_, line)| line.y > rule.at)
        .map(|(index, _)| index)
        .collect();
    if own.len() <= 3 { own } else { Vec::new() }
}

/// How the numbers of the headers go on from page to page.
struct Runs {
    /// By the text of a line without its numbers, and which number it is.
    kinds: HashMap<(String, usize), Kind>,
    /// The number of the first page less one.
    offset: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The same on all pages.
    Fixed(i64),
    /// As far from the count of the pages everywhere.
    Running(i64),
    Other,
}

impl Runs {
    fn of(found: &[Repeated]) -> Self {
        let mut seen: HashMap<(String, usize), Vec<(usize, i64)>> = HashMap::new();
        for own in found {
            for line in &own.lines {
                let key = key(line);
                for (at, (_, value)) in all_numbers(&line.text()).into_iter().enumerate() {
                    let list = seen.entry((key.clone(), at)).or_default();
                    list.push((own.page, value));
                }
            }
        }
        let mut offsets: HashMap<i64, usize> = HashMap::new();
        let kind = |list: &Vec<(usize, i64)>| {
            let (_, first) = list[0];
            if list.iter().all(|(_, value)| *value == first) {
                return Kind::Fixed(first);
            }
            let mut counts: HashMap<i64, usize> = HashMap::new();
            for (page, value) in list {
                *counts.entry(value - *page as i64 - 1).or_default() += 1;
            }
            let best = counts
                .into_iter()
                .max_by_key(|(at, count)| (*count, -at.abs()));
            match best {
                // Numbers may start anew after the first pages.
                Some((offset, count)) if count > 1 && count * 3 > list.len() * 2 => {
                    Kind::Running(offset)
                }
                _ => Kind::Other,
            }
        };
        let kinds: HashMap<(String, usize), Kind> = seen
            .into_iter()
            .map(|(key, list)| {
                let kind = kind(&list);
                if let Kind::Running(offset) = kind {
                    *offsets.entry(offset).or_default() += list.len();
                }
                (key, kind)
            })
            .collect();
        let best = offsets
            .into_iter()
            .max_by_key(|(offset, count)| (*count, -offset.abs()));
        Self {
            kinds,
            offset: best.map_or(0, |(offset, _)| offset),
        }
    }

    /// What the numbers of a line count.
    fn fields(&self, line: &Line, page: usize, pages: usize) -> Vec<Option<Counted>> {
        let key = key(line);
        let all = all_numbers(&line.text());
        // A line that comes once may be a page number if it says nothing else.
        let letters = key.chars().filter(|c| c.is_alphabetic()).count();
        let is_alone = all.len() == 1 && letters <= 5;
        let mut has_page = false;
        let fields = all.into_iter().enumerate().map(|(at, (_, value))| {
            let kind = self.kinds.get(&(key.clone(), at));
            let is_here = value == page as i64 + 1 + self.offset;
            let own = match kind {
                Some(Kind::Running(offset)) if *offset == self.offset => Some(Counted::Page),
                Some(Kind::Fixed(_)) if is_alone && is_here && pages > 1 => Some(Counted::Page),
                Some(Kind::Fixed(all)) if has_page && *all == pages as i64 => Some(Counted::Pages),
                _ => None,
            };
            has_page |= own == Some(Counted::Page);
            own
        });
        fields.collect()
    }

    /// The same for pages that one header does for.
    fn signature(&self, own: &Repeated) -> String {
        let mut out = own.shown.len().to_string();
        for (line, fields) in own.lines.iter().zip(&own.fields) {
            out.push('\n');
            out += &key(line);
            for ((_, value), field) in all_numbers(&line.text()).into_iter().zip(fields) {
                match field {
                    Some(_) => out += " #",
                    None => out += &format!(" {value}"),
                }
            }
        }
        out
    }
}

/// Which pages have which header.
fn choose(found: &[Repeated], signatures: &[String]) -> Headers {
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

    out
}

/// Takes the numbers that count pages out of the runs of a line.
#[derive(Default)]
pub struct Splitter {
    ordinal: usize,
    in_number: bool,
}

impl Splitter {
    pub fn split(
        &mut self,
        run: &Run,
        // The run does not follow the one before.
        is_apart: bool,
        fields: &[Option<Counted>],
    ) -> Vec<(String, Option<Counted>)> {
        let mut out = Vec::new();
        let mut at = 0;
        let goes_on = self.in_number && !is_apart;
        for (range, _) in all_numbers(&run.text) {
            // A number may have several looks.
            let is_rest = goes_on && range.start == 0;
            if !is_rest {
                self.ordinal += 1;
            }
            let field = self.ordinal.checked_sub(1).and_then(|at| fields.get(at));
            let Some(counted) = field.copied().flatten() else {
                continue;
            };
            if range.start > at {
                out.push((run.text[at..range.start].to_string(), None));
            }
            if !is_rest {
                out.push((run.text[range.clone()].to_string(), Some(counted)));
            }
            at = range.end;
        }
        if at < run.text.len() {
            out.push((run.text[at..].to_string(), None));
        }
        let last = run.text.chars().next_back();
        self.in_number = last.map_or(goes_on, |c| digit(c).is_some());
        out
    }
}
