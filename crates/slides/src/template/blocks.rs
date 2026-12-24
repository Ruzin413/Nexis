//! What a slide can show besides text: cards, steps, numbers, a time line, a
//! plan, a list, a circle, a table, a chart, a quotation, a picture's place.
//!
//! Each fills the place it gets, in the look of the presentation, and sets
//! its text smaller until everything fits. What was made small or left out is
//! noted. All contents may be left out; an empty block draws nothing.

use serde::{Deserialize, Serialize};

use super::chart;
use super::colors::{Spec, c};
use super::draw::{Align, Anchor, Box4, Draw, Fill, Line, Paint, Words};
use super::measure::{self, PX, tall, wide};
use super::recipe::{figures, grid, many_words, words};

/// Text smaller than this cannot be read from the last row.
const SMALL: f64 = 14.0;
/// Nothing is ever set smaller.
const LEAST: f64 = 10.0;

/// In JSON the kind stands in `"kind"`, beside the contents:
/// `{"kind": "steps", "items": [{"head": "Ask"}, {"head": "Build"}]}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Block {
    /// Boxes beside each other: 2 to 8 `items` with `head`, `text` and
    /// `icon` or `sign`. Also for two columns.
    #[serde(alias = "columns", alias = "boxes", alias = "two_columns")]
    Cards(Items),
    /// One after the other: 2 to 7 `items` with `head` and `text`; `style`
    /// is "path", "arrows" or "stairs".
    #[serde(alias = "process")]
    Steps(Items),
    /// 1 to 6 `items` with a `value` in large letters and its meaning as
    /// `text`; `style` "down" puts them below each other.
    Numbers(Items),
    /// 2 to 8 `items` with `date`, `head` and `text` along a line.
    #[serde(alias = "time_line")]
    Timeline(Items),
    /// Work over time.
    #[serde(alias = "gantt")]
    Plan(Plan),
    /// Below each other: up to 9 `items` with `head`, `text` and an `icon`
    /// or a `sign`, such as a time.
    #[serde(alias = "agenda")]
    List(Items),
    /// 3 to 6 `items` that lead to each other; `middle` stands in between.
    #[serde(alias = "cycle")]
    Circle(Items),
    /// Boxes of different sizes in a grid of four columns, for figures and
    /// charts on one page: up to 10 `items`, each with a `value` and `text`,
    /// a `chart` below a `head`, or `head` and `text`; `wide` 1 to 4, `high`
    /// 1 or 2.
    #[serde(alias = "dashboard", alias = "bento")]
    Board(Items),
    Table(Table),
    Chart(Chart),
    Quote(Quote),
    /// The place of a picture, with what it is to show.
    Picture(Picture),
}

/// One entry. Each kind of block takes what it needs of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    #[serde(
        alias = "title",
        alias = "name",
        deserialize_with = "words",
        skip_serializing_if = "String::is_empty"
    )]
    pub head: String,
    #[serde(
        alias = "label",
        alias = "description",
        deserialize_with = "words",
        skip_serializing_if = "String::is_empty"
    )]
    pub text: String,
    /// The name of an icon of Nexis, or a word for one.
    #[serde(deserialize_with = "words", skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Instead of an icon: a number, a letter, a time.
    #[serde(deserialize_with = "words", skip_serializing_if = "String::is_empty")]
    pub sign: String,
    #[serde(
        alias = "when",
        deserialize_with = "words",
        skip_serializing_if = "String::is_empty"
    )]
    pub date: String,
    #[serde(
        alias = "number",
        deserialize_with = "words",
        skip_serializing_if = "String::is_empty"
    )]
    pub value: String,
    /// On a board: how many of the four columns it takes, and of the rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wide: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    /// On a board: filled with the accent. For the one that matters most.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strong: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<Chart>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Items {
    pub items: Vec<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<usize>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub style: String,
    #[serde(deserialize_with = "words", skip_serializing_if = "String::is_empty")]
    pub middle: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    /// The columns, such as months: up to 12.
    #[serde(deserialize_with = "many_words")]
    pub periods: Vec<String>,
    /// Up to 8.
    #[serde(alias = "tasks")]
    pub rows: Vec<PlanRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanRow {
    #[serde(alias = "head", deserialize_with = "words")]
    pub name: String,
    pub bars: Vec<Bar>,
}

