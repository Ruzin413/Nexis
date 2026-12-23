//! Format Cells: everything about how the selected cells look, on six pages.
//! Where the cells differ, a field is empty and stays as it is until it is
//! touched.

use std::collections::HashSet;

use ed_model::sheet::{
    Border, BorderLine, CellValue, HAlign, Pattern, PatternKind, Script, Style, StyleId, Turn,
    UnderlineKind, VAlign,
};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError, BorderEdges};
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::format::{Kind, kind, show};
use crate::nav::Rect;
use crate::shape::Merge;
use crate::table_codes::{Amount, Grouping, MAX_DECIMALS, NEPALI, Negative, decimals};
use crate::view::SheetView;

const PAGES: &[&str] = &[
    "Number",
    "Alignment",
    "Font",
    "Border",
    "Fill",
    "Protection",
];

// The places of the controls.
const PAGE: usize = 0;
const CATEGORY: usize = 1;
const DECIMALS: usize = 2;
const GROUPING: usize = 3;
const NEGATIVE: usize = 4;
const SIGN: usize = 5;
const DATE: usize = 6;
const TIME: usize = 7;
const FRACTION: usize = 8;
const OWN: usize = 9;
const ACROSS: usize = 10;
const INDENT: usize = 11;
const DOWN: usize = 12;
const WRAP: usize = 13;
const SHRINK: usize = 14;
const MERGE: usize = 15;
const TURN: usize = 16;
const DEGREES: usize = 17;
const FONT: usize = 18;
const SIZE: usize = 19;
const BOLD: usize = 20;
const ITALIC: usize = 21;
const UNDERLINE: usize = 22;
const STRIKE: usize = 23;
const COLOR: usize = 24;
const LINE: usize = 25;
const LINE_COLOR: usize = 26;
const FILL: usize = 27;
const PATTERN: usize = 28;
const PATTERN_COLOR: usize = 29;
const LOCKED: usize = 30;
const HIDDEN: usize = 31;
const DIGITS: usize = 32;
const SCRIPT: usize = 33;

const CATEGORIES: [&str; 11] = [
    "General",
    "Number",
    "Currency",
    "Accounting",
    "Date",
    "Time",
    "Percentage",
    "Fraction",
    "Scientific",
    "Text",
    "Own format",
];
const GENERAL: usize = 0;
const NUMBER: usize = 1;
const CURRENCY: usize = 2;
const ACCOUNTING: usize = 3;
const DATES: usize = 4;
const TIMES: usize = 5;
const PERCENT: usize = 6;
const FRACTIONS: usize = 7;
const SCIENTIFIC: usize = 8;
const TEXT: usize = 9;
const OWN_FORMAT: usize = 10;

const GROUPINGS: [(Grouping, &str); 3] = [
    (Grouping::None, "1234567"),
    (Grouping::Thousands, "1,234,567"),
    (Grouping::Lakhs, "12,34,567 (lakhs and crores)"),
];
const NEGATIVES: [(Negative, &str); 4] = [
    (Negative::Minus, "-1,234"),
    (Negative::Red, "-1,234 in red"),
    (Negative::Brackets, "(1,234)"),
    (Negative::RedBrackets, "(1,234) in red"),
];
/// The sign as it stands before a number, and its name.
const SIGNS: [(&str, &str); 9] = [
    ("Rs. ", "Rs."),
    ("रू ", "रू"),
    ("₹ ", "₹ Rupee"),
    ("$", "$ Dollar"),
    ("€", "€ Euro"),
    ("£", "£ Pound"),
    ("¥", "¥ Yen or yuan"),
    ("", "No sign"),
    ("NPR ", "NPR"),
];
const DATE_CODES: [&str; 11] = [
    "yyyy\\-mm\\-dd",
    "m/d/yyyy",
    "dd/mm/yyyy",
    "d\\-mmm\\-yy",
    "d\\-mmm\\-yyyy",
    "d mmmm yyyy",
    "mmmm d, yyyy",
    "dddd, mmmm d, yyyy",
    "mmm\\-yy",
    "mmmm yyyy",
    "yyyy\\-mm\\-dd h:mm",
];
const TIME_CODES: [&str; 6] = [
    "h:mm",
    "h:mm:ss",
    "h:mm AM/PM",
    "h:mm:ss AM/PM",
    "[h]:mm:ss",
    "mm:ss.0",
];
const FRACTION_CODES: [(&str, &str); 9] = [
    ("# ?/?", "One digit (1/4)"),
    ("# ??/??", "Two digits (21/25)"),
    ("# ???/???", "Three digits (312/943)"),
    ("# ?/2", "Halves (1/2)"),
    ("# ?/4", "Quarters (2/4)"),
    ("# ?/8", "Eighths (4/8)"),
    ("# ??/16", "Sixteenths (8/16)"),
    ("# ?/10", "Tenths (3/10)"),
    ("# ??/100", "Hundredths (30/100)"),
];
const ACROSS_WAYS: [(HAlign, &str); 5] = [
    (HAlign::General, "By content"),
    (HAlign::Left, "Left"),
    (HAlign::Center, "Center"),
    (HAlign::Right, "Right"),
    (HAlign::Justify, "Justify"),
];
const DOWN_WAYS: [(VAlign, &str); 3] = [
    (VAlign::Top, "Top"),
    (VAlign::Center, "Middle"),
    (VAlign::Bottom, "Bottom"),
];
const TURNS: [(Turn, &str); 7] = [
    (Turn::Level, "Straight"),
    (Turn::Degrees(45), "Turned up (45°)"),
    (Turn::Degrees(-45), "Turned down (45°)"),
    (Turn::Degrees(90), "Straight up"),
    (Turn::Degrees(-90), "Straight down"),
    (Turn::Stacked, "Letters below each other"),
    // Stands for the degrees in the next field.
    (Turn::Degrees(0), "Own degrees"),
];
const OWN_TURN: usize = 6;
const UNDERLINES: [(Option<UnderlineKind>, &str); 5] = [
    (None, "None"),
    (Some(UnderlineKind::Single), "Single"),
    (Some(UnderlineKind::Double), "Double"),
    (Some(UnderlineKind::Accounting), "Under the whole cell"),
    (
        Some(UnderlineKind::DoubleAccounting),
        "Double, under the whole cell",
    ),
];
const SCRIPTS: [(Script, &str); 3] = [
    (Script::Normal, "Normal"),
    (Script::Super, "Small and raised, as in x²"),
    (Script::Sub, "Small and lowered, as in H₂O"),
];
const LINES: [(BorderLine, &str); 13] = [
    (BorderLine::Thin, "Thin"),
    (BorderLine::Medium, "Medium"),
    (BorderLine::Thick, "Thick"),
    (BorderLine::Double, "Double"),
    (BorderLine::Hair, "Very thin"),
    (BorderLine::Dotted, "Dotted"),
    (BorderLine::Dashed, "Dashed"),
    (BorderLine::MediumDashed, "Dashed, medium"),
    (BorderLine::DashDot, "Dash and dot"),
    (BorderLine::MediumDashDot, "Dash and dot, medium"),
    (BorderLine::DashDotDot, "Dash and two dots"),
    (BorderLine::MediumDashDotDot, "Dash and two dots, medium"),
    (BorderLine::SlantDashDot, "Slanted dash and dot"),
];
const COLORS: [(Option<u32>, &str); 17] = [
    (None, "Automatic"),
    (Some(0x000000), "Black"),
    (Some(0xFFFFFF), "White"),
    (Some(0xC00000), "Dark red"),
    (Some(0xFF0000), "Red"),
    (Some(0xFFC000), "Orange"),
    (Some(0xFFFF00), "Yellow"),
    (Some(0x92D050), "Light green"),
    (Some(0x00B050), "Green"),
    (Some(0x00B0F0), "Light blue"),
    (Some(0x0070C0), "Blue"),
    (Some(0x002060), "Dark blue"),
    (Some(0x7030A0), "Purple"),
    (Some(0xD9D9D9), "Light gray"),
    (Some(0x7F7F7F), "Gray"),
    (Some(0xDDEBF7), "Pale blue"),
    (Some(0xFFF2CC), "Pale yellow"),
];
const PATTERNS: [&str; 18] = [
    "None",
    "Gray 75%",
    "Gray 50%",
    "Gray 25%",
    "Gray 12.5%",
    "Gray 6.25%",
    "Lines across",
    "Lines down",
    "Slanted lines \\",
    "Slanted lines /",
    "Checkered",
    "Dense lattice",
    "Thin lines across",
    "Thin lines down",
    "Thin slanted lines \\",
    "Thin slanted lines /",
    "Thin squares",
    "Thin lattice",
];

