//! The dialogs for conditional formatting: one rule, and the list of all.

use ed_formula::{Expr, parse, parse_number};
use ed_model::sheet::{Border, Borders, CellRange, Look, Relation, Rule, RuleKind, Stop, TextTest};
use gpui::{Context, SharedString};

use crate::dates::western_digits;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::nav::Rect;
use crate::view::{SheetView, short_message};

/// What the dialog for a new rule starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleStart {
    Greater,
    Less,
    Between,
    Equal,
    Text,
    Dates,
    Duplicates,
    Top,
    Bottom,
    AboveAverage,
    BelowAverage,
    Formula,
}

const KINDS: [&str; 11] = [
    "Cell value",
    "Text",
    "Date",
    "Blanks and errors",
    "Duplicates",
    "Largest or smallest",
    "Average",
    "Formula",
    "Color scale",
    "Data bar",
    "Icons",
];
const VALUE: usize = 0;
const TEXT: usize = 1;
const DATE: usize = 2;
const BLANK: usize = 3;
const SAME: usize = 4;
const TOP: usize = 5;
const AVERAGE: usize = 6;
const FORMULA: usize = 7;
const SCALE: usize = 8;
const BAR: usize = 9;
const ICONS: usize = 10;

const RELATIONS: [(Relation, &str); 8] = [
    (Relation::Greater, "is greater than"),
    (Relation::Less, "is less than"),
    (Relation::Between, "is between"),
    (Relation::NotBetween, "is not between"),
    (Relation::Equal, "equals"),
    (Relation::NotEqual, "does not equal"),
    (Relation::GreaterOrEqual, "is greater than or equal to"),
    (Relation::LessOrEqual, "is less than or equal to"),
];

const TEXTS: [(TextTest, &str); 4] = [
    (TextTest::Contains, "contains"),
    (TextTest::NotContains, "does not contain"),
    (TextTest::Begins, "begins with"),
    (TextTest::Ends, "ends with"),
];

const DATES: [(&str, &str); 10] = [
    ("yesterday", "Yesterday"),
    ("today", "Today"),
    ("tomorrow", "Tomorrow"),
    ("last7Days", "In the last 7 days"),
    ("lastWeek", "Last week"),
    ("thisWeek", "This week"),
    ("nextWeek", "Next week"),
    ("lastMonth", "Last month"),
    ("thisMonth", "This month"),
    ("nextMonth", "Next month"),
];

const BLANKS: [&str; 4] = [
    "Blank cells",
    "Cells that are not blank",
    "Errors",
    "Cells without an error",
];

/// Below the average, equal to it too, standard deviations away.
const AVERAGES: [(bool, bool, u32, &str); 8] = [
    (false, false, 0, "above the average"),
    (true, false, 0, "below the average"),
    (false, true, 0, "the average or above"),
    (true, true, 0, "the average or below"),
    (false, false, 1, "1 standard deviation above"),
    (true, false, 1, "1 standard deviation below"),
    (false, false, 2, "2 standard deviations above"),
    (true, false, 2, "2 standard deviations below"),
];