/// Work from one period to another, counted from 1.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    #[serde(alias = "head", alias = "name", deserialize_with = "words")]
    pub text: String,
    pub from: f64,
    pub to: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    /// The first has the names of the columns. Up to 12 rows of 8.
    #[serde(deserialize_with = "grid")]
    pub rows: Vec<Vec<String>>,
    /// The last row is a sum.
    pub total: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chart {
    /// "col", "stacked", "bar", "line", "area", "pie" or "doughnut".
    #[serde(rename = "type")]
    pub kind: String,
    /// What the numbers belong to: up to 40.
    #[serde(deserialize_with = "many_words")]
    pub names: Vec<String>,
    /// Up to 6.
    pub series: Vec<Series>,
    /// Whether the numbers stand at the bars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<bool>,
    /// Whether there is an axis with numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<bool>,
    /// As in Excel: "#,##0", "0%".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub format: String,
    /// Every bar has a color of its own.
    pub many: bool,
    /// Where the numbers come from.
    #[serde(deserialize_with = "words", skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Drawn in a small box.
    #[serde(skip)]
    pub(super) small: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Series {
    #[serde(deserialize_with = "words")]
    pub name: String,
    #[serde(alias = "data", deserialize_with = "figures")]
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quote {
    #[serde(deserialize_with = "words")]
    pub text: String,
    /// Who said it.
    #[serde(alias = "author", deserialize_with = "words")]
    pub by: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    #[serde(alias = "caption", deserialize_with = "words")]
    pub text: String,
}

/// A long figure as the number alone and the words behind it: "38 lakh
/// rupees" is 38, in lakh rupees. `None` when it is good as it is.
fn split_figure(value: &str) -> Option<(String, String)> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let digits = |w: &str| w.chars().any(char::is_numeric);
    let mut end = words.iter().position(|w| digits(w))? + 1;
    // Before it only a currency or a sign.
    if end > 2 || end == 2 && words[0].chars().count() > 4 {
        return None;
    }
    let sign = |w: &str| ["%", "\u{2030}", "°C", "°"].contains(&w);
    let joins = |w: &str| ["of", "to", "out", "-", "–", "—", "/", ":", "x", "×"].contains(&w);
    loop {
        let rest = &words[end..];
        end += match rest {
            [w, ..] if sign(w) => 1,
            // The next digits of a number written with spaces.
            [w, ..] if w.chars().all(char::is_numeric) && w.chars().count() == 3 => 1,
            ["out", "of", n, ..] if digits(n) => 3,
            [w, n, ..] if joins(w) && digits(n) => 2,
            _ => break,
        };
    }
    (end < words.len()).then(|| (words[..end].join(" "), words[end..].join(" ")))
}

/// Words that belong to one figure: what goes on small stands in the same
/// line.
fn with_words(first: &str, next: &str) -> String {
    let goes_on = next.chars().next().is_some_and(char::is_lowercase);
    match (first.is_empty(), next.is_empty()) {
        (true, _) => next.to_owned(),
        (_, true) => first.to_owned(),
        _ if goes_on => format!("{first} {next}"),
        _ => format!("{first}\n{next}"),
    }
}

/// Text without a bracket at its end that nothing opened.
fn closed(text: &str) -> String {
    let mut text = text.trim();
    for (open, close) in [('{', '}'), ('[', ']'), ('(', ')')] {
        while text.ends_with(close) && text.matches(close).count() > text.matches(open).count() {
            text = text[..text.len() - close.len_utf8()].trim_end();
        }
    }
    text.to_owned()
}

impl Block {
    /// Puts figures in order: the number large, all words beside it. Tells
    /// which of them have no words.
    pub fn tidy(&mut self) -> Vec<String> {
        let (items, alone) = match self {
            Block::Numbers(s) => (&mut s.items, true),
            Block::Board(s) => (&mut s.items, false),
            Block::Timeline(s) => {
                let silent = |i: &&Item| i.head.trim().is_empty() && i.text.trim().is_empty();
                let when = |i: &Item| match i.date.trim() {
                    "" => i.value.trim().to_owned(),
                    date => date.to_owned(),
                };
                let tell = |i: &Item| {
                    format!(
                        "The time \u{201c}{}\u{201d} has no words that say what happens then. Send the slide again with a head for it, such as {{\"date\": \"5:30\", \"head\": \"Lamps are lit\"}}.",
                        when(i)
                    )
                };
                return s.items.iter().filter(silent).map(tell).collect();
            }
            _ => return Vec::new(),
        };
        let mut bare = Vec::new();
        for item in items {
            item.value = closed(&item.value);
            if alone {
                // Only the number and one text are shown.
                let head = std::mem::take(&mut item.head);
                match item.value.trim().is_empty() {
                    true => item.value = head,
                    false => item.text = with_words(head.trim(), item.text.trim()),
                }
            }
            if let Some((figure, rest)) = split_figure(&item.value) {
                item.value = figure;
                item.text = with_words(&rest, item.text.trim());
            }
            if alone && !item.value.is_empty() && item.text.trim().is_empty() {
                bare.push(format!(
                    "The number \u{201c}{}\u{201d} has no words that say what it is. Send the slide again with a text for it, such as {{\"value\": \"38\", \"text\": \"lakh rupees in Q4\"}}.",
                    item.value
                ));
            }
        }
        bare
    }

    /// What a block without contents needs, as an example in JSON; `None`
    /// when there is something to show.
    pub fn lacks(&self) -> Option<&'static str> {
        let none = |s: &Items| {
            let empty = |i: &Item| {
                let words = [&i.head, &i.text, &i.date, &i.value, &i.icon, &i.sign];
                i.chart.is_none() && words.iter().all(|w| w.trim().is_empty())
            };
            s.items.iter().all(empty)
        };
        match self {
            Block::Cards(s) if none(s) => Some(
                r#"{"kind": "cards", "items": [{"head": "Lodge trek", "text": "8 days, a bed every night"}, {"head": "Camp trek", "text": "11 days in tents"}]}"#,
            ),
            Block::Steps(s) | Block::List(s) | Block::Circle(s) if none(s) => Some(
                r#"{"kind": "steps", "items": [{"head": "Dig", "text": "Twice as wide as the roots"}, {"head": "Plant", "text": "Level with the soil"}]}"#,
            ),
            Block::Timeline(s) if none(s) => Some(
                r#"{"kind": "timeline", "items": [{"date": "May", "head": "Start"}, {"date": "June", "head": "First guests"}]}"#,
            ),
            Block::Numbers(s) | Block::Board(s) if none(s) => Some(
                r#"{"kind": "numbers", "items": [{"value": "38", "text": "lakh rupees in Q4"}, {"value": "90 %", "text": "more than in Q1"}]}"#,
            ),
            Block::Chart(s) if s.series.iter().all(|x| x.values.is_empty()) => Some(
                r#"{"kind": "chart", "type": "col", "names": ["Q1", "Q2"], "series": [{"name": "Sales", "values": [20, 24]}]}"#,
            ),
            Block::Table(s) if s.rows.iter().flatten().all(|c| c.trim().is_empty()) => {
                Some(r#"{"kind": "table", "rows": [["Quarter", "Sales"], ["Q1", "20"]]}"#)
            }
            Block::Plan(s) if s.rows.is_empty() => Some(
                r#"{"kind": "plan", "periods": ["May", "June"], "tasks": [{"name": "Build", "bars": [{"from": 1, "to": 2}]}]}"#,
            ),
            Block::Quote(s) if s.text.trim().is_empty() => {
                Some(r#"{"kind": "quote", "text": "What was said", "by": "Who said it"}"#)
            }
            _ => None,
        }
    }

    /// What went wrong is noted in `d`.
    pub(super) fn draw(&self, d: &mut Draw, at: Box4) {
        match self {
            Block::Cards(s) => cards(d, s, at),
            Block::Steps(s) => steps(d, s, at),
            Block::Numbers(s) => numbers(d, s, at),
            Block::Timeline(s) => timeline(d, s, at),
            Block::Plan(s) => plan(d, s, at),
            Block::List(s) => list(d, s, at),
            Block::Circle(s) => circle(d, s, at),
            Block::Board(s) => board(d, s, at),
            Block::Table(s) => table(d, s, at),
            Block::Chart(s) => chart(d, s, at),
            Block::Quote(s) => quote(d, s, at),
            Block::Picture(s) => picture(d, s, at),
        }
    }
}

// ---- What they share ----

/// The first `most` of them.
fn first<'a, T>(d: &mut Draw, all: &'a [T], most: usize, what: &str) -> &'a [T] {
    if all.len() > most {
        d.note(format!(
            "Only the first {most} of {} {what} are shown.",
            all.len()
        ));
    }
    &all[..all.len().min(most)]
}

/// Less than this is no width for a card or a step, in pixels of a slide of
/// 1280.
const NARROW: f64 = 140.0;

struct Room {
    w: f64,
    h: f64,
    /// The size to begin with.
    size: f64,
    head: bool,
    bold: bool,
    gap: f64,
    /// Words are not broken.
    whole: bool,
}

impl Room {
    fn text(w: f64, h: f64, size: f64) -> Room {
        Room {
            w,
            h,
            size,
            head: false,
            bold: false,
            gap: 0.0,
            whole: false,
        }
    }

    /// For headings and numbers, whose words are not broken.
    fn head(w: f64, h: f64, size: f64) -> Room {
        Room {
            head: true,
            bold: true,
            whole: true,
            ..Room::text(w, h, size)
        }
    }

    fn bold(self) -> Room {
        Room { bold: true, ..self }
    }

    fn gap(self, gap: f64) -> Room {
        Room { gap, ..self }
    }