/// The sides of the page Border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
    /// Between the rows, and between the columns.
    Rows,
    Cols,
    /// From corner to corner.
    Up,
    Down,
}

const SIDES: [(Side, &str); 8] = [
    (Side::Top, "Top"),
    (Side::Bottom, "Bottom"),
    (Side::Left, "Left"),
    (Side::Right, "Right"),
    (Side::Rows, "Between rows"),
    (Side::Cols, "Between columns"),
    (Side::Up, "Corner to corner /"),
    (Side::Down, "Corner to corner \\"),
];

// What the buttons of the page Border send.
const OUTSIDE: usize = 100;
const INSIDE: usize = 101;
const NO_LINES: usize = 102;
const DRAW: usize = 110;
const TAKE: usize = 120;

/// What changes in the cells; `None` stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Changes {
    pub number: Option<Number>,
    pub h_align: Option<HAlign>,
    pub indent: Option<u32>,
    pub v_align: Option<VAlign>,
    pub wrap: Option<bool>,
    pub shrink: Option<bool>,
    pub merge: Option<bool>,
    pub turn: Option<Turn>,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Option<UnderlineKind>>,
    pub script: Option<Script>,
    pub strike: Option<bool>,
    pub color: Option<Option<u32>>,
    pub sides: Vec<(Side, Option<Border>)>,
    pub fill: Option<Option<u32>>,
    pub pattern: Option<Option<PatternKind>>,
    pub pattern_color: Option<Option<u32>>,
    pub locked: Option<bool>,
    pub hidden: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Number {
    Amount(Amount),
    Code(String),
}

impl Changes {
    fn put_on(&self, s: &mut Style) {
        fn set<T: Clone>(to: &mut T, from: &Option<T>) {
            if let Some(v) = from {
                to.clone_from(v);
            }
        }
        if let Some(Number::Code(code)) = &self.number {
            s.number_format.clone_from(code);
        }
        set(&mut s.h_align, &self.h_align);
        set(&mut s.indent, &self.indent);
        // An indent needs a side to count from.
        if self.indent.is_some_and(|n| n > 0) && !matches!(s.h_align, HAlign::Left | HAlign::Right)
        {
            s.h_align = HAlign::Left;
        }
        set(&mut s.v_align, &self.v_align);
        set(&mut s.wrap, &self.wrap);
        set(&mut s.shrink, &self.shrink);
        set(&mut s.turn, &self.turn);
        if self.font.is_some() {
            s.font_name.clone_from(&self.font);
        }
        s.font_size = self.size.or(s.font_size);
        set(&mut s.bold, &self.bold);
        set(&mut s.italic, &self.italic);
        if let Some(kind) = self.underline {
            s.underline = kind.is_some();
            s.underline_kind = kind.unwrap_or_default();
        }
        set(&mut s.script, &self.script);
        set(&mut s.strike, &self.strike);
        set(&mut s.font_color, &self.color);
        set(&mut s.fill_color, &self.fill);
        match self.pattern {
            Some(None) => s.pattern = None,
            Some(Some(kind)) => {
                let color = s.pattern.and_then(|p| p.color);
                s.pattern = Some(Pattern { kind, color });
            }
            None => {}
        }
        if let (Some(color), Some(p)) = (self.pattern_color, &mut s.pattern) {
            p.color = color;
        }
        if let Some(locked) = self.locked {
            s.unlocked = !locked;
        }
        set(&mut s.formula_hidden, &self.hidden);
    }
}