/// The looks Excel offers, with its colors.
fn looks() -> [(&'static str, Look); 8] {
    let ink = |font, fill| Look {
        font_color: font,
        fill_color: fill,
        ..Look::default()
    };
    let red = Some(Border {
        color: Some(0x9c0006),
        ..Border::default()
    });
    [
        (
            "Light red with dark red text",
            ink(Some(0x9c0006), Some(0xffc7ce)),
        ),
        (
            "Yellow with dark yellow text",
            ink(Some(0x9c5700), Some(0xffeb9c)),
        ),
        (
            "Green with dark green text",
            ink(Some(0x006100), Some(0xc6efce)),
        ),
        ("Light red", ink(None, Some(0xffc7ce))),
        ("Red text", ink(Some(0x9c0006), None)),
        (
            "Red border",
            Look {
                borders: Some(Borders {
                    left: red,
                    right: red,
                    top: red,
                    bottom: red,
                    ..Borders::default()
                }),
                ..Look::default()
            },
        ),
        (
            "Bold",
            Look {
                bold: Some(true),
                ..Look::default()
            },
        ),
        (
            "Struck through, gray",
            Look {
                strike: Some(true),
                font_color: Some(0x7f7f7f),
                ..Look::default()
            },
        ),
    ]
}

const RED: u32 = 0xf8696b;
const YELLOW: u32 = 0xffeb84;
const GREEN: u32 = 0x63be7b;
const WHITE: u32 = 0xffffff;

/// Color scales from the lowest to the highest value.
const SCALES: [(&str, &[u32]); 8] = [
    ("Red, yellow, green", &[RED, YELLOW, GREEN]),
    ("Green, yellow, red", &[GREEN, YELLOW, RED]),
    ("Red, white, green", &[RED, WHITE, GREEN]),
    ("Blue, white, red", &[0x5a8ac6, WHITE, RED]),
    ("White to red", &[WHITE, RED]),
    ("White to green", &[WHITE, GREEN]),
    ("Yellow to green", &[YELLOW, GREEN]),
    ("White to blue", &[WHITE, 0x5a8ac6]),
];

const BARS: [(&str, u32); 6] = [
    ("Blue", 0x638ec6),
    ("Green", 0x63c384),
    ("Red", 0xff555a),
    ("Orange", 0xffb628),
    ("Light blue", 0x008aef),
    ("Purple", 0xd6007b),
];

const ICON_SETS: [(&str, &str); 20] = [
    ("3Arrows", "3 arrows"),
    ("3ArrowsGray", "3 gray arrows"),
    ("4Arrows", "4 arrows"),
    ("4ArrowsGray", "4 gray arrows"),
    ("5Arrows", "5 arrows"),
    ("5ArrowsGray", "5 gray arrows"),
    ("3Triangles", "3 triangles"),
    ("3TrafficLights1", "3 traffic lights"),
    ("3TrafficLights2", "3 traffic lights, framed"),
    ("4TrafficLights", "4 traffic lights"),
    ("4RedToBlack", "Red to black"),
    ("3Signs", "3 signs"),
    ("3Symbols", "3 symbols in circles"),
    ("3Symbols2", "3 symbols"),
    ("3Flags", "3 flags"),
    ("3Stars", "3 stars"),
    ("4Rating", "4 ratings"),
    ("5Rating", "5 ratings"),
    ("5Quarters", "5 quarters"),
    ("5Boxes", "5 boxes"),
];

fn scale(colors: &[u32]) -> RuleKind {
    let stops = match colors.len() {
        3 => vec![Stop::Min, Stop::Percentile("50".into()), Stop::Max],
        _ => vec![Stop::Min, Stop::Max],
    };
    RuleKind::Scale(stops.into_iter().zip(colors.iter().copied()).collect())
}

/// An icon for each equal part of the values, as Excel makes them.
fn icons(set: &str, reverse: bool, show_value: bool) -> RuleKind {
    let count = set.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(3);
    let stop = |i: u32| Stop::Percent((f64::from(i * 100) / f64::from(count)).round().to_string());
    RuleKind::Icons {
        set: set.to_owned(),
        stops: (0..count).map(stop).collect(),
        reverse,
        show_value,
    }
}

/// The ranges in a text such as `A1:B9, D4`.
pub(crate) fn read_ranges(text: &str) -> Option<Vec<CellRange>> {
    let range = |t: &str| {
        let Expr::Ref(r) = parse(t.trim()).ok()? else {
            return None;
        };
        let known = |_: &str| None;
        let a = r.area(0, &known)?;
        Some(CellRange {
            top: a.first_row,
            left: a.first_col,
            bottom: a.last_row,
            right: a.last_col,
        })
    };
    let list: Option<Vec<_>> = text.split([',', ';']).map(range).collect();
    list.filter(|l| l.len() <= 1000)
}

pub(crate) fn show_ranges(ranges: &[CellRange]) -> String {
    let names: Vec<_> = ranges.iter().map(|r| Rect::from(*r).name()).collect();
    names.join(", ")
}

/// What was typed as a value or, after `=`, a formula, as a formula.
pub(crate) fn as_formula(typed: &str, date1904: bool) -> Result<String, String> {
    let typed = typed.trim();
    if let Some(f) = typed.strip_prefix('=') {
        return match parse(f) {
            Ok(e) => Ok(e.to_formula()),
            Err(e) => Err(format!(
                "There is a problem with this formula: {}",
                e.message
            )),
        };
    }
    if typed.is_empty() {
        return Err("Enter a value to compare with".into());
    }
    Ok(match parse_number(&western_digits(typed), date1904) {
        Some(n) => ed_formula::number_to_text(n),
        None => format!("\"{}\"", typed.replace('"', "\"\"")),
    })
}

/// How a formula reads in a box: a plain value without quotes.
pub(crate) fn show_formula(f: &str) -> String {
    if f.is_empty() || parse_number(f, false).is_some() {
        return f.to_owned();
    }
    let inner = f.strip_prefix('"').and_then(|f| f.strip_suffix('"'));
    match inner.map(|t| (t, t.replace("\"\"", ""))) {
        Some((t, rest)) if !rest.contains('"') => t.replace("\"\"", "\""),
        _ => format!("={f}"),
    }
}

// The places of the controls.
const KIND: usize = 0;
const RELATION: usize = 1;
const A: usize = 2;
const B: usize = 3;
const TEXT_OP: usize = 4;
const TEXT_IS: usize = 5;
const PERIOD: usize = 6;
const BLANK_IS: usize = 7;
const UNIQUE: usize = 8;
const BOTTOM: usize = 9;
const COUNT: usize = 10;
const PERCENT: usize = 11;
const AVERAGE_IS: usize = 12;
const CONDITION: usize = 13;
const LOOK: usize = 14;
const RANGES: usize = 15;
const STOP: usize = 16;
const SCALE_IS: usize = 17;
const BAR_IS: usize = 18;
const ICONS_ARE: usize = 19;
const SHOW_VALUE: usize = 20;
const REVERSE: usize = 21;

/// Edits a rule, or makes one.
struct EditRule {
    /// The place of the rule in the sheet's list, and the rule as it was.
    old: Option<(usize, Rule)>,
}

impl EditRule {
    fn controls(&self, view: &SheetView, rule: &Rule, cx: &mut Context<SheetView>) -> Vec<Control> {
        let names = |list: Vec<&str>, at: usize| choice(&list, at);
        let mut kind = VALUE;
        let mut relation = 0;
        let (mut a, mut b) = (String::new(), String::new());
        let (mut text_op, mut text_is) = (0, String::new());
        let mut period = 1;
        let mut blank = 0;
        let mut unique = 0;
        let (mut count, mut percent, mut bottom) = (10, false, false);
        let mut average = 0;
        let mut condition = String::new();
        let mut scale_is = 0;
        let mut bar_is = 0;
        let mut icons_are = 0;
        let mut show_value = true;
        let mut reverse = false;
        match &rule.kind {
            RuleKind::Compare { op, a: x, b: y } => {
                relation = RELATIONS.iter().position(|r| r.0 == *op).unwrap_or(0);
                a = show_formula(x);
                b = y.as_deref().map(show_formula).unwrap_or_default();
            }
            RuleKind::Text { op, text } => {
                kind = TEXT;
                text_op = TEXTS.iter().position(|t| t.0 == *op).unwrap_or(0);
                text_is.clone_from(text);
            }
            RuleKind::Dates(name) => {
                kind = DATE;
                period = DATES.iter().position(|d| d.0 == name).unwrap_or(1);
            }
            RuleKind::Blank(yes) => (kind, blank) = (BLANK, usize::from(!yes)),
            RuleKind::Error(yes) => (kind, blank) = (BLANK, 2 + usize::from(!yes)),
            RuleKind::Duplicate => kind = SAME,
            RuleKind::Unique => (kind, unique) = (SAME, 1),
            RuleKind::Top {
                count: n,
                percent: p,
                bottom: low,
            } => {
                kind = TOP;
                (count, percent, bottom) = (*n, *p, *low);
            }
            RuleKind::Average {
                below,
                or_equal,
                deviations,
            } => {
                kind = AVERAGE;
                let is = |x: &(bool, bool, u32, &str)| {
                    (x.0, x.1, x.2) == (*below, *or_equal, *deviations)
                };
                average = AVERAGES.iter().position(is).unwrap_or(0);
            }
            RuleKind::Formula(f) => (kind, condition) = (FORMULA, format!("={f}")),
            RuleKind::Scale(stops) => {
                kind = SCALE;
                let colors: Vec<u32> = stops.iter().map(|s| s.1).collect();
                scale_is = SCALES.iter().position(|s| s.1 == colors).unwrap_or(0);
            }
            RuleKind::Bar {
                color,
                show_value: show,
                ..
            } => {
                (kind, show_value) = (BAR, *show);
                bar_is = BARS.iter().position(|b| b.1 == *color).unwrap_or(0);
            }
            RuleKind::Icons {
                set,
                reverse: r,
                show_value: show,
                ..
            } => {
                (kind, reverse, show_value) = (ICONS, *r, *show);
                icons_are = ICON_SETS.iter().position(|s| s.0 == set).unwrap_or(0);
            }
            RuleKind::Other { .. } => {}
        }
        let mut look_names: Vec<&str> = looks().iter().map(|l| l.0).collect();
        let known = looks().iter().position(|l| l.1 == rule.look);
        if known.is_none() {
            look_names.push("As it is now");
        }
        let look = known.unwrap_or(look_names.len() - 1);
        vec![
            choice(&KINDS, kind),
            names(RELATIONS.iter().map(|r| r.1).collect(), relation),
            view.new_field(&a, "Value or =formula", cx),
            view.new_field(&b, "Value or =formula", cx),
            names(TEXTS.iter().map(|t| t.1).collect(), text_op),
            view.new_field(&text_is, "Text", cx),
            names(DATES.iter().map(|d| d.1).collect(), period),
            choice(&BLANKS, blank),
            choice(
                &[
                    "Values that appear twice or more",
                    "Values that appear once",
                ],
                unique,
            ),
            choice(&["Largest", "Smallest"], usize::from(bottom)),
            view.new_field(&count.to_string(), "How many", cx),
            choice(&["Items", "Percent"], usize::from(percent)),
            names(AVERAGES.iter().map(|a| a.3).collect(), average),
            view.new_field(&condition, "=B2>100", cx),
            names(look_names, look),
            view.new_field(&show_ranges(&rule.ranges), "A1:B9", cx),
            Control::Check(rule.stop),
            names(SCALES.iter().map(|s| s.0).collect(), scale_is),
            names(BARS.iter().map(|b| b.0).collect(), bar_is),
            names(ICON_SETS.iter().map(|s| s.1).collect(), icons_are),
            Control::Check(show_value),
            Control::Check(reverse),
        ]
    }

    fn read(
        &self,
        view: &SheetView,
        controls: &[Control],
        cx: &Context<SheetView>,
    ) -> Result<Rule, String> {
        let date1904 = view.book.workbook().date1904;
        let at = |i| chosen(controls, i);
        let show_value = checked(controls, SHOW_VALUE);
        let formula = |i| as_formula(&text(controls, i, cx), date1904);
        let kind = match at(KIND) {
            VALUE => {
                let op = RELATIONS[at(RELATION)].0;
                RuleKind::Compare {
                    op,
                    a: formula(A)?,
                    b: match op.sign() {
                        Some(_) => None,
                        None => Some(formula(B)?),
                    },
                }
            }
            TEXT => {
                let text = text(controls, TEXT_IS, cx);
                if text.is_empty() {
                    return Err("Enter the text to look for".into());
                }
                RuleKind::Text {
                    op: TEXTS[at(TEXT_OP)].0,
                    text,
                }
            }
            DATE => RuleKind::Dates(DATES[at(PERIOD)].0.into()),
            BLANK => match at(BLANK_IS) {
                n @ (0 | 1) => RuleKind::Blank(n == 0),
                n => RuleKind::Error(n == 2),
            },
            SAME if at(UNIQUE) == 1 => RuleKind::Unique,
            SAME => RuleKind::Duplicate,
            TOP => {
                let percent = at(PERCENT) == 1;
                let most = if percent { 100.0 } else { 1000.0 };
                let count = parse_number(&western_digits(&text(controls, COUNT, cx)), false);
                let count = count.filter(|n| (1.0..=most).contains(n) && n.fract() == 0.0);
                RuleKind::Top {
                    count: count.ok_or(format!("Enter a whole number from 1 to {most}"))? as u32,
                    percent,
                    bottom: at(BOTTOM) == 1,
                }
            }
            AVERAGE => {
                let (below, or_equal, deviations, _) = AVERAGES[at(AVERAGE_IS)];
                RuleKind::Average {
                    below,
                    or_equal,
                    deviations,
                }
            }
            FORMULA => {
                let typed = text(controls, CONDITION, cx);
                let typed = typed.trim().trim_start_matches('=');
                if typed.is_empty() {
                    return Err("Enter a formula, such as =B2>100".into());
                }
                RuleKind::Formula(as_formula(&format!("={typed}"), date1904)?)
            }
            SCALE => match &self.old {
                // Stops set in another program stay with their colors.
                Some((_, old)) if self.same_choice(view, controls, SCALE_IS, old) => {
                    old.kind.clone()
                }
                _ => scale(SCALES[at(SCALE_IS)].1),
            },
            BAR => {
                let (min, max) = match self.old.as_ref().map(|o| &o.1.kind) {
                    Some(RuleKind::Bar { min, max, .. }) => (min.clone(), max.clone()),
                    _ => (Stop::Auto, Stop::Auto),
                };
                RuleKind::Bar {
                    min,
                    max,
                    color: BARS[at(BAR_IS)].1,
                    show_value,
                }
            }
            _ => {
                let (set, _) = ICON_SETS[at(ICONS_ARE)];
                let mut new = icons(set, checked(controls, REVERSE), show_value);
                if let (Some((_, old)), RuleKind::Icons { stops, .. }) = (&self.old, &mut new)
                    && let RuleKind::Icons {
                        stops: known,
                        set: was,
                        ..
                    } = &old.kind
                    && was == set
                {
                    stops.clone_from(known);
                }
                new
            }
        };
        let ranges = read_ranges(&text(controls, RANGES, cx));
        let ranges = ranges.ok_or("Enter the cells to format, such as A1:B9")?;
        let plain = at(KIND) < SCALE;
        let look = match looks().into_iter().nth(at(LOOK)) {
            _ if !plain => Look::default(),
            Some((_, look)) => look,
            None => self
                .old
                .as_ref()
                .map(|o| o.1.look.clone())
                .unwrap_or_default(),
        };
        Ok(Rule {
            ranges,
            kind,
            look,
            stop: plain && checked(controls, STOP),
        })
    }

    /// A list still shows what it showed for the old rule.
    fn same_choice(&self, _: &SheetView, controls: &[Control], which: usize, old: &Rule) -> bool {
        let RuleKind::Scale(stops) = &old.kind else {
            return false;
        };
        let colors: Vec<u32> = stops.iter().map(|s| s.1).collect();
        let first = SCALES.iter().position(|s| s.1 == colors).unwrap_or(0);
        chosen(controls, which) == first
    }
}

impl Dialog for EditRule {
    fn title(&self) -> SharedString {
        match self.old {
            Some(_) => "Change the rule".into(),
            None => "Format cells by a rule".into(),
        }
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let at = |i| chosen(controls, i);
        let mut rows = vec![Row::new("Look at", [KIND])];
        let kind = at(KIND);
        match kind {
            VALUE => {
                rows.push(Row::new("", [RELATION]));
                rows.push(match RELATIONS[at(RELATION)].0.sign() {
                    Some(_) => Row::new("", [A]),
                    None => Row::new("", [A, B]),
                });
            }
            TEXT => rows.push(Row::new("", [TEXT_OP, TEXT_IS])),
            DATE => rows.push(Row::new("", [PERIOD])),
            BLANK => rows.push(Row::new("", [BLANK_IS])),
            SAME => rows.push(Row::new("", [UNIQUE])),
            TOP => rows.push(Row::new("", [BOTTOM, COUNT, PERCENT])),
            AVERAGE => rows.push(Row::new("Values", [AVERAGE_IS])),
            FORMULA => rows.push(Row::new("Is true", [CONDITION])),
            SCALE => rows.push(Row::new("Low to high", [SCALE_IS])),
            BAR => rows.push(Row::new("Color", [BAR_IS])),
            _ => rows.push(Row::new("Set", [ICONS_ARE])),
        }
        if kind < SCALE {
            rows.push(Row::new("Format", [LOOK]));
        }
        rows.push(Row::new("Cells", [RANGES]));
        if kind < SCALE {
            rows.push(Row::new("Skip the rules after this one", [STOP]));
        }
        if kind == ICONS {
            rows.push(Row::new("Turn the order round", [REVERSE]));
        }
        if kind == BAR || kind == ICONS {
            rows.push(Row::new("Show the value too", [SHOW_VALUE]));
        }
        rows
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let rule = self.read(view, controls, cx)?;
        let sheet = view.sheet;
        let result = match &self.old {
            None => view.book.add_rule(sheet, rule),
            Some((i, _)) => {
                let mut rules = view.rules();
                if let Some(r) = rules.get_mut(*i) {
                    *r = rule;
                }
                view.book.set_rules(sheet, rules)
            }
        };
        result.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        if self.old.is_some() {
            view.open_rules(cx);
        }
        Ok(())
    }
}

/// The rules of the sheet, changed only when the dialog is confirmed.
struct ManageRules {
    rules: Vec<Rule>,
}

/// What is done with the rule at `which / ACTIONS`.
const ACTIONS: usize = 4;
const EDIT: usize = 0;
const UP: usize = 1;
const DOWN: usize = 2;
const REMOVE: usize = 3;
const NEW: usize = usize::MAX;

impl Dialog for ManageRules {
    fn title(&self) -> SharedString {
        match self.rules.is_empty() {
            true => "This sheet has no rules yet".into(),
            false => "Rules of this sheet, the first one wins".into(),
        }
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let count = self.rules.len();
        let row = |(i, rule): (usize, &Rule)| {
            let known = !matches!(rule.kind, RuleKind::Other { .. });
            // An empty name keeps the place, so that the buttons line up.
            let buttons = [
                (known, "Edit", EDIT),
                (i > 0, "▲", UP),
                (i + 1 < count, "▼", DOWN),
            ];
            Row {
                buttons: buttons
                    .into_iter()
                    .map(|(on, name, action)| (if on { name } else { "" }, i * ACTIONS + action))
                    .collect(),
                remove: Some(i * ACTIONS + REMOVE),
                ..Row::new(
                    format!("{}  ·  {}", describe(&rule.kind), show_ranges(&rule.ranges)),
                    [],
                )
            }
        };
        // A long list would leave the window; the first ones count most.
        self.rules.iter().enumerate().take(12).map(row).collect()
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        vec![("New rule…", NEW)]
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        if which == NEW {
            view.keep_rules(&self.rules, cx);
            view.open_rule(RuleStart::Greater, cx);
            return false;
        }
        let (i, action) = (which / ACTIONS, which % ACTIONS);
        match action {
            EDIT => {
                view.keep_rules(&self.rules, cx);
                if let Some(rule) = self.rules.get(i) {
                    view.edit_rule(i, rule.clone(), cx);
                }
            }
            UP => self.rules.swap(i, i - 1),
            DOWN => self.rules.swap(i, i + 1),
            _ => {
                self.rules.remove(i);
            }
        }
        false
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        view.keep_rules(&self.rules, cx);
        Ok(())
    }
}

/// A rule in a few words.
fn describe(kind: &RuleKind) -> String {
    let named = |list: &[(&str, &str)], name: &str| {
        let known = list.iter().find(|x| x.0 == name);
        known.map_or(name, |x| x.1).to_owned()
    };
    match kind {
        RuleKind::Compare { op, a, b } => {
            let relation = RELATIONS.iter().find(|r| r.0 == *op).map_or("", |r| r.1);
            let and = b.as_ref().map(|b| format!(" and {}", show_formula(b)));
            let and = and.unwrap_or_default();
            format!("Value {relation} {}{and}", show_formula(a))
        }
        RuleKind::Text { op, text } => {
            let test = TEXTS.iter().find(|t| t.0 == *op).map_or("", |t| t.1);
            format!("Text {test} “{text}”")
        }
        RuleKind::Duplicate => "Duplicates".into(),
        RuleKind::Unique => "Values that appear once".into(),
        RuleKind::Top {
            count,
            percent,
            bottom,
        } => format!(
            "{} {count}{}",
            if *bottom { "Smallest" } else { "Largest" },
            if *percent { "%" } else { "" }
        ),
        RuleKind::Average {
            below,
            or_equal,
            deviations,
        } => {
            let is =
                |x: &&(bool, bool, u32, &str)| (x.0, x.1, x.2) == (*below, *or_equal, *deviations);
            let words = AVERAGES
                .iter()
                .find(is)
                .map_or("compared with the average", |a| a.3);
            format!("Values {words}")
        }
        RuleKind::Blank(true) => BLANKS[0].into(),
        RuleKind::Blank(false) => BLANKS[1].into(),
        RuleKind::Error(true) => BLANKS[2].into(),
        RuleKind::Error(false) => BLANKS[3].into(),
        RuleKind::Dates(name) => format!("Date: {}", named(&DATES, name)),
        RuleKind::Formula(f) => format!("={f}"),
        RuleKind::Scale(_) => "Color scale".into(),
        RuleKind::Bar { .. } => "Data bar".into(),
        RuleKind::Icons { set, .. } => format!("Icons: {}", named(&ICON_SETS, set)),
        RuleKind::Other { .. } => "A rule made in another program".into(),
    }
}

impl SheetView {
    fn rules(&self) -> Vec<Rule> {
        let sheet = self.book.sheet(self.sheet);
        sheet.map(|s| s.rules.clone()).unwrap_or_default()
    }

    /// Puts the list in the sheet if it differs.
    fn keep_rules(&mut self, rules: &[Rule], cx: &mut Context<Self>) {
        if self.rules() != rules {
            let result = self.book.set_rules(self.sheet, rules.to_vec());
            self.message = result.err().map(|e| short_message(&e));
            self.after_book_change(cx);
        }
    }

    fn edit_rule(&mut self, place: usize, rule: Rule, cx: &mut Context<Self>) {
        let dialog = EditRule {
            old: Some((place, rule.clone())),
        };
        let controls = dialog.controls(self, &rule, cx);
        self.open_form(dialog, controls, cx);
    }

    /// Opens the dialog for a new rule on the selected cells.
    pub fn open_rule(&mut self, start: RuleStart, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        use RuleStart as S;
        let compare = |op| RuleKind::Compare {
            op,
            a: String::new(),
            b: None,
        };
        let top = |bottom| RuleKind::Top {
            count: 10,
            percent: false,
            bottom,
        };
        let average = |below| RuleKind::Average {
            below,
            or_equal: false,
            deviations: 0,
        };
        let kind = match start {
            S::Greater => compare(Relation::Greater),
            S::Less => compare(Relation::Less),
            S::Between => compare(Relation::Between),
            S::Equal => compare(Relation::Equal),
            S::Text => RuleKind::Text {
                op: TextTest::Contains,
                text: String::new(),
            },
            S::Dates => RuleKind::Dates("today".into()),
            S::Duplicates => RuleKind::Duplicate,
            S::Top => top(false),
            S::Bottom => top(true),
            S::AboveAverage => average(false),
            S::BelowAverage => average(true),
            S::Formula => RuleKind::Formula(String::new()),
        };
        let [(_, look), ..] = looks();
        let rule = Rule {
            ranges: self.rects().into_iter().map(Into::into).collect(),
            kind,
            look,
            stop: false,
        };
        let dialog = EditRule { old: None };
        let controls = dialog.controls(self, &rule, cx);
        self.open_form(dialog, controls, cx);
    }

    /// Opens the list of the sheet's rules.
    pub fn open_rules(&mut self, cx: &mut Context<Self>) {
        if self.finish_edit(cx) {
            let rules = self.rules();
            self.open_form(ManageRules { rules }, Vec::new(), cx);
        }
    }

    fn add_rule(&mut self, kind: RuleKind, cx: &mut Context<Self>) {
        let ranges = self.rects().into_iter().map(Into::into).collect();
        self.formatting(cx, |book, sheet, _| {
            let rule = Rule {
                ranges,
                kind,
                look: Look::default(),
                stop: false,
            };
            book.add_rule(sheet, rule)
        });
    }

    /// Colors the selected cells from the lowest to the highest value.
    pub fn add_scale(&mut self, colors: &[u32], cx: &mut Context<Self>) {
        self.add_rule(scale(colors), cx);
    }

    pub fn add_bars(&mut self, color: u32, cx: &mut Context<Self>) {
        let kind = RuleKind::Bar {
            min: Stop::Auto,
            max: Stop::Auto,
            color,
            show_value: true,
        };
        self.add_rule(kind, cx);
    }

    /// `set` is the name of an icon set in the file format, such as
    /// `3Arrows`.
    pub fn add_icons(&mut self, set: &str, cx: &mut Context<Self>) {
        self.add_rule(icons(set, false, true), cx);
    }

    /// Takes the rules off the selected cells, or off the whole sheet.
    pub fn clear_rules(&mut self, all: bool, cx: &mut Context<Self>) {
        if all {
            let whole = Rect::whole_sheet();
            return self.formatting(cx, |book, sheet, _| book.clear_rules(sheet, whole));
        }
        self.on_each("Clear rules", cx, |book, sheet, r| {
            book.clear_rules(sheet, r)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_ranges_read_back() {
        for (typed, formula) in [
            ("5", "5"),
            ("५", "5"),
            ("12/22/2026", "46378"),
            ("Hari", "\"Hari\""),
            ("5\" pipe", "\"5\"\" pipe\""),
            ("=a1+1", "A1+1"),
        ] {
            assert_eq!(as_formula(typed, false).as_deref(), Ok(formula));
        }
        assert!(as_formula("=A1+", false).is_err() && as_formula(" ", false).is_err());
        for (formula, shown) in [
            ("5", "5"),
            ("\"5\"\" pipe\"", "5\" pipe"),
            ("A1+1", "=A1+1"),
        ] {
            assert_eq!(show_formula(formula), shown);
        }
        assert_eq!(show_formula("\"a\"&\"b\""), "=\"a\"&\"b\"");
        let ranges = read_ranges("a1:B9, d4").unwrap();
        assert_eq!(show_ranges(&ranges), "A1:B9, D4");
        for bad in ["", "A1:", "5", "Sheet9!A1", "A1+1"] {
            assert_eq!(read_ranges(bad), None, "{bad}");
        }
    }

    #[test]
    fn icons_split_the_values_evenly() {
        let RuleKind::Icons { stops, .. } = icons("3Flags", false, true) else {
            panic!()
        };
        let expected = ["0", "33", "67"].map(|p| Stop::Percent(p.into()));
        assert_eq!(stops, expected);
    }
}