    /// The size at which all of these stay in the room, and the height of the
    /// highest one.
    fn fit<'a>(&self, d: &mut Draw, all: impl Iterator<Item = &'a str> + Clone) -> (f64, f64) {
        let style = d.style;
        let face = if self.head { &style.head } else { &style.body };
        let set = measure::Set {
            face,
            bold: self.bold,
            line: 1.0,
            gap: self.gap,
        };
        let highest = |size: f64| {
            all.clone()
                .map(|t| tall(t, self.w, size, set))
                .fold(0.0, f64::max)
        };
        let longest = |size: f64| {
            all.clone()
                .flat_map(str::split_whitespace)
                .map(|w| wide(w, face, self.bold) * size * PX)
                .fold(0.0, f64::max)
        };
        // Smaller letters go before a broken word, also in a text.
        let whole = |size: f64| longest(size) <= self.w - 4.0 || !self.whole && size <= 14.0;
        let fits = |size: f64| highest(size) <= self.h && whole(size);
        let mut size = self.size;
        while size > LEAST && !fits(size) {
            size -= 1.0;
        }
        let high = highest(size);
        if !fits(size) {
            let long = all.clone().max_by_key(|t| t.len()).unwrap_or_default();
            let begin: String = long.chars().take(40).collect();
            d.note(format!(
                "Too much text, it does not fit: \u{201c}{begin}\u{201d}."
            ));
        } else if size < SMALL && high > 0.0 {
            d.note(format!(
                "Some text is only {size} points large; fewer words would make it larger."
            ));
        }
        (size, high)
    }
}

fn heading<'a>(d: &Draw, text: &'a str, size: f64, color: Spec) -> Words<'a> {
    Words {
        head: true,
        bold: d.style.look.bold.then_some(true),
        name: "Heading",
        ..Words::new(text, size, color)
    }
}

/// 1, 2, 3 in the script of the presentation.
fn figure(d: &Draw, n: usize) -> String {
    let n = n.to_string();
    if !d.style.is_nepali() {
        return n;
    }
    let deva = |c: char| {
        let digit = c.to_digit(10).unwrap_or(0);
        char::from_u32(0x966 + digit).unwrap_or(c)
    };
    n.chars().map(deva).collect()
}

/// The box of this design; gives the color of letters on it.
fn panel(d: &mut Draw, at: Box4, i: usize) -> Spec {
    let look = &d.style.look;
    let a = d.style.accent(i);
    let (fill, ink) = match look.fill.as_str() {
        "none" => return c("text"),
        "solid" => (Some(a), d.style.on(a)),
        "outline" => (None, c("text")),
        "tint" => (Some(a.see_through(14)), c("text")),
        _ => (Some(d.soft()), c("text")),
    };
    let outlined = look.fill == "outline";
    let line = match (outlined, look.line) {
        (true, w) => Some(Line::new(a, if w > 0.0 { w } else { 1.5 })),
        (false, w) if w > 0.0 => Some(Line::new(c("text@22"), w)),
        _ => None,
    };
    let (corner, shadow) = (look.corner, look.shadow && !outlined);
    let p = Paint {
        fill: fill.map(Fill::One),
        line,
        shadow,
        name: "Box",
        ..Paint::default()
    };
    d.rect(at, corner, p);
    ink
}

/// The icon or number of a box. `solid` is the color of letters on a box
/// that is filled with an accent.
fn badge(d: &mut Draw, (x, y): (f64, f64), size: f64, item: &Item, i: usize, solid: Option<Spec>) {
    let accent = d.style.accent(i);
    let (a, mut ink) = match solid {
        Some(letters) => (letters, accent),
        None => (accent, d.style.on(accent)),
    };
    let r = size / 2.0;
    let number = figure(d, i + 1);
    let word = if item.sign.is_empty() {
        &number
    } else {
        &item.sign
    };
    let kind = d.style.look.icon.clone();
    match kind.as_str() {
        "plain" => {
            if item.icon.is_empty() || !d.icon(&item.icon, x, y, size * 0.86, a, 2.0) {
                let words = Words {
                    head: true,
                    anchor: Anchor::Middle,
                    name: "Number",
                    ..Words::new(word, size * 0.62, a)
                };
                d.text((x - r, y - r, size * 1.6, size), words);
            }
            return;
        }
        "square" => {
            let corner = d.style.look.corner.min(r);
            let p = Paint::fill(a, "Badge");
            d.rect((x - r, y - r, size, size), corner, p);
        }
        "ring" => {
            d.dot(x, y, r - 1.0, Paint::line(a, 2.5, "Badge"));
            ink = a;
        }
        _ => d.dot(x, y, r, Paint::fill(a, "Badge")),
    }
    if item.icon.is_empty() || !d.icon(&item.icon, x, y, size * 0.52, ink, 2.0) {
        // Longer signs are set smaller.
        let long = wide(word, &d.style.head, false).max(1.0);
        let words = Words {
            head: true,
            align: Align::Center,
            anchor: Anchor::Middle,
            wrap: false,
            name: "Number",
            ..Words::new(word, (size * 0.34).min(size * 0.62 / long).max(8.0), ink)
        };
        d.text((x - r, y - r, size, size), words);
    }
}

fn thin() -> Line {
    Line::new(c("text@25"), 1.0)
}

fn heads(items: &[Item]) -> impl Iterator<Item = &str> + Clone {
    items.iter().map(|i| i.head.as_str())
}

fn body(items: &[Item]) -> impl Iterator<Item = &str> + Clone {
    items.iter().map(|i| i.text.as_str())
}

// ---- The blocks ----

fn cards(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 8, "cards");
    let n = items.len();
    if n == 0 {
        return;
    }
    let look = d.style.look.clone();
    let usual = if n <= 4 { n } else { n.div_ceil(2) };
    let gap = 24.0;
    // Beside a text there may be no room for all of them in a row.
    let fit = (((w + gap) / (NARROW + gap)) as usize).max(1);
    let cols = s.columns.unwrap_or(usual).clamp(1, n).min(fit);
    // Four go two by two, not three and one.
    let cols = if n == 4 && fit == 3 { 2 } else { cols };
    let rows = n.div_ceil(cols);
    let cw = (w - gap * (cols - 1) as f64) / cols as f64;
    let room = (h - gap * (rows - 1) as f64) / rows as f64;
    let boxed = look.fill != "none";
    let pad = if boxed { 26.0 } else { 4.0 };
    let signed = items
        .iter()
        .any(|i| !i.icon.is_empty() || !i.sign.is_empty());
    let side = rows > 1 && cw > 300.0;
    let large = cols < 4 && rows == 1;
    let mark = match (signed, large) {
        (false, _) => 0.0,
        (true, true) => 72.0,
        (true, false) if rows > 1 => 56.0,
        (true, false) => 60.0,
    };
    let left = if side && signed { mark + 16.0 } else { 0.0 };
    let top = if side || !signed { 0.0 } else { mark + 18.0 };
    let iw = (cw - 2.0 * pad - left).max(20.0);
    let free = room - 2.0 * pad - top;
    let big = match rows {
        1 if large => 28.0,
        1 => 24.0,
        _ => 20.0,
    };
    let (hs, hh) = Room::head(iw, free * 0.4, big).fit(d, heads(items));
    let size = match rows {
        1 if large => 24.0,
        1 => 22.0,
        _ => 18.0,
    };
    let (ts, th) = Room::text(iw, free - hh - 8.0, size)
        .gap(4.0)
        .fit(d, body(items));
    let need = (2.0 * pad + top + hh + 8.0 + th).max(mark + 2.0 * pad);
    let least = if rows == 1 && boxed { h * 0.4 } else { 0.0 };
    let ch = room.min((need + 14.0).max(least));
    let spare = h - ch * rows as f64 - gap * (rows - 1) as f64;
    let y = y + spare * if boxed { 0.25 } else { 0.35 };
    let solid = look.fill == "solid";
    for (i, item) in items.iter().enumerate() {
        let px = x + (i % cols) as f64 * (cw + gap);
        let py = y + (i / cols) as f64 * (ch + gap);
        let ink = panel(d, (px, py, cw, ch), i);
        if look.strip {
            let p = Paint::fill(d.style.accent(i), "Strip");
            d.rect((px, py, cw, 6.0), 0.0, p);
        }
        if signed {
            let at = (px + pad + mark / 2.0, py + pad + mark / 2.0);
            badge(d, at, mark, item, i, solid.then_some(ink));
        }
        let (tx, ty) = (px + pad + left, py + pad + top);
        let words = heading(d, &item.head, hs, ink);
        d.text((tx, ty, iw, hh), words);
        if !item.text.is_empty() {
            let high = th.max(ch - 2.0 * pad - top - hh - 8.0);
            let words = Words {
                after: 4.0,
                ..Words::new(&item.text, ts, ink)
            };
            d.text((tx, ty + hh + 8.0, iw, high), words);
        }
    }
}