impl Book {
    /// Makes all changes one step.
    pub(crate) fn change_cells(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        changes: &Changes,
    ) -> Result<(), BookError> {
        const LABEL: &str = "Format cells";
        self.as_one(LABEL, |book| {
            let looks = Changes {
                number: match &changes.number {
                    Some(Number::Code(code)) => Some(Number::Code(code.clone())),
                    _ => None,
                },
                sides: Vec::new(),
                merge: None,
                ..changes.clone()
            };
            if looks != Changes::default() {
                book.format_ranges(sheet, ranges, LABEL, |s| looks.put_on(s))?;
            }
            if let Some(Number::Amount(amount)) = &changes.number {
                book.set_amount(sheet, ranges, amount)?;
            }
            for &(side, line) in &changes.sides {
                book.set_side(sheet, ranges, side, line)?;
            }
            for r in ranges {
                match changes.merge {
                    Some(true) => {
                        book.merge(sheet, *r, Merge::One)?;
                    }
                    Some(false) => book.unmerge(sheet, *r)?,
                    None => {}
                }
            }
            Ok(())
        })
    }

    fn set_side(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        side: Side,
        line: Option<Border>,
    ) -> Result<(), BookError> {
        let edge = match side {
            Side::Left => BorderEdges::Left,
            Side::Right => BorderEdges::Right,
            Side::Top => BorderEdges::Top,
            Side::Bottom => BorderEdges::Bottom,
            Side::Up | Side::Down => {
                return self.format_ranges(sheet, ranges, "Borders", |s| {
                    let mut d = s.borders.diagonal.unwrap_or_default();
                    d.border = line.unwrap_or(d.border);
                    match side {
                        Side::Up => d.up = line.is_some(),
                        _ => d.down = line.is_some(),
                    }
                    s.borders.diagonal = (d.up || d.down).then_some(d);
                });
            }
            Side::Rows | Side::Cols => {
                // The line belongs to the cells on both sides of it.
                for &r in ranges {
                    let (first, second) = match side {
                        Side::Rows if r.top < r.bottom => (
                            Rect {
                                bottom: r.bottom - 1,
                                ..r
                            },
                            Rect {
                                top: r.top + 1,
                                ..r
                            },
                        ),
                        Side::Cols if r.left < r.right => (
                            Rect {
                                right: r.right - 1,
                                ..r
                            },
                            Rect {
                                left: r.left + 1,
                                ..r
                            },
                        ),
                        _ => continue,
                    };
                    let rows = side == Side::Rows;
                    self.format_ranges(sheet, &[first], "Borders", |s| match rows {
                        true => s.borders.bottom = line,
                        false => s.borders.right = line,
                    })?;
                    self.format_ranges(sheet, &[second], "Borders", |s| match rows {
                        true => s.borders.top = line,
                        false => s.borders.left = line,
                    })?;
                }
                return Ok(());
            }
        };
        self.set_borders_on(sheet, ranges, edge, line)
    }

    /// The different styles in `ranges`, the first cell's first.
    fn styles_in(&self, sheet: usize, ranges: &[Rect]) -> Vec<Style> {
        const FEW: u64 = 20_000;
        let mut ids: HashSet<StyleId> = HashSet::new();
        let mut out = Vec::new();
        let mut add = |id: StyleId| {
            if ids.insert(id) {
                out.push(self.style(id).clone());
            }
        };
        let Some(s) = self.sheet(sheet) else {
            return out;
        };
        for r in ranges {
            if u64::from(r.rows()) * u64::from(r.cols()) <= FEW {
                for row in r.top..=r.bottom {
                    for col in r.left..=r.right {
                        add(s.style_at(ed_model::sheet::CellRef { row, col }));
                    }
                }
            } else {
                add(s.style_at(r.top_left()));
                for (_, c) in self.cells_in(sheet, *r) {
                    add(c.style);
                }
            }
        }
        out
    }
}

/// How the lists and fields stood when the dialog opened.
struct FormatCells {
    before: Vec<usize>,
    texts: Vec<String>,
    /// Lines to draw or take away.
    sides: Vec<(Side, Option<Border>)>,
    /// What is there now, where all cells agree.
    drawn: [Option<Option<Border>>; SIDES.len()],
    /// The colors that have no name, by control.
    own_colors: Vec<u32>,
    sample: SharedString,
    value: CellValue,
    date1904: bool,
    below_zero: bool,
}

fn place<T: PartialEq, N>(list: &[(T, N)], value: &T) -> Option<usize> {
    list.iter().position(|(v, _)| v == value)
}

fn names<T>(list: &[(T, &str)]) -> Vec<SharedString> {
    list.iter().map(|(_, n)| (*n).to_owned().into()).collect()
}

/// The value all agree on.
fn common<T: PartialEq>(styles: &[Style], f: impl Fn(&Style) -> T) -> Option<T> {
    let mut all = styles.iter().map(f);
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)
}

/// A list where nothing is chosen if the cells differ.
fn list(options: Vec<SharedString>, at: Option<usize>) -> Control {
    Control::Choice {
        chosen: at.unwrap_or(options.len()),
        options,
    }
}

