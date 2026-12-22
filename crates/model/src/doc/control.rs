//! Content controls: the fields of a form that hold text, a tick, a choice
//! or a date.

use std::sync::Arc;

use super::{Doc, Inline, LINE_BREAK, PAGE_BREAK, Pos, clean_text};

/// A content control in the text of a paragraph. It is one object there:
/// its text is changed as a whole, with [`Control::set_text`] and the like,
/// and put back with [`Doc::set_control`].
///
/// A control the file binds to other data, or that holds more than text,
/// stays an opaque object.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Control {
    pub kind: ControlKind,
    /// The name shown on the control.
    pub title: String,
    /// The name programs know it by.
    pub tag: String,
    /// What it shows.
    pub text: String,
    /// `text` is only a prompt: nothing has been filled in yet.
    pub placeholder: bool,
    /// The user may not change what it holds.
    pub locked: bool,
    /// The user may not delete it.
    pub fixed: bool,
    /// The markup it was read from.
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
    /// Any text; `lines` allows line breaks in it.
    Text { lines: bool },
    /// A box that is ticked or not, and the characters that show it.
    CheckBox { checked: bool, on: char, off: char },
    /// One of a list, or with `free` any other text too.
    Choice { items: Vec<ChoiceItem>, free: bool },
    /// A day such as `2026-12-22`, shown in Word's `format`, such as
    /// `d MMMM yyyy`.
    Date {
        value: Option<String>,
        format: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChoiceItem {
    pub shown: String,
    pub value: String,
}

impl Control {
    fn new(kind: ControlKind, prompt: &str) -> Self {
        Control {
            kind,
            title: String::new(),
            tag: String::new(),
            text: prompt.to_string(),
            placeholder: true,
            locked: false,
            fixed: false,
            origin: None,
        }
    }

    /// An empty text field.
    pub fn text_field() -> Self {
        let kind = ControlKind::Text { lines: false };
        Control::new(kind, "Click or tap here to enter text.")
    }

    pub fn check_box(checked: bool) -> Self {
        let kind = ControlKind::CheckBox {
            checked,
            on: '\u{2612}',
            off: '\u{2610}',
        };
        let mut c = Control::new(kind, "");
        c.set_checked(checked);
        c
    }

    /// A list to choose from; `free` lets the user type something else.
    pub fn choice(items: &[&str], free: bool) -> Self {
        let item = |s: &&str| ChoiceItem {
            shown: s.to_string(),
            value: s.to_string(),
        };
        let items = items.iter().map(item).collect();
        Control::new(ControlKind::Choice { items, free }, "Choose an item.")
    }

    pub fn date(format: &str) -> Self {
        let kind = ControlKind::Date {
            value: None,
            format: format.to_string(),
        };
        Control::new(kind, "Click or tap to enter a date.")
    }

    /// Fills in the text of a text field, or of a choice that is free. An
    /// empty text brings the prompt back. False if the control takes no
    /// such text.
    pub fn set_text(&mut self, text: &str) -> bool {
        match &self.kind {
            ControlKind::Text { .. } | ControlKind::Choice { free: true, .. } => {}
            _ => return false,
        }
        if text.is_empty() {
            self.clear();
        } else {
            self.fill(text.to_string());
        }
        true
    }

    /// False if it is no check box.
    pub fn set_checked(&mut self, now: bool) -> bool {
        let ControlKind::CheckBox { checked, on, off } = &mut self.kind else {
            return false;
        };
        *checked = now;
        let shown = if now { *on } else { *off };
        self.fill(shown.to_string());
        true
    }

    /// Chooses an item of the list. False if there is none.
    pub fn choose(&mut self, item: usize) -> bool {
        let ControlKind::Choice { items, .. } = &self.kind else {
            return false;
        };
        let Some(item) = items.get(item) else {
            return false;
        };
        let shown = item.shown.clone();
        self.fill(shown);
        true
    }

    /// The chosen item, if the text is one of the list.
    pub fn chosen(&self) -> Option<usize> {
        match &self.kind {
            ControlKind::Choice { items, .. } if !self.placeholder => {
                items.iter().position(|i| i.shown == self.text)
            }
            _ => None,
        }
    }

    /// Fills in a day such as `2026-12-22`. False if it is none, or the
    /// control is not for dates.
    pub fn set_date(&mut self, day: &str) -> bool {
        let ControlKind::Date { value, format } = &mut self.kind else {
            return false;
        };
        let Some(shown) = format_date(day, format) else {
            return false;
        };
        *value = Some(day.to_string());
        self.fill(shown);
        true
    }

    /// Empties the control: it shows its prompt again.
    pub fn clear(&mut self) {
        let prompt = match &mut self.kind {
            ControlKind::CheckBox { .. } => {
                self.set_checked(false);
                return;
            }
            ControlKind::Text { .. } => Control::text_field().text,
            ControlKind::Choice { .. } => "Choose an item.".into(),
            ControlKind::Date { value, .. } => {
                *value = None;
                "Click or tap to enter a date.".into()
            }
        };
        self.text = prompt;
        self.placeholder = true;
    }

    fn fill(&mut self, text: String) {
        self.text = clean_text(&text);
        if !matches!(self.kind, ControlKind::Text { lines: true }) {
            self.text = self.text.replace([LINE_BREAK, PAGE_BREAK], " ");
        }
        self.placeholder = false;
    }
}

impl Doc {
    /// The content control at a place in the text.
    pub fn control_at(&self, at: Pos) -> Option<&Control> {
        match self.object_at(at)? {
            Inline::Control(c) => Some(c),
            _ => None,
        }
    }

    /// Every content control in the text of the document with its place,
    /// for filling in a form or going from field to field.
    pub fn controls(&self) -> Vec<(Pos, &Control)> {
        let mut out = Vec::new();
        for story in self.stories() {
            for b in self.blocks_within(story) {
                let objects = self
                    .paragraph(b)
                    .into_iter()
                    .flat_map(|p| p.text.objects_at());
                for (at, o) in objects {
                    if let Inline::Control(c) = o {
                        out.push((Pos::new(b, at), c));
                    }
                }
            }
        }
        out
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Year, month and day of a date such as `2026-12-22`.
pub(crate) fn parse_date(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split('-');
    let mut next = |len: usize| {
        let p = parts.next()?;
        let good = p.len() == len && p.bytes().all(|b| b.is_ascii_digit());
        good.then(|| p.parse::<u32>().ok())?
    };
    let (y, m, d) = (next(4)?, next(2)?, next(2)?);
    let leap = y.is_multiple_of(4) && !y.is_multiple_of(100) || y.is_multiple_of(400);
    let days = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let good = parts.next().is_none() && y > 0 && (1..=12).contains(&m) && (1..=days).contains(&d);
    good.then_some((y, m, d))
}

/// A day such as `2026-12-22` in one of Word's date formats, such as
/// `dddd, d MMMM yyyy`, with English names. `None` if it is no day.
pub fn format_date(day: &str, format: &str) -> Option<String> {
    let (y, m, d) = parse_date(day)?;
    // Sakamoto's method for the day of the week.
    let before = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][m as usize - 1];
    let year = if m < 3 { y - 1 } else { y };
    let week = (year + year / 4 + year / 400 + before + d - year / 100) % 7;
    let (month, week) = (MONTHS[m as usize - 1], DAYS[week as usize]);
    let mut out = String::new();
    let mut rest = format;
    while let Some(c) = rest.chars().next() {
        if c == '\'' {
            let (text, after) = rest[1..].split_once('\'').unwrap_or((&rest[1..], ""));
            out.push_str(if text.is_empty() { "'" } else { text });
            rest = after;
            continue;
        }
        let n = rest.chars().take_while(|x| *x == c).count();
        match (c, n) {
            ('d', 1) => out.push_str(&d.to_string()),
            ('d', 2) => out.push_str(&format!("{d:02}")),
            ('d', 3) => out.push_str(&week[..3]),
            ('d', _) => out.push_str(week),
            ('M', 1) => out.push_str(&m.to_string()),
            ('M', 2) => out.push_str(&format!("{m:02}")),
            ('M', 3) => out.push_str(&month[..3]),
            ('M', _) => out.push_str(month),
            ('y', 1 | 2) => out.push_str(&format!("{:02}", y % 100)),
            ('y', _) => out.push_str(&format!("{y:04}")),
            _ => rest.chars().take(n).for_each(|c| out.push(c)),
        }
        rest = &rest[n * c.len_utf8()..];
    }
    Some(out)
}