fn steps(d: &mut Draw, s: &Items, at: Box4) {
    let items = first(d, &s.items, 7, "steps");
    if items.is_empty() {
        return;
    }
    // Too narrow to stand side by side: one below the other, with numbers.
    if items.len() > 1 && at.2 / (items.len() as f64) < NARROW {
        let numbered = items.iter().enumerate().map(|(i, item)| Item {
            sign: figure(d, i + 1),
            icon: String::new(),
            ..item.clone()
        });
        let down = Items {
            items: numbered.collect(),
            ..Items::default()
        };
        return list(d, &down, at);
    }
    let style = match s.style.as_str() {
        "path" | "arrows" | "stairs" => s.style.clone(),
        _ => d.style.look.steps.clone(),
    };
    match style.as_str() {
        "stairs" => stairs(d, items, at),
        "arrows" => arrows(d, items, at),
        _ => path(d, items, at),
    }
}

fn stairs(d: &mut Draw, items: &[Item], (x, y, w, h): Box4) {
    let n = items.len();
    let gap = 14.0;
    let cw = (w - gap * (n - 1) as f64) / n as f64;
    let iw = cw - 32.0;
    let low = h * 0.52;
    let (hs, hh) = Room::head(iw, 70.0, 22.0).fit(d, heads(items));
    let room = (low - hh - 70.0).max(20.0);
    let (ts, th) = Room::text(iw, room, 18.0).fit(d, body(items));
    for (i, item) in items.iter().enumerate() {
        let a = d.style.accent(i);
        let ch = low + (h - low) * i as f64 / (n.max(2) - 1) as f64;
        let (px, py) = (x + i as f64 * (cw + gap), y + h - ch);
        d.rect((px, py, cw, ch), 0.0, Paint::fill(a, "Step"));
        let ink = d.style.on(a);
        let number = match item.sign.as_str() {
            "" => figure(d, i + 1),
            sign => sign.to_owned(),
        };
        let words = Words {
            head: true,
            name: "Number",
            ..Words::new(&number, 24.0, ink)
        };
        d.text((px + 16.0, py + 12.0, iw, 40.0), words);
        let words = heading(d, &item.head, hs, ink);
        d.text((px + 16.0, py + 56.0, iw, hh), words);
        if !item.text.is_empty() {
            let at = (px + 16.0, py + 60.0 + hh, iw, th.max(20.0));
            d.text(at, Words::new(&item.text, ts, ink));
        }
    }
}

fn arrows(d: &mut Draw, items: &[Item], (x, y, w, h): Box4) {
    let n = items.len();
    let cw = w / n as f64;
    let high = 96.0f64.min(h * 0.5);
    let (hs, _) = Room::head(cw - 78.0, high - 14.0, 22.0).fit(d, heads(items));
    let room = (h - high - 40.0).max(20.0);
    let (ts, th) = Room::text(cw - 32.0, room, 20.0)
        .gap(4.0)
        .fit(d, body(items));
    let top = y + ((h - high - 24.0 - th) * 0.36).max(0.0);
    for (i, item) in items.iter().enumerate() {
        let a = d.style.accent(i);
        let left = x + i as f64 * cw;
        let (form, inside) = match i {
            0 => ("homePlate", 18.0),
            _ => ("chevron", 36.0),
        };
        let wider = if i + 1 < n { 12.0 } else { 0.0 };
        let words = Words {
            anchor: Anchor::Middle,
            pad: [inside, 4.0, 26.0, 4.0],
            ..heading(d, &item.head, hs, d.style.on(a))
        };
        let p = Paint {
            words: Some(words),
            ..Paint::fill(a, "Step")
        };
        d.shape(form, (left, top, cw + wider, high), &[30_000.0], p);
        if !item.text.is_empty() {
            let words = Words {
                after: 4.0,
                ..Words::new(&item.text, ts, c("text"))
            };
            d.text((left + 16.0, top + high + 24.0, cw - 32.0, th), words);
        }
    }
}

fn path(d: &mut Draw, items: &[Item], (x, y, w, h): Box4) {
    let n = items.len();
    let cw = w / n as f64;
    let r = 46.0f64.min(cw * 0.36).min(h * 0.16);
    let iw = cw - 24.0;
    let (hs, hh) = Room::head(iw, 80.0, 24.0).fit(d, heads(items));
    let size = if n < 5 { 21.0 } else { 18.0 };
    let room = (h - 2.0 * r - 40.0 - hh).max(20.0);
    let (ts, th) = Room::text(iw, room, size).gap(4.0).fit(d, body(items));
    let top = y + ((h - 2.0 * r - 32.0 - hh - th) * 0.42).max(0.0);
    let line = Line {
        dash: d.style.look.dashed.then_some("dash"),
        ..Line::new(c("text@40"), 2.5)
    };
    if n > 1 {
        let (from, to) = (x + cw / 2.0, x + w - cw / 2.0);
        d.line((from, top + r), (to, top + r), line);
    }
    for (i, item) in items.iter().enumerate() {
        let cx = x + cw * (i as f64 + 0.5);
        // The line stops before the sign.
        d.dot(cx, top + r, r + 6.0, Paint::fill(c("back"), "Gap"));
        badge(d, (cx, top + r), 2.0 * r, item, i, None);
        let (left, below) = (cx - cw / 2.0 + 12.0, top + 2.0 * r + 20.0);
        let words = heading(d, &item.head, hs, c("text")).aligned(Align::Center);
        d.text((left, below, iw, hh), words);
        if !item.text.is_empty() {
            let words = Words::new(&item.text, ts, c("text")).aligned(Align::Center);
            d.text((left, below + 6.0 + hh, iw, th), words);
        }
    }
}