fn check(on: Option<bool>) -> Control {
    match on {
        Some(on) => Control::Check(on),
        None => list(vec!["No".into(), "Yes".into()], None),
    }
}

/// What a code is in the terms of the page Number: the category, and the
/// amount if it is one.
fn read_code(code: &str) -> (usize, Option<Amount>) {
    let nepali = code.starts_with(NEPALI);
    let bare = code.replace(NEPALI, "");
    let code = if nepali { bare.as_str() } else { code };
    match read_plain(code) {
        (category, Some(a)) => (category, Some(Amount { nepali, ..a })),
        _ if nepali => (OWN_FORMAT, None),
        found => found,
    }
}

fn read_plain(code: &str) -> (usize, Option<Amount>) {
    let plain = |c: &str| c.replace(['"', '\\'], "");
    let wanted = plain(code);
    match kind(code) {
        Kind::General => return (GENERAL, None),
        Kind::Text if code == "@" => return (TEXT, None),
        Kind::Date { date, .. } => {
            let same = |c: &&str| plain(c) == wanted;
            return match date {
                true if DATE_CODES.iter().any(|c| same(c)) => (DATES, None),
                false if TIME_CODES.iter().any(|c| same(c)) => (TIMES, None),
                _ => (OWN_FORMAT, None),
            };
        }
        _ => {}
    }
    if FRACTION_CODES.iter().any(|(c, _)| *c == code) {
        return (FRACTIONS, None);
    }
    let decimals = decimals(code).min(MAX_DECIMALS);
    if code == percent(decimals) {
        return (PERCENT, None);
    }
    if code == scientific(decimals) {
        return (SCIENTIFIC, None);
    }
    for accounting in [false, true] {
        for (grouping, _) in GROUPINGS {
            for (negative, _) in NEGATIVES {
                for (sign, _) in SIGNS {
                    for below_zero in [false, true] {
                        let sign = match accounting {
                            true => sign.trim_end(),
                            false => sign,
                        };
                        let a = Amount {
                            decimals,
                            grouping,
                            negative,
                            sign: sign.to_owned(),
                            accounting,
                            below_zero,
                            nepali: false,
                        };
                        if plain(&a.code()) == wanted {
                            let category = match (accounting, sign.is_empty()) {
                                (true, _) => ACCOUNTING,
                                (false, true) => NUMBER,
                                (false, false) => CURRENCY,
                            };
                            return (category, Some(a));
                        }
                    }
                }
            }
        }
    }
    (OWN_FORMAT, None)
}

fn percent(decimals: usize) -> String {
    match decimals {
        0 => "0%".into(),
        n => format!("0.{}%", "0".repeat(n)),
    }
}

fn scientific(decimals: usize) -> String {
    match decimals {
        0 => "0E+00".into(),
        n => format!("0.{}E+00", "0".repeat(n)),
    }
}

/// A code as typed, made safe for files: letters that mean nothing in a code
/// are text, and what is left open is refused.
pub(crate) fn checked_code(typed: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = typed.trim();
    let mut sections = 1;
    if rest.chars().count() > 200 {
        return Err("The format is too long: at most 200 letters.".into());
    }
    while let Some(c) = rest.chars().next() {
        let lower = rest.to_ascii_lowercase();
        let whole = |end: char, why: &str| match rest[1..].find(end) {
            Some(n) => Ok(n + 2),
            None => Err(why.to_owned()),
        };
        let take = match c {
            '"' => whole('"', "A quotation mark in the format is not closed.")?,
            '[' => whole(']', "A bracket [ in the format is not closed.")?,
            '\\' | '_' | '*' => match rest.chars().nth(1) {
                Some(next) => 1 + next.len_utf8(),
                None => return Err(format!("After {c} the format needs one more letter.")),
            },
            ';' => {
                sections += 1;
                1
            }
            _ if lower.starts_with("general") => 7,
            _ if lower.starts_with("am/pm") => 5,
            _ if lower.starts_with("a/p") => 3,
            _ if lower.starts_with("e+") || lower.starts_with("e-") => 2,
            c if "ymdhsYMDHS0123456789#?.,%/@ -+()$:!^&'~{}<>=".contains(c) => 1,
            c => {
                out.push('\\');
                c.len_utf8()
            }
        };
        out.push_str(&rest[..take]);
        rest = &rest[take..];
    }
    match sections {
        5.. => Err("A format has at most four parts between semicolons.".into()),
        _ => Ok(out),
    }
}

impl FormatCells {
    fn color_at(&self, at: usize) -> Option<u32> {
        match COLORS.get(at) {
            Some((c, _)) => *c,
            None => self.own_colors.get(at - COLORS.len()).copied(),
        }
    }

    fn touched(&self, controls: &[Control], i: usize) -> bool {
        chosen(controls, i) != self.before[i]
    }

    fn text_touched(&self, controls: &[Control], i: usize, cx: &gpui::App) -> Option<String> {
        let now = text(controls, i, cx);
        (now != self.texts[i]).then_some(now)
    }