fn numbers(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 6, "numbers");
    let n = items.len();
    if n == 0 {
        return;
    }
    let values = items.iter().map(|i| match i.value.is_empty() {
        true => i.head.as_str(),
        false => i.value.as_str(),
    });
    let value = |text, size, color| Words {
        head: true,
        anchor: Anchor::Middle,
        name: "Value",
        ..Words::new(text, size, color)
    };
    if s.style == "down" || n > 1 && (w < 480.0 || w / (n as f64) < NARROW) {
        let rh = h / n as f64;
        let (size, _) = Room::head(w * 0.34, rh * 0.8, 48.0).fit(d, values.clone());
        let (ts, _) = Room::text(w * 0.6, rh - 14.0, 20.0).fit(d, body(items));
        let inks = d.same_ink(n, (x, y, w * 0.34, h), size, false);
        for (i, (item, v)) in items.iter().zip(values).enumerate() {
            let py = y + i as f64 * rh;
            if i > 0 {
                d.line((x, py), (x + w, py), thin());
            }
            d.text((x, py, w * 0.36, rh), value(v, size, inks[i]));
            let words = Words {
                anchor: Anchor::Middle,
                ..Words::new(&item.text, ts, c("text"))
            };
            d.text((x + w * 0.38, py, w * 0.6, rh), words);
        }
        return;
    }
    let gap = 24.0;
    let cw = (w - gap * (n - 1) as f64) / n as f64;
    let boxed = d.style.look.fill != "none";
    let pad = if boxed { 22.0 } else { 6.0 };
    let iw = cw - 2.0 * pad;
    let (big, small) = match n {
        1..=3 => (60.0, 24.0),
        4 => (48.0, 22.0),
        _ => (40.0, 18.0),
    };
    let (size, vh) = Room::head(iw, h * 0.55, big).fit(d, values.clone());
    let (ts, th) = Room::text(iw, h - vh - 2.0 * pad, small).fit(d, body(items));
    let least = if boxed { h * 0.4 } else { 0.0 };
    let ch = h.min((vh + th + 2.0 * pad + 12.0).max(least));
    let y = y + (h - ch) * 0.36;
    let solid = d.style.look.fill == "solid";
    for (i, (item, v)) in items.iter().zip(values).enumerate() {
        let px = x + i as f64 * (cw + gap);
        let ink = panel(d, (px, y, cw, ch), i);
        if !boxed && i > 0 {
            let at = px - gap / 2.0;
            d.line((at, y + 8.0), (at, y + ch - 8.0), thin());
        }
        let at = (px + pad, y + pad, iw, vh);
        let color = match solid {
            true => ink,
            false => d.same_ink(n, at, size, false)[i],
        };
        d.text(at, value(v, size, color));
        if !item.text.is_empty() {
            let at = (px + pad, y + pad + vh + 4.0, iw, th + 6.0);
            d.text(at, Words::new(&item.text, ts, ink));
        }
    }
}

fn timeline(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 8, "dates");
    let n = items.len();
    if n == 0 {
        return;
    }
    let cw = w / n as f64;
    // Many stand above and below in turn.
    let both = n > 4;
    let tw = cw * if both { 1.7 } else { 1.0 } - 24.0;
    let room = match both {
        true => h / 2.0 - 34.0,
        false => h * 0.72 - 40.0,
    };
    let (small, medium, large) = match both {
        true => (18.0, 18.0, 22.0),
        false => (21.0, 22.0, 26.0),
    };
    let dates = items.iter().map(|i| i.date.as_str());
    let (ds, dh) = Room::text(tw, 44.0, medium).bold().fit(d, dates);
    let (hs, hh) = Room::head(tw, 84.0, large).fit(d, heads(items));
    let left = (room - dh - hh - 10.0).max(16.0);
    let (ts, th) = Room::text(tw, left, small).fit(d, body(items));
    let mid = y + h * if both { 0.5 } else { 0.28 };
    let main = d.style.main();
    let inks = d.same_ink(n, (x, y, w, h), ds, true);
    d.rect((x, mid - 3.0, w, 6.0), 0.0, Paint::fill(main, "Time line"));
    for (i, item) in items.iter().enumerate() {
        let a = d.style.accent(i);
        let up = both && i % 2 == 0;
        let cx = x + cw * i as f64 + if both { cw / 2.0 } else { 14.0 };
        let p = Paint {
            line: Some(Line::new(a, 6.0)),
            ..Paint::fill(c("back"), "Date")
        };
        d.dot(cx, mid, 13.0, p);
        let (left, align) = match both {
            false => (cx - 14.0, Align::Left),
            true if cx - tw / 2.0 < x => (x, Align::Left),
            true if cx + tw / 2.0 > x + w => (x + w - tw, Align::Right),
            true => (cx - tw / 2.0, Align::Center),
        };
        let top = match up {
            true => mid - 32.0 - dh - hh - th,
            false => mid + 26.0,
        };
        if both {
            let way = if up { -1.0 } else { 1.0 };
            let line = Line::new(a, 2.0);
            d.line((cx, mid + 13.0 * way), (cx, mid + 24.0 * way), line);
        }
        let words = Words {
            bold: Some(true),
            name: "Date",
            align,
            ..Words::new(&item.date, ds, inks[i])
        };
        d.text((left, top, tw, dh), words);
        let words = heading(d, &item.head, hs, c("text")).aligned(align);
        d.text((left, top + dh, tw, hh), words);
        if !item.text.is_empty() {
            let words = Words::new(&item.text, ts, c("text")).aligned(align);
            d.text((left, top + dh + hh + 4.0, tw, th), words);
        }
    }
}

fn plan(d: &mut Draw, s: &Plan, (x, y, w, h): Box4) {
    let periods = first(d, &s.periods, 12, "periods");
    let rows = first(d, &s.rows, 8, "rows");
    if periods.is_empty() || rows.is_empty() {
        return;
    }
    let n = periods.len();
    let side = 200.0f64.min(w * 0.2);
    let cw = (w - side) / n as f64;
    let head = 44.0;
    let rh = 96.0f64.min((h - head) / rows.len() as f64);
    let names = rows.iter().map(|r| r.name.as_str());
    let (ns, _) = Room::text(side - 16.0, rh - 8.0, 16.0).bold().fit(d, names);
    // From 1 in the recipe, from 0 here.
    let span = |b: &Bar| {
        let place = |v: f64| (v.clamp(1.0, n as f64) - 1.0) as usize;
        let (a, z) = (place(b.from), place(b.to.max(b.from)));
        (a, z)
    };
    let mut size = 17.0;
    for b in rows.iter().flat_map(|r| &r.bars) {
        let (a, z) = span(b);
        let room = Room {
            whole: true,
            ..Room::text((z - a + 1) as f64 * cw - 30.0, rh - 22.0, size)
        };
        let (fits, _) = room.fit(d, std::iter::once(b.text.as_str()));
        size = fits.min(size);
    }
    let high = head + rh * rows.len() as f64;
    for (i, p) in periods.iter().enumerate() {
        let px = x + side + i as f64 * cw;
        if i % 2 == 0 {
            d.rect((px, y, cw, high), 0.0, Paint::fill(d.soft(), "Column"));
        }
        let words = Words {
            align: Align::Center,
            anchor: Anchor::Middle,
            bold: Some(true),
            name: "Period",
            ..Words::new(p, if cw > 70.0 { 15.0 } else { 13.0 }, c("text"))
        };
        d.text((px, y, cw, head), words);
    }
    for (r, row) in rows.iter().enumerate() {
        let py = y + head + r as f64 * rh;
        let a = d.style.accent(r);
        d.line((x, py), (x + w, py), thin());
        let words = Words {
            anchor: Anchor::Middle,
            bold: Some(true),
            name: "Work",
            ..Words::new(&row.name, ns, c("text"))
        };
        d.text((x, py, side - 16.0, rh), words);
        for b in first(d, &row.bars, 12, "bars") {
            let (from, to) = span(b);
            let at = (
                x + side + from as f64 * cw + 6.0,
                py + 9.0,
                (to - from + 1) as f64 * cw - 12.0,
                rh - 18.0,
            );
            let words = Words {
                anchor: Anchor::Middle,
                pad: [12.0, 2.0, 8.0, 2.0],
                ..Words::new(&b.text, size, d.style.on(a))
            };
            let p = Paint {
                words: Some(words),
                ..Paint::fill(a, "Task")
            };
            d.rect(at, d.style.look.corner, p);
        }
    }
}

fn list(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 9, "entries");
    let n = items.len();
    if n == 0 {
        return;
    }
    let wants = s.columns.unwrap_or(1).clamp(1, 2);
    let cols = if n > 5 && w > 700.0 { 2 } else { wants };
    let rows = n.div_ceil(cols);
    let cw = (w - 48.0 * (cols - 1) as f64) / cols as f64;
    let rh = 132.0f64.min(h / rows as f64);
    let signed = items.iter().any(|i| !i.sign.is_empty());
    let marked = signed || items.iter().any(|i| !i.icon.is_empty());
    let mut size = 22.0;
    if signed {
        let signs = items.iter().map(|i| i.sign.as_str());
        size = Room::head(118.0, rh, 22.0).fit(d, signs).0;
    }
    let side = match (marked, signed) {
        (false, _) => 0.0,
        (true, true) => 130.0,
        (true, false) => 76.0,
    };
    let tw = cw - side;
    // Sentences without headings may be as large as those.
    let bare = heads(items).all(|h| h.trim().is_empty());
    let (hs, hh) = match bare {
        true => (0.0, 0.0),
        false => Room::head(tw, rh * 0.5, 23.0).fit(d, heads(items)),
    };
    let most = if bare { 27.0 } else { 19.0 };
    let (ts, th) = Room::text(tw, rh - hh - 12.0, most).fit(d, body(items));
    let inks = d.same_ink(n, (x, y, w, h), size, true);
    for (i, item) in items.iter().enumerate() {
        let px = x + (i / rows) as f64 * (cw + 48.0);
        let py = y + (i % rows) as f64 * rh;
        if i % rows > 0 {
            d.line((px, py), (px + cw, py), thin());
        }
        if signed {
            let words = Words {
                head: true,
                anchor: Anchor::Middle,
                name: "Sign",
                ..Words::new(&item.sign, size, inks[i])
            };
            d.text((px, py, 122.0, rh), words);
        } else if marked {
            let size = 60.0f64.min(rh - 14.0);
            badge(d, (px + 28.0, py + rh / 2.0), size, item, i, None);
        }
        let used = hh + if th > 0.0 { th + 2.0 } else { 0.0 };
        let top = py + (rh - used) / 2.0;
        let words = Words {
            anchor: if th > 0.0 {
                Anchor::Bottom
            } else {
                Anchor::Middle
            },
            ..heading(d, &item.head, hs, c("text"))
        };
        d.text((px + side, top, tw, hh), words);
        if !item.text.is_empty() {
            let at = (px + side, top + hh + 2.0, tw, th);
            d.text(at, Words::new(&item.text, ts, c("text")));
        }
    }
}

fn circle(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 6, "entries");
    let n = items.len();
    if n == 0 {
        return;
    }
    let (bw, bh) = (330.0f64.min(w * 0.31), 138.0f64.min(h * 0.31));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (rx, ry) = ((w - bw) / 2.0, (h - bh) / 2.0);
    let (hs, hh) = Room::head(bw - 32.0, bh * 0.42, 21.0).fit(d, heads(items));
    let (ts, th) = Room::text(bw - 28.0, bh - hh - 18.0, 18.0).fit(d, body(items));
    let place = |i: f64, far: f64| {
        let a = (360.0 * i / n as f64 - 90.0).to_radians();
        (cx + rx * far * a.cos(), cy + ry * far * a.sin())
    };
    let at: Vec<(f64, f64)> = (0..n).map(|i| place(i as f64, 1.0)).collect();
    for i in 0..n {
        if n == 1 {
            break;
        }
        let (px, py) = place(i as f64 + 0.5, 0.98);
        let (p, q) = (at[i], at[(i + 1) % n]);
        let p = Paint {
            turn: (q.1 - p.1).atan2(q.0 - p.0).to_degrees(),
            ..Paint::fill(d.style.accent(i), "Arrow")
        };
        let form = [44_000.0, 52_000.0];
        d.shape("rightArrow", (px - 26.0, py - 18.0, 52.0, 36.0), &form, p);
    }
    for (i, (item, (px, py))) in items.iter().zip(&at).enumerate() {
        let a = d.style.accent(i);
        let ink = d.style.on(a);
        let left = px - bw / 2.0;
        let corner = d.style.look.corner;
        d.rect((left, py - bh / 2.0, bw, bh), corner, Paint::fill(a, "Box"));
        let top = py - (hh + th + 2.0) / 2.0;
        let words = heading(d, &item.head, hs, ink).aligned(Align::Center);
        d.text((left + 16.0, top, bw - 32.0, hh), words);
        if !item.text.is_empty() {
            let words = Words::new(&item.text, ts, ink).aligned(Align::Center);
            d.text((left + 14.0, top + hh + 2.0, bw - 28.0, th), words);
        }
    }
    let mw = 300.0f64.min(w - 2.0 * bw - 60.0);
    if !s.middle.is_empty() && mw > 60.0 {
        let middle = std::iter::once(s.middle.as_str());
        let (size, _) = Room::head(mw, 100.0, 22.0).fit(d, middle);
        let words = Words {
            anchor: Anchor::Middle,
            name: "Middle",
            ..heading(d, &s.middle, size, c("text")).aligned(Align::Center)
        };
        d.text((cx - mw / 2.0, cy - 50.0, mw, 100.0), words);
    }
}

/// Where each item of a board goes: row, column, width, height.
fn packed(items: &[Item]) -> Vec<(usize, usize, usize, usize)> {
    let mut taken: Vec<[bool; 4]> = Vec::new();
    let part = |v: Option<f64>, most: f64| {
        let v = v.filter(|v| v.is_finite()).unwrap_or(1.0);
        v.round().clamp(1.0, most) as usize
    };
    let mut out = Vec::new();
    for item in items {
        let (w, h) = (part(item.wide, 4.0), part(item.high, 2.0));
        let mut at = 0;
        let (r, k) = loop {
            let (r, k) = (at / 4, at % 4);
            while taken.len() < r + h {
                taken.push([false; 4]);
            }
            let rows = &taken[r..r + h];
            if k + w <= 4 && rows.iter().all(|t| t[k..k + w].iter().all(|v| !v)) {
                break (r, k);
            }
            at += 1;
        };
        for t in &mut taken[r..r + h] {
            t[k..k + w].fill(true);
        }
        out.push((r, k, w, h));
    }
    out
}