    /// The format the page Number asks for, `None` if nothing is chosen.
    fn number(&self, controls: &[Control], cx: &gpui::App) -> Option<Result<Number, String>> {
        let category = chosen(controls, CATEGORY);
        let typed = text(controls, DECIMALS, cx);
        let count = match typed.trim() {
            "" => Ok(2),
            t => t
                .parse::<usize>()
                .ok()
                .filter(|n| *n <= MAX_DECIMALS)
                .ok_or("Type a whole number of decimals from 0 to 30.".to_owned()),
        };
        let pick = |list: &[&str], i: usize| {
            let code = list.get(chosen(controls, i)).unwrap_or(&list[0]);
            Ok(Number::Code((*code).to_owned()))
        };
        Some(match category {
            GENERAL => Ok(Number::Code("General".into())),
            NUMBER | CURRENCY | ACCOUNTING => count.map(|decimals| {
                let grouping = GROUPINGS.get(chosen(controls, GROUPING));
                let negative = NEGATIVES.get(chosen(controls, NEGATIVE));
                let sign = SIGNS.get(chosen(controls, SIGN)).map_or("", |s| s.0);
                Number::Amount(Amount {
                    decimals,
                    grouping: grouping.map_or(Grouping::Thousands, |g| g.0),
                    negative: match category {
                        ACCOUNTING => Negative::Minus,
                        _ => negative.map_or(Negative::Minus, |n| n.0),
                    },
                    sign: match category {
                        NUMBER => String::new(),
                        ACCOUNTING => sign.trim_end().to_owned(),
                        _ => sign.to_owned(),
                    },
                    accounting: category == ACCOUNTING,
                    below_zero: false,
                    nepali: chosen(controls, DIGITS) == 1,
                })
            }),
            DATES => pick(&DATE_CODES, DATE),
            TIMES => pick(&TIME_CODES, TIME),
            PERCENT => count.map(|n| Number::Code(percent(n))),
            FRACTIONS => pick(&FRACTION_CODES.map(|(c, _)| c), FRACTION),
            SCIENTIFIC => count.map(|n| Number::Code(scientific(n))),
            TEXT => Ok(Number::Code("@".into())),
            OWN_FORMAT => checked_code(&text(controls, OWN, cx)).map(Number::Code),
            _ => return None,
        })
    }

    fn show_sample(&mut self, controls: &[Control], cx: &gpui::App) {
        self.sample = match self.number(controls, cx) {
            None => "The selected cells have different formats.".into(),
            Some(Err(e)) => e.into(),
            Some(Ok(number)) => {
                let code = match number {
                    Number::Code(code) => code,
                    Number::Amount(a) => Amount {
                        below_zero: self.below_zero,
                        ..a
                    }
                    .code(),
                };
                let shown = show(&self.value, &code, self.date1904);
                let mut text = shown.text.unwrap_or_else(|| "####".into());
                if let Some(at) = shown.gap {
                    text.insert_str(at, "   ");
                }
                format!("Sample:   {}", text.trim()).into()
            }
        };
    }

    /// What is asked for on all pages.
    fn changes(&self, controls: &[Control], cx: &gpui::App) -> Result<Changes, String> {
        let pick = |i: usize| self.touched(controls, i).then(|| chosen(controls, i));
        let on = |i: usize| self.touched(controls, i).then(|| checked(controls, i));
        let number = [
            CATEGORY, GROUPING, NEGATIVE, SIGN, DATE, TIME, FRACTION, DIGITS,
        ]
        .iter()
        .any(|i| self.touched(controls, *i))
            || [DECIMALS, OWN]
                .iter()
                .any(|i| self.text_touched(controls, *i, cx).is_some());
        let number = match number {
            true => self.number(controls, cx).transpose()?,
            false => None,
        };
        let whole =
            |i: usize, max: i32, min: i32, why: &str| match self.text_touched(controls, i, cx) {
                None => Ok(None),
                Some(t) => match t.trim().trim_end_matches('°').parse::<i32>() {
                    Ok(n) if (min..=max).contains(&n) => Ok(Some(n)),
                    _ => Err(why.to_owned()),
                },
            };
        let indent = whole(INDENT, 250, 0, "Type an indent from 0 to 250.")?;
        let own = whole(DEGREES, 90, -90, "Type degrees from -90 (down) to 90 (up).")?;
        let turn = match pick(TURN) {
            Some(OWN_TURN) => Some(Turn::degrees(own.unwrap_or(0))),
            Some(i) => TURNS.get(i).map(|t| t.0),
            None if chosen(controls, TURN) == OWN_TURN => own.map(Turn::degrees),
            None => None,
        };
        let size = match self.text_touched(controls, SIZE, cx) {
            None => None,
            Some(t) => match t.trim().parse::<f64>() {
                Ok(n) if (1.0..=409.0).contains(&n) => Some((n * 2.0).round() / 2.0),
                _ => return Err("Type a font size from 1 to 409.".into()),
            },
        };
        let font = self.text_touched(controls, FONT, cx);
        Ok(Changes {
            number,
            h_align: pick(ACROSS).and_then(|i| Some(ACROSS_WAYS.get(i)?.0)),
            indent: indent.map(|n| n as u32),
            v_align: pick(DOWN).and_then(|i| Some(DOWN_WAYS.get(i)?.0)),
            wrap: on(WRAP),
            shrink: on(SHRINK),
            merge: on(MERGE),
            turn,
            font: font.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()),
            size,
            bold: on(BOLD),
            italic: on(ITALIC),
            underline: pick(UNDERLINE).and_then(|i| Some(UNDERLINES.get(i)?.0)),
            script: pick(SCRIPT).and_then(|i| Some(SCRIPTS.get(i)?.0)),
            strike: on(STRIKE),
            color: pick(COLOR).map(|i| self.color_at(i)),
            sides: self.sides.clone(),
            fill: pick(FILL).map(|i| self.color_at(i)),
            pattern: pick(PATTERN).map(|i| match i {
                0 => None,
                i => PatternKind::ALL.get(i - 1).copied(),
            }),
            pattern_color: pick(PATTERN_COLOR).map(|i| self.color_at(i)),
            locked: on(LOCKED),
            hidden: on(HIDDEN),
        })
    }

    fn side_text(&self, i: usize) -> SharedString {
        let (side, name) = SIDES[i];
        let asked = self.sides.iter().find(|(s, _)| *s == side);
        let line = asked.map(|(_, l)| *l).or(self.drawn[i]);
        let what = match line {
            None => "different lines".to_owned(),
            Some(None) => "no line".to_owned(),
            Some(Some(b)) => {
                let line = place(&LINES, &b.line).map_or("", |i| LINES[i].1);
                let color = match b.color {
                    None => String::new(),
                    Some(c) => {
                        let named = place(&COLORS, &Some(c)).map(|i| COLORS[i].1.to_lowercase());
                        format!(", {}", named.unwrap_or_else(|| format!("#{c:06X}")))
                    }
                };
                format!("{}{color}", line.to_lowercase())
            }
        };
        format!("{name}: {what}").into()
    }

    fn set(&mut self, side: Side, line: Option<Border>) {
        self.sides.retain(|(s, _)| *s != side);
        self.sides.push((side, line));
    }
}