fn board(d: &mut Draw, s: &Items, (x, y, w, h): Box4) {
    let items = first(d, &s.items, 10, "boxes");
    if items.is_empty() {
        return;
    }
    let places = packed(items);
    let rows = places.iter().map(|p| p.0 + p.3).max().unwrap_or(1);
    let (gap, pad) = (18.0, 20.0);
    let cw = (w - 3.0 * gap) / 4.0;
    let rh = 260.0f64.min((h - gap * (rows - 1) as f64) / rows as f64);
    // The room inside of a box.
    let inner = |p: &(usize, usize, usize, usize)| {
        let long = |n: usize, one: f64| n as f64 * (one + gap) - gap - 2.0 * pad;
        (long(p.2, cw).max(20.0), long(p.3, rh).max(16.0))
    };
    let (mut hs, mut vs) = (18.0f64, 44.0f64);
    for (item, p) in items.iter().zip(&places) {
        let (iw, ih) = inner(p);
        let once = |t| std::iter::once(t);
        if !item.head.is_empty() {
            let room = Room::head(iw, 52.0, hs);
            hs = hs.min(room.fit(d, once(item.head.as_str())).0);
        }
        if !item.value.is_empty() {
            let room = Room::head(iw, ih * 0.5, vs);
            vs = vs.min(room.fit(d, once(item.value.as_str())).0);
        }
    }
    let head = d.style.head.clone();
    let high = |t: &str, iw: f64, size: f64, more: f64| {
        let set = measure::Set {
            face: &head,
            bold: true,
            line: 1.0,
            gap: 0.0,
        };
        match t.is_empty() {
            true => 0.0,
            false => tall(t, iw, size, set) + more,
        }
    };
    let mut ts = 18.0f64;
    for (item, p) in items.iter().zip(&places) {
        if item.chart.is_none() && !item.text.is_empty() {
            let (iw, ih) = inner(p);
            let used = high(&item.head, iw, hs, 6.0) + high(&item.value, iw, vs, 4.0);
            let room = Room::text(iw, (ih - used + 4.0).max(10.0), ts).gap(3.0);
            ts = ts.min(room.fit(d, std::iter::once(item.text.as_str())).0);
        }
    }
    for (item, p) in items.iter().zip(&places) {
        let (iw, ih) = inner(p);
        let px = x + p.1 as f64 * (cw + gap);
        let py = y + p.0 as f64 * (rh + gap);
        let at = (px, py, iw + 2.0 * pad, ih + 2.0 * pad);
        let main = d.style.main();
        let ink = match item.strong {
            true => {
                let corner = d.style.look.corner;
                d.rect(at, corner, Paint::fill(main, "Box"));
                d.style.on(main)
            }
            false => panel(d, at, 0),
        };
        let (left, bottom) = (px + pad, py + pad + ih);
        let mut top = py + pad;
        if !item.head.is_empty() {
            let used = high(&item.head, iw, hs, 0.0);
            let words = heading(d, &item.head, hs, ink);
            d.text((left, top, iw, used), words);
            top += used + 6.0;
        }
        if let Some(c) = &item.chart {
            let small = Chart {
                small: true,
                ..c.clone()
            };
            let room = (left - 6.0, top, iw + 12.0, (bottom - top + 6.0).max(20.0));
            chart(d, &small, room);
            continue;
        }
        if !item.value.is_empty() {
            let used = high(&item.value, iw, vs, 0.0);
            let at = (left, top, iw, used);
            let color = match item.strong {
                true => ink,
                false => d.ink(main, at, vs, false),
            };
            let words = Words {
                head: true,
                anchor: Anchor::Middle,
                name: "Value",
                ..Words::new(&item.value, vs, color)
            };
            d.text(at, words);
            top += used + 4.0;
        }
        if !item.text.is_empty() {
            let words = Words {
                after: 3.0,
                ..Words::new(&item.text, ts, ink)
            };
            d.text((left, top, iw, (bottom - top).max(16.0)), words);
        }
    }
}

/// The designs of tables that Office knows by these numbers: without an
/// accent, with the first, with the second.
const DESIGNS: [(&str, [&str; 3]); 3] = [
    (
        "header",
        [
            "{7E9639D4-E3E2-4D34-9284-5A2195B3D0D7}",
            "{69012ECD-51FC-41F1-AA8D-1B2483CD663E}",
            "{72833802-FEF1-4C79-8D5D-14CF1EAF98D9}",
        ],
    ),
    (
        "grid",
        [
            "{616DA210-FB5B-4158-B5E0-FEB733F419BA}",
            "{BC89EF96-8CEA-46FF-86C4-4CE0E7609802}",
            "{5DA37D80-6434-44D0-A028-1B22A696006F}",
        ],
    ),
    ("lines", ["{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}"; 3]),
];

fn is_figure(t: &str) -> bool {
    let all = t.chars().filter(|c| !c.is_whitespace());
    let digits = all
        .clone()
        .filter(|c| c.is_numeric() || ".,%+-\u{2013}$€".contains(*c));
    digits.count() as f64 >= all.count() as f64 * 0.6
}

fn table(d: &mut Draw, s: &Table, (x, y, w, h): Box4) {
    let rows = first(d, &s.rows, 12, "rows");
    let wide_rows = rows.iter().map(Vec::len).max().unwrap_or(0);
    if wide_rows == 0 {
        return;
    }
    if wide_rows > 8 {
        d.note(format!(
            "Only the first 8 of {wide_rows} columns are shown."
        ));
    }
    let cols = wide_rows.min(8);
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let cell = |k: usize| r.get(k).cloned().unwrap_or_default();
            (0..cols).map(cell).collect()
        })
        .collect();
    let face = d.style.body.clone();
    let long: Vec<f64> = (0..cols)
        .map(|k| {
            let cells = rows.iter().map(|r| wide(&r[k], &face, true));
            cells.fold(6.0, f64::max).min(26.0)
        })
        .collect();
    let all: f64 = long.iter().sum();
    let widths: Vec<f64> = long.iter().map(|v| w * v / all).collect();
    let rights: Vec<bool> = (0..cols)
        .map(|k| k > 0 && rows.len() > 1 && rows[1..].iter().all(|r| is_figure(&r[k])))
        .collect();
    let needs = |size: f64| -> Vec<f64> {
        let cell = |t: &str, width: f64| {
            let n = measure::lines(t, width - 20.0, size, &face, true);
            n as f64 * size * measure::line(t, &face) * PX + 10.0
        };
        rows.iter()
            .map(|r| {
                let cells = r.iter().zip(&widths).map(|(t, w)| cell(t, *w));
                cells.fold(0.0, f64::max)
            })
            .collect()
    };
    let each = h / rows.len() as f64;
    let too_high = |size: f64| needs(size).iter().map(|n| n.max(each * 0.5)).sum::<f64>() > h;
    let mut size = 20.0;
    while size > LEAST && too_high(size) {
        size -= 1.0;
    }
    if too_high(size) {
        d.note("The table has too much text for one slide.");
    } else if size < SMALL {
        d.note(format!(
            "The text of the table is only {size} points large; fewer rows or words would help."
        ));
    }
    let need = needs(size).into_iter().fold(0.0, f64::max);
    let height = need.max(72.0f64.min(each)).min(each.max(20.0));
    let look = &d.style.look;
    let design = DESIGNS.iter().find(|t| t.0 == look.table);
    let design = design.map_or(&DESIGNS[2].1, |t| &t.1);
    let accent = match look.accent.as_str() {
        "accent1" => 1,
        "accent2" => 2,
        _ => 0,
    };
    let design = design[accent];
    let thin = !matches!(look.table.as_str(), "header" | "grid");
    d.table(
        (x, y),
        &widths,
        &rows,
        height,
        size,
        design,
        &rights,
        s.total,
        thin,
    );
}

fn chart(d: &mut Draw, s: &Chart, (x, y, w, h): Box4) {
    let names = first(d, &s.names, 40, "names");
    let series = first(d, &s.series, 6, "series");
    if names.is_empty() || series.is_empty() {
        return;
    }
    let kind = chart::Kind::of(&s.kind);
    let round = kind.is_round();
    if round && series.len() > 1 {
        d.note("A pie shows only the first series.");
    }
    let series = &series[..if round { 1 } else { series.len() }];
    let long = series.iter().any(|v| v.values.len() != names.len());
    if long {
        d.note("The series do not have as many numbers as there are names.");
    }
    let values = |v: &Series| {
        let number = |k: usize| v.values.get(k).copied().unwrap_or(0.0);
        let all = (0..names.len()).map(number);
        let all = all.map(|n| if n.is_finite() { n } else { 0.0 });
        (v.name.clone(), all.collect::<Vec<f64>>())
    };
    let several = series.len() > 1 || round;
    let main = d.style.look.accent.trim_start_matches("accent");
    let main = main.parse::<usize>().unwrap_or(1);
    let color = |k: usize| c(&format!("accent{}", (main + 5 + k) % 6 + 1));
    let axis = s
        .axis
        .unwrap_or(several && !round || matches!(kind, chart::Kind::Line | chart::Kind::Area));
    let below = if s.source.is_empty() { 0.0 } else { 26.0 };
    let plan = chart::Plan {
        kind,
        names: names.to_vec(),
        series: series.iter().map(values).collect(),
        colors: (0..6).map(color).collect(),
        size: match () {
            _ if s.small || names.len() > 12 => 13.0,
            _ => 16.0,
        },
        legend: several.then_some(if round { "r" } else { "t" }),
        labels: s.labels.unwrap_or(round || !several && names.len() <= 12),
        format: match s.format.as_str() {
            "" => "General".into(),
            f => f.into(),
        },
        axis,
        many: s.many && series.len() == 1,
        inks: (0..6).map(|k| d.style.on(color(k))).collect(),
    };
    d.chart((x, y, w, h - below), &plan);
    if !s.source.is_empty() {
        let words = Words {
            name: "Source",
            anchor: Anchor::Bottom,
            ..Words::new(&s.source, 12.0, c("text2"))
        };
        d.text((x, y + h - 24.0, w, 24.0), words);
    }
}

fn quote(d: &mut Draw, s: &Quote, (x, y, w, h): Box4) {
    if s.text.is_empty() {
        return;
    }
    let side = 90.0f64.min(w * 0.12);
    let room = Room::head(w - 2.0 * side, h * 0.66, 38.0);
    let (size, high) = room.fit(d, std::iter::once(s.text.as_str()));
    let top = y + (h - high - 60.0).max(0.0) * 0.4;
    let main = d.style.main();
    d.rect((x, top, 6.0, high + 60.0), 0.0, Paint::fill(main, "Mark"));
    let words = heading(d, &s.text, size, c("text"));
    d.text((x + side * 0.5, top, w - side, high), words);
    let words = Words::new(&s.by, 18.0, c("text2"));
    d.text((x + side * 0.5, top + high + 16.0, w - side, 40.0), words);
}

fn picture(d: &mut Draw, s: &Picture, (x, y, w, h): Box4) {
    let below = if s.text.is_empty() { 0.0 } else { 44.0 };
    let at = (x, y, w, h - below);
    let p = Paint {
        line: Some(Line {
            dash: Some("dash"),
            ..Line::new(c("text@40"), 1.5)
        }),
        ..Paint::fill(d.soft(), "Picture goes here")
    };
    d.rect(at, d.style.look.corner, p);
    let size = 72.0f64.min(at.3 * 0.5);
    let (cx, cy) = (x + w / 2.0, y + at.3 / 2.0);
    d.icon("image", cx, cy, size, c("text@60"), 1.5);
    if !s.text.is_empty() {
        let room = Room::text(w, 40.0, 18.0);
        let (size, _) = room.fit(d, std::iter::once(s.text.as_str()));
        let words = Words {
            align: Align::Center,
            ..Words::new(&s.text, size, c("text2"))
        };
        d.text((x, y + h - 38.0, w, 38.0), words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_figure_is_the_number_and_its_words() {
        let known = [
            (
                "38 lakh rupees in Q4 sales",
                Some(("38", "lakh rupees in Q4 sales")),
            ),
            ("+18 lakh rupees added", Some(("+18", "lakh rupees added"))),
            (
                "+90% growth from Q1 to Q4",
                Some(("+90%", "growth from Q1 to Q4")),
            ),
            ("Rs 4.2 million", Some(("Rs 4.2", "million"))),
            ("३८ लाख रुपैयाँ", Some(("३८", "लाख रुपैयाँ"))),
            ("90 % more", Some(("90 %", "more"))),
            ("3 out of 4 farms", Some(("3 out of 4", "farms"))),
            ("1 200 000 rupees", Some(("1 200 000", "rupees"))),
            // Good as they are.
            ("3 of 4", None),
            ("Rs 38", None),
            ("1,250", None),
            ("90 %", None),
            ("2024 – 2026", None),
            ("Nearly double", None),
            ("Sales went up by 20", None),
            ("", None),
        ];
        for (value, wanted) in known {
            let got = split_figure(value);
            let got = got.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            assert_eq!(got, wanted, "{value}");
        }
    }

    #[test]
    fn numbers_without_words_are_told() {
        let mut block: Block = serde_json::from_str(
            r#"{"kind": "numbers", "items": [{"value": "38 lakh rupees", "text": "in Q4"},
                {"value": "12", "head": "Shops", "text": "Two are new"}, {"value": "90%"}]}"#,
        )
        .unwrap();
        let bare = block.tidy();
        assert!(bare.len() == 1 && bare[0].contains("90%"), "{bare:?}");
        let Block::Numbers(s) = &block else { panic!() };
        let shown: Vec<_> = s
            .items
            .iter()
            .map(|i| (i.value.as_str(), i.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("38", "lakh rupees in Q4"),
                ("12", "Shops\nTwo are new"),
                ("90%", "")
            ]
        );
    }
}