fn color_names(own: &[u32]) -> Vec<SharedString> {
    let mut all = names(&COLORS);
    all.extend(own.iter().map(|c| SharedString::from(format!("#{c:06X}"))));
    all
}

impl Dialog for FormatCells {
    fn title(&self) -> SharedString {
        "Format Cells".into()
    }

    fn pages(&self) -> &'static [&'static str] {
        PAGES
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let row = |name: &'static str, i: usize| Row::new(name, [i]);
        match chosen(controls, PAGE) {
            0 => {
                let mut rows = vec![Row::new(self.sample.clone(), []), row("Category", CATEGORY)];
                match chosen(controls, CATEGORY) {
                    NUMBER => rows.extend([
                        row("Decimals", DECIMALS),
                        row("Groups", GROUPING),
                        row("Below zero", NEGATIVE),
                        row("Digits", DIGITS),
                    ]),
                    CURRENCY => rows.extend([
                        row("Sign", SIGN),
                        row("Decimals", DECIMALS),
                        row("Groups", GROUPING),
                        row("Below zero", NEGATIVE),
                        row("Digits", DIGITS),
                    ]),
                    ACCOUNTING => rows.extend([
                        row("Sign", SIGN),
                        row("Decimals", DECIMALS),
                        row("Groups", GROUPING),
                        row("Digits", DIGITS),
                    ]),
                    PERCENT | SCIENTIFIC => rows.push(row("Decimals", DECIMALS)),
                    DATES => rows.push(row("Date", DATE)),
                    TIMES => rows.push(row("Time", TIME)),
                    FRACTIONS => rows.push(row("Fraction", FRACTION)),
                    OWN_FORMAT => rows.extend([
                        row("Format", OWN),
                        Row::new(
                            "0 is a digit that always shows, # one only if needed. Write text in quotation marks: 0.0 \"kg\"",
                            [],
                        ),
                    ]),
                    _ => {}
                }
                rows
            }
            1 => {
                let mut rows = vec![
                    row("Across", ACROSS),
                    row("Indent", INDENT),
                    row("Down", DOWN),
                    row("Direction", TURN),
                ];
                if chosen(controls, TURN) == OWN_TURN {
                    rows.push(row("Degrees, up", DEGREES));
                }
                rows.extend([
                    row("Wrap text", WRAP),
                    row("Shrink to fit", SHRINK),
                    row("Merge cells", MERGE),
                ]);
                rows
            }
            2 => vec![
                row("Font", FONT),
                row("Size", SIZE),
                row("Color", COLOR),
                row("Bold", BOLD),
                row("Italic", ITALIC),
                row("Underline", UNDERLINE),
                row("Strikethrough", STRIKE),
                row("Letters", SCRIPT),
            ],
            3 => {
                let mut all = Row::new("", []);
                all.buttons = vec![
                    ("Outside", OUTSIDE),
                    ("Inside", INSIDE),
                    ("No lines", NO_LINES),
                ];
                let mut rows = vec![row("Line", LINE), row("Color", LINE_COLOR), all];
                rows.extend((0..SIDES.len()).map(|i| {
                    let mut row = Row::new(self.side_text(i), []);
                    row.buttons = vec![("Draw", DRAW + i), ("Take away", TAKE + i)];
                    row
                }));
                rows
            }
            4 => vec![
                row("Color", FILL),
                row("Pattern", PATTERN),
                row("Pattern color", PATTERN_COLOR),
            ],
            _ => vec![
                row("Locked", LOCKED),
                row("Formula hidden", HIDDEN),
                Row::new(
                    "Both count only while the sheet is protected: Review, Protect Sheet.",
                    [],
                ),
            ],
        }
    }

    fn preview(
        &mut self,
        _view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.show_sample(controls, cx);
    }

    fn press(
        &mut self,
        _view: &mut SheetView,
        controls: &mut Vec<Control>,
        which: usize,
        _cx: &mut Context<SheetView>,
    ) -> bool {
        let line = LINES
            .get(chosen(controls, LINE))
            .map_or(LINES[0].0, |l| l.0);
        let color = self.color_at(chosen(controls, LINE_COLOR));
        let line = Some(Border { line, color });
        match which {
            OUTSIDE => {
                for (side, _) in &SIDES[..4] {
                    self.set(*side, line);
                }
            }
            INSIDE => {
                for (side, _) in &SIDES[4..6] {
                    self.set(*side, line);
                }
            }
            NO_LINES => {
                for (side, _) in SIDES {
                    self.set(side, None);
                }
            }
            TAKE.. => {
                if let Some((side, _)) = SIDES.get(which - TAKE) {
                    self.set(*side, None);
                }
            }
            DRAW.. => {
                if let Some((side, _)) = SIDES.get(which - DRAW) {
                    self.set(*side, line);
                }
            }
            _ => {}
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let changes = self.changes(controls, cx)?;
        if changes == Changes::default() {
            return Ok(());
        }
        view.formatting_numbers("Format cells", cx, |book, sheet, ranges| {
            book.change_cells(sheet, ranges, &changes)
        });
        Ok(())
    }
}

impl SheetView {
    /// Opens Format Cells at one of its pages.
    pub fn open_format_cells(&mut self, page: usize, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let (sheet, ranges, active) = (self.sheet, self.rects(), self.sel.active);
        let book = self.book();
        let default = book.default_font();
        let (font, size) = (default.0.to_owned(), default.1);
        let styles = book.styles_in(sheet, &ranges);
        let s = &styles[..];
        let value = book.value_at(sheet, active).into_owned();
        let date1904 = book.workbook().date1904;
        let below_zero = matches!(value, CellValue::Number(n) if n < 0.0);
        let merged = ranges
            .iter()
            .any(|r| book.merges_in(sheet, *r).next().is_some());

        let code = common(s, |s| s.number_format.clone());
        let read = code.as_deref().map(read_code);
        let amount = read.as_ref().and_then(|r| r.1.clone());
        let category = read.as_ref().map(|r| r.0);
        let decimals = match (&amount, category, &code) {
            (Some(a), ..) => a.decimals,
            (_, Some(PERCENT | SCIENTIFIC), Some(code)) => decimals(code),
            _ => 2,
        };
        let plain = |c: &str| c.replace(['"', '\\'], "");
        let known = |list: &[&str]| {
            let code = plain(code.as_deref()?);
            list.iter().position(|c| plain(c) == code)
        };
        let fractions = FRACTION_CODES.map(|(c, _)| c);

        let mut own_colors: Vec<u32> = Vec::new();
        let color = common(s, |s| s.font_color);
        let fill = common(s, |s| s.fill_color);
        let pattern = common(s, |s| s.pattern.map(|p| p.kind));
        let pattern_color = common(s, |s| s.pattern.and_then(|p| p.color));
        for c in [color, fill, pattern_color].into_iter().flatten().flatten() {
            if place(&COLORS, &Some(c)).is_none() && !own_colors.contains(&c) {
                own_colors.push(c);
            }
        }
        let color_place = |c: Option<Option<u32>>| {
            let c = c?;
            place(&COLORS, &c).or_else(|| {
                let own = own_colors.iter().position(|o| Some(*o) == c)?;
                Some(COLORS.len() + own)
            })
        };
        let colors = || color_names(&own_colors);
        let mut fills = colors();
        fills[0] = "No color".into();
        let turn = common(s, |s| s.turn);
        let turn_place = turn.map(|t| place(&TURNS, &t).unwrap_or(OWN_TURN));
        let degrees = match turn {
            Some(Turn::Degrees(d)) => d.to_string(),
            _ => "0".into(),
        };
        let text_of = |list: &[&'static str]| -> Vec<SharedString> {
            list.iter().map(|n| SharedString::from(*n)).collect()
        };
        // Dates and times are shown as they will look.
        let sample = CellValue::Number(46_380.601_4);
        let looks = |codes: &[&str]| -> Vec<SharedString> {
            let shown = codes.iter().map(|c| show(&sample, c, false).text);
            shown.map(|t| t.unwrap_or_default().into()).collect()
        };

        let font_name = common(s, |s| s.font_name.clone().unwrap_or_else(|| font.clone()));
        let font_size = common(s, |s| s.font_size.unwrap_or(size));
        let across = common(s, |s| s.h_align).and_then(|h| place(&ACROSS_WAYS, &h));
        let down = common(s, |s| s.v_align).and_then(|v| place(&DOWN_WAYS, &v));
        let indent = common(s, |s| s.indent);
        let pattern = pattern.map(|p| match p {
            None => 0,
            Some(kind) => {
                let at = PatternKind::ALL.iter().position(|k| *k == kind);
                at.map_or(0, |i| i + 1)
            }
        });
        let number = |n: Option<f64>| n.map_or(String::new(), |n| n.to_string());
        let underline = common(s, |s| s.underline.then_some(s.underline_kind));
        let underline = underline.and_then(|u| place(&UNDERLINES, &u));
        let script = common(s, |s| s.script).and_then(|v| place(&SCRIPTS, &v));
        let sides = SIDES.map(|(side, _)| {
            common(s, |s| match side {
                Side::Left => s.borders.left,
                Side::Right => s.borders.right,
                Side::Top | Side::Rows => s.borders.top,
                Side::Bottom => s.borders.bottom,
                Side::Cols => s.borders.left,
                Side::Up => s.borders.diagonal.filter(|d| d.up).map(|d| d.border),
                Side::Down => s.borders.diagonal.filter(|d| d.down).map(|d| d.border),
            })
        });
        let chosen_amount =
            |f: fn(&Amount) -> Option<usize>, other| amount.as_ref().map_or(Some(other), f);
        let grouping = chosen_amount(|a| place(&GROUPINGS, &a.grouping), 1);
        let negative = chosen_amount(|a| place(&NEGATIVES, &a.negative), 0);
        let sign = chosen_amount(
            |a| {
                SIGNS
                    .iter()
                    .position(|(s, _)| s.trim_end() == a.sign.trim_end())
            },
            0,
        );
        let sign = sign
            .filter(|_| !matches!(category, Some(NUMBER)))
            .or(Some(0));

        let controls = vec![
            choice(PAGES, page.min(PAGES.len() - 1)),
            list(text_of(&CATEGORIES), category),
            self.new_field(&decimals.to_string(), "2", cx),
            list(names(&GROUPINGS), grouping),
            list(names(&NEGATIVES), negative),
            list(names(&SIGNS), sign),
            list(looks(&DATE_CODES), known(&DATE_CODES).or(Some(0))),
            list(looks(&TIME_CODES), known(&TIME_CODES).or(Some(0))),
            list(names(&FRACTION_CODES), known(&fractions).or(Some(0))),
            self.new_field(code.as_deref().unwrap_or_default(), "0.00", cx),
            list(names(&ACROSS_WAYS), across),
            self.new_field(&indent.map_or(String::new(), |n| n.to_string()), "", cx),
            list(names(&DOWN_WAYS), down),
            check(common(s, |s| s.wrap)),
            check(common(s, |s| s.shrink)),
            Control::Check(merged),
            list(names(&TURNS), turn_place),
            self.new_field(&degrees, "0", cx),
            self.new_field(font_name.as_deref().unwrap_or_default(), "", cx),
            self.new_field(&number(font_size), "", cx),
            check(common(s, |s| s.bold)),
            check(common(s, |s| s.italic)),
            list(names(&UNDERLINES), underline),
            check(common(s, |s| s.strike)),
            list(colors(), color_place(color)),
            list(names(&LINES), Some(0)),
            list(colors(), Some(0)),
            list(fills, color_place(fill)),
            list(text_of(&PATTERNS), pattern),
            list(colors(), color_place(pattern_color)),
            check(common(s, |s| !s.unlocked)),
            check(common(s, |s| s.formula_hidden)),
            choice(
                &["123", "१२३"],
                usize::from(amount.as_ref().is_some_and(|a| a.nepali)),
            ),
            list(names(&SCRIPTS), script),
        ];
        let mut dialog = FormatCells {
            before: (0..controls.len()).map(|i| chosen(&controls, i)).collect(),
            texts: (0..controls.len())
                .map(|i| text(&controls, i, cx))
                .collect(),
            sides: Vec::new(),
            drawn: sides,
            own_colors,
            sample: SharedString::default(),
            value: match value {
                CellValue::Empty => CellValue::Number(1_234_567.891),
                v => v,
            },
            date1904,
            below_zero,
        };
        dialog.show_sample(&controls, cx);
        self.open_form(dialog, controls, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::CellRef;

    fn cells() -> (Book, Rect) {
        let mut b = Book::new();
        for (row, text) in ["-12345678", "राम"].iter().enumerate() {
            let at = CellRef {
                row: row as u32,
                col: 0,
            };
            b.enter(0, at, text).unwrap();
        }
        let r = Rect {
            top: 0,
            left: 0,
            bottom: 1,
            right: 1,
        };
        (b, r)
    }

    #[test]
    fn codes_are_read_back() {
        for (code, category) in [
            ("General", GENERAL),
            ("", GENERAL),
            ("0.00", NUMBER),
            ("#,##0.00", NUMBER),
            ("$#,##0.00", CURRENCY),
            ("\"Rs. \"#,##0.00", CURRENCY),
            ("0.00%", PERCENT),
            ("0.00E+00", SCIENTIFIC),
            ("@", TEXT),
            ("# ?/8", FRACTIONS),
            ("m/d/yyyy", DATES),
            ("h:mm:ss AM/PM", TIMES),
            ("0.0 \"kg\"", OWN_FORMAT),
            (
                "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)",
                ACCOUNTING,
            ),
        ] {
            assert_eq!(read_code(code).0, category, "{code}");
        }
        let lakhs = read_code(r"[>=10000000]##\,##\,##\,##0;[>=100000]##\,##\,##0;##,##0");
        let amount = lakhs.1.unwrap();
        assert_eq!((amount.grouping, amount.decimals), (Grouping::Lakhs, 0));
    }

    #[test]
    fn typed_codes_are_safe() {
        let ok = |typed: &str| checked_code(typed).unwrap();
        assert_eq!(ok("0.0 kg"), "0.0 \\k\\g");
        assert_eq!(ok("रू 0"), "\\र\\ू 0");
        assert_eq!(ok("[Red]0;\"abc\""), "[Red]0;\"abc\"");
        assert_eq!(ok("yyyy-mm-dd h:mm AM/PM"), "yyyy-mm-dd h:mm AM/PM");
        assert_eq!(ok("General \"x\""), "General \"x\"");
        for bad in ["\"abc", "[Red", "0;0;0;0;0", "0\\", "0_"] {
            assert!(checked_code(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn all_pages_are_one_step() {
        let (mut b, r) = cells();
        let line = Some(Border::default());
        let changes = Changes {
            number: Some(Number::Amount(Amount {
                decimals: 0,
                grouping: Grouping::Lakhs,
                negative: Negative::Minus,
                sign: "रू ".into(),
                accounting: false,
                below_zero: false,
                nepali: false,
            })),
            bold: Some(true),
            turn: Some(Turn::Degrees(45)),
            sides: vec![(Side::Rows, line), (Side::Left, line), (Side::Up, line)],
            underline: Some(Some(UnderlineKind::Double)),
            locked: Some(false),
            ..Changes::default()
        };
        b.change_cells(0, &[r], &changes).unwrap();
        let first = CellRef { row: 0, col: 0 };
        let below = CellRef { row: 1, col: 0 };
        let beside = CellRef { row: 1, col: 1 };
        assert_eq!(b.shown(0, first).text.unwrap(), "-रू 1,23,45,678");
        let style = b.cell_style(0, first);
        assert!(style.bold && style.unlocked && style.turn == Turn::Degrees(45));
        assert_eq!((style.borders.bottom, style.borders.left), (line, line));
        assert_eq!((style.borders.top, style.borders.right), (None, None));
        let across = style.borders.diagonal.unwrap();
        assert!(across.up && !across.down);
        assert!(style.underline && style.underline_kind.is_double());
        assert_eq!(b.cell_style(0, below).borders.top, line);
        assert_eq!(b.cell_style(0, beside).borders.left, None);
        b.undo();
        assert_eq!(b.shown(0, first).text.unwrap(), "-12345678");
        assert!(!b.cell_style(0, first).bold);
    }
}
