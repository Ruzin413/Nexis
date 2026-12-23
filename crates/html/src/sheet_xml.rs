//! `XML Spreadsheet`, which Excel gives beside HTML: what is in the cells
//! and not only what they show.

use std::collections::HashMap;

use ed_model::doc::{
    Align, CharFormat, Color, FontRef, Link, ParaFormat, Paragraph, RichText, Twips, Underline,
    VerticalAlign,
};
use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::content::{Block, Cell, Line, LineKind, MAX_CELLS, Para, Row, Table, Upright, Value};

const MAX_COLUMNS: usize = 16_384;
const MAX_ROWS: usize = 1_048_576;
/// Text a cell can hold, in bytes at most.
const MAX_TEXT: usize = 32_767 * 4;

#[derive(Clone, Default)]
struct Look {
    chars: CharFormat,
    fill: Option<u32>,
    lines: [Option<Line>; 4],
    align: Option<Align>,
    upright: Option<Upright>,
    wrap: bool,
    number_format: Option<String>,
}

/// The first sheet in it. `None` when it is not such a file, or a wrong one.
/// Formulas are as Excel writes them there, in R1C1 style.
pub fn read_sheet(xml: &str) -> Option<Table> {
    let mut reader = Reader::from_str(xml);
    let mut s = State::default();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => s.start(&e)?,
            Event::Empty(e) => {
                s.start(&e)?;
                s.end(local(e.name().as_ref()));
            }
            Event::End(e) => {
                s.end(local(e.name().as_ref()));
                if s.done {
                    break;
                }
            }
            Event::Text(t) => s.write(&t.xml10_content()),
            Event::CData(t) => s.write(&t.xml10_content()),
            Event::GeneralRef(r) => match r.resolve_char_ref().ok()? {
                Some(c) => s.write(c.encode_utf8(&mut [0; 4])),
                None => s.write(resolve_predefined_entity(&r.xml10_content())?),
            },
            Event::Eof => break,
            _ => {}
        }
    }
    s.table()
}

#[derive(Default)]
struct State {
    looks: HashMap<String, Look>,
    /// The style that is read now.
    look: Option<(String, Look)>,
    rows: Vec<Row>,
    /// By the column: how many rows below are still covered.
    covered: Vec<usize>,
    columns: Vec<Option<Twips>>,
    /// The next column that `Column` tells about.
    column: usize,
    /// The next place in the row that is read.
    at: usize,
    cell: Option<(Cell, Look, Option<String>)>,
    data: bool,
    text: String,
    count: usize,
    found: bool,
    done: bool,
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        if local(key) != name {
            return None;
        }
        let v = a.normalized_value(XmlVersion::Implicit1_0).ok()?;
        Some(v.into_owned())
    })
}

fn count(e: &BytesStart<'_>, name: &str) -> Option<usize> {
    attr(e, name)?.trim().parse().ok()
}

fn points(e: &BytesStart<'_>, name: &str) -> Option<Twips> {
    let v: f32 = attr(e, name)?.trim().parse().ok()?;
    (0.0..=10_000.0)
        .contains(&v)
        .then(|| (v * 20.0).round() as Twips)
}

fn color(e: &BytesStart<'_>, name: &str) -> Option<u32> {
    let v = attr(e, name)?;
    let hex = v.strip_prefix('#').filter(|h| h.len() == 6)?;
    u32::from_str_radix(hex, 16).ok()
}

fn is_on(e: &BytesStart<'_>, name: &str) -> bool {
    attr(e, name).is_some_and(|v| v == "1")
}

impl State {
    fn start(&mut self, e: &BytesStart<'_>) -> Option<()> {
        let name = e.name();
        let name = local(name.as_ref());
        if self.look.is_some() {
            self.style(name, e);
            return Some(());
        }
        match name {
            "Style" => {
                let parent = attr(e, "Parent").and_then(|p| self.looks.get(&p));
                let base = parent.or_else(|| self.looks.get("Default"));
                self.look = Some((attr(e, "ID")?, base.cloned().unwrap_or_default()));
            }
            "Table" => self.found = true,
            "Column" => {
                let at = count(e, "Index").map_or(self.column, |i| i.saturating_sub(1));
                let span = count(e, "Span").unwrap_or(0);
                let end = at.checked_add(span)?.checked_add(1)?;
                if end > MAX_COLUMNS {
                    return None;
                }
                // Those that no cell is in say nothing of use.
                if self.columns.len() < end {
                    self.columns.resize(end, None);
                }
                self.columns[at..end].fill(points(e, "Width"));
                self.column = end;
            }
            "Row" => {
                let next = self.rows.len();
                let at = count(e, "Index").map_or(next, |i| i.saturating_sub(1));
                if at < next || at >= MAX_ROWS {
                    return None;
                }
                while self.rows.len() < at {
                    self.next_row(Row::default());
                }
                let row = Row {
                    height: points(e, "Height"),
                    ..Row::default()
                };
                self.next_row(row);
                self.at = 0;
            }
            "Cell" => {
                let first = match count(e, "Index") {
                    Some(i) => i.checked_sub(1)?,
                    None => {
                        let covered = |c: usize| self.covered.get(c).is_some_and(|n| *n > 0);
                        (self.at..).find(|c| !covered(*c))?
                    }
                };
                let columns = count(e, "MergeAcross").unwrap_or(0).checked_add(1)?;
                let rows = count(e, "MergeDown").unwrap_or(0).checked_add(1)?;
                let end = first.checked_add(columns)?;
                self.count = self.count.checked_add(columns.checked_mul(rows)?)?;
                let wrong = end > MAX_COLUMNS || rows > MAX_ROWS || self.count > MAX_CELLS;
                if wrong || self.rows.is_empty() || first < self.at {
                    return None;
                }
                if self.covered.len() < end {
                    self.covered.resize(end, 0);
                }
                if self.covered[first..end].iter().any(|n| *n > 0) {
                    return None;
                }
                self.covered[first..end].fill(rows);
                self.at = end;
                let style = attr(e, "StyleID").and_then(|s| self.looks.get(&s));
                let look = style.or_else(|| self.looks.get("Default")).cloned();
                let formula = attr(e, "Formula");
                let formula = formula.and_then(|f| Some(f.strip_prefix('=')?.to_string()));
                let cell = Cell {
                    column: first,
                    columns,
                    rows,
                    formula,
                    ..Cell::default()
                };
                self.cell = Some((cell, look.unwrap_or_default(), attr(e, "HRef")));
            }
            "Data" => {
                self.text.clear();
                self.data = true;
                if let Some((cell, _, _)) = &mut self.cell {
                    cell.value = Some(match attr(e, "Type").as_deref() {
                        // Read when its text is known.
                        Some("Number") => Value::Number(0.0),
                        Some("DateTime") => Value::Number(f64::NAN),
                        Some("Boolean") => Value::Bool(false),
                        Some("Error") => Value::Error,
                        _ => Value::Text,
                    });
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Of what the cells above cover a row less is left.
    fn next_row(&mut self, row: Row) {
        // The first row has nothing above it.
        if !self.rows.is_empty() {
            for c in &mut self.covered {
                *c = c.saturating_sub(1);
            }
        }
        self.rows.push(row);
    }

    fn write(&mut self, text: &str) {
        if self.data && self.text.len() + text.len() <= MAX_TEXT {
            self.text.push_str(text);
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "Style" => {
                if let Some((id, look)) = self.look.take() {
                    self.looks.insert(id, look);
                }
            }
            "Data" => {
                self.data = false;
                let text = self.text.trim();
                let Some((cell, _, _)) = &mut self.cell else {
                    return;
                };
                cell.value = match cell.value.take() {
                    Some(Value::Number(n)) if n.is_nan() => serial(text).map(Value::Number),
                    Some(Value::Number(_)) => {
                        let n = text.parse().ok().filter(|n: &f64| n.is_finite());
                        n.map(Value::Number)
                    }
                    Some(Value::Bool(_)) => Some(Value::Bool(text == "1")),
                    other => other,
                };
            }
            "Cell" => {
                let Some((mut cell, look, url)) = self.cell.take() else {
                    return;
                };
                let mut chars = look.chars;
                if let Some(url) = url.and_then(|u| crate::look::safe_link(&u)) {
                    chars.link = Some(Link {
                        url: Some(url),
                        ..Link::default()
                    });
                }
                let text = std::mem::take(&mut self.text);
                let text = RichText::plain(&crate::read::clean(&text), chars);
                cell.blocks = vec![Block::Para(Para {
                    text: Paragraph {
                        text,
                        format: ParaFormat::default(),
                    },
                    ..Para::default()
                })];
                cell.fill = look.fill;
                cell.lines = look.lines;
                cell.align = look.align;
                cell.upright = look.upright;
                cell.no_wrap = !look.wrap;
                cell.number_format = look.number_format;
                if let Some(row) = self.rows.last_mut() {
                    row.cells.push(cell);
                }
            }
            "Table" => self.done = true,
            _ => {}
        }
    }

    fn style(&mut self, name: &str, e: &BytesStart<'_>) {
        let Some((_, look)) = &mut self.look else {
            return;
        };
        match name {
            "Alignment" => {
                look.align = match attr(e, "Horizontal").as_deref() {
                    Some("Left") => Some(Align::Left),
                    Some("Center" | "CenterAcrossSelection") => Some(Align::Center),
                    Some("Right") => Some(Align::Right),
                    Some("Justify" | "Distributed") => Some(Align::Justify),
                    _ => None,
                };
                look.upright = match attr(e, "Vertical").as_deref() {
                    Some("Top") => Some(Upright::Top),
                    Some("Center") => Some(Upright::Middle),
                    _ => Some(Upright::Bottom),
                };
                look.wrap = is_on(e, "WrapText");
            }
            "Borders" => look.lines = [None; 4],
            "Border" => {
                let side = match attr(e, "Position").as_deref() {
                    Some("Left") => 0,
                    Some("Right") => 1,
                    Some("Top") => 2,
                    Some("Bottom") => 3,
                    _ => return,
                };
                let weight = count(e, "Weight").unwrap_or(1);
                let kind = match attr(e, "LineStyle").as_deref() {
                    Some("Continuous") if weight == 0 => LineKind::Hair,
                    Some("Continuous") => LineKind::Solid,
                    Some("Dash") => LineKind::Dashed,
                    Some("Dot") => LineKind::Dotted,
                    Some("DashDot" | "SlantDashDot") => LineKind::DotDash,
                    Some("DashDotDot") => LineKind::DotDotDash,
                    Some("Double") => LineKind::Double,
                    _ => return,
                };
                look.lines[side] = Some(Line {
                    kind,
                    width: [2, 4, 12, 18][weight.min(3)],
                    color: color(e, "Color"),
                });
            }
            "Font" => {
                let on = |name: &str| is_on(e, name).then_some(true);
                let (bold, italic) = (on("Bold"), on("Italic"));
                let name = attr(e, "FontName").filter(|n| n.len() <= 100);
                let name = name.map(FontRef::Name);
                let size = attr(e, "Size").and_then(|s| s.parse::<f32>().ok());
                let size = size.filter(|s| (1.0..=409.0).contains(s));
                let size = size.map(|s| (s * 2.0).round() as u32);
                look.chars = CharFormat {
                    bold,
                    bold_cs: bold,
                    italic,
                    italic_cs: italic,
                    font_cs: name.clone(),
                    font: name,
                    size,
                    size_cs: size,
                    color: color(e, "Color").map(Color::Rgb),
                    strike: on("StrikeThrough"),
                    underline: match attr(e, "Underline").as_deref() {
                        Some("Double" | "DoubleAccounting") => Some(Underline::Double),
                        Some("Single" | "SingleAccounting") => Some(Underline::Single),
                        _ => None,
                    },
                    vertical: match attr(e, "VerticalAlign").as_deref() {
                        Some("Superscript") => Some(VerticalAlign::Superscript),
                        Some("Subscript") => Some(VerticalAlign::Subscript),
                        _ => None,
                    },
                    ..CharFormat::default()
                };
            }
            "Interior" => look.fill = color(e, "Color"),
            "NumberFormat" => {
                look.number_format = attr(e, "Format").filter(|f| f.len() <= 255);
            }
            _ => {}
        }
    }

    fn table(mut self) -> Option<Table> {
        if !self.found {
            return None;
        }
        let cells = self.rows.iter().flat_map(|r| &r.cells);
        let wide = cells.map(|c| c.column + c.columns).max()?;
        self.columns.resize(wide, None);
        // Excel tells how high every row is; only those set by hand matter,
        // and those it does not tell apart.
        Some(Table {
            columns: self.columns,
            rows: self.rows,
            ..Table::default()
        })
    }
}

/// `2023-03-15T12:00:00.000` as Excel counts days: 1 is 1 January 1900, and
/// that year has a 29 February.
fn serial(text: &str) -> Option<f64> {
    let (date, time) = text.split_once('T').unwrap_or((text, ""));
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1899..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days since 1 March of the year 0, with the leap day last.
    let (year, month) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + d - 1;
    // 30 December 1899 is 693_899 by that count.
    let mut n = (days - 693_899) as f64;
    if n < 61.0 && n > 0.0 {
        n -= 1.0;
    }
    let mut part = time
        .splitn(3, ':')
        .map(|p| p.parse::<f64>().ok().unwrap_or(0.0));
    let mut next = || {
        part.next()
            .filter(|p| (0.0..=60.0).contains(p))
            .unwrap_or(0.0)
    };
    let seconds = next() * 3600.0 + next() * 60.0 + next();
    Some(n + seconds / 86_400.0)
}

/// The code behind a name that Excel gives to a number format, there and in
/// HTML.
pub fn number_code(name: &str) -> &str {
    match name {
        "General Number" => "General",
        "Standard" => "#,##0.00",
        "Fixed" => "0.00",
        "Percent" => "0.00%",
        "Scientific" => "0.00E+00",
        "Currency" => "$#,##0.00_);[Red]($#,##0.00)",
        "Euro Currency" => "[$€-2] #,##0.00_);[Red]([$€-2] #,##0.00)",
        "General Date" => "m/d/yyyy h:mm",
        "Short Date" => "m/d/yyyy",
        "Medium Date" => "d-mmm-yy",
        "Long Date" => "dddd, mmmm d, yyyy",
        "Long Time" => "h:mm:ss AM/PM",
        "Medium Time" => "h:mm AM/PM",
        "Short Time" => "h:mm",
        "Yes/No" => "\"Yes\";\"Yes\";\"No\"",
        "True/False" => "\"True\";\"True\";\"False\"",
        "On/Off" => "\"On\";\"On\";\"Off\"",
        code => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_as_excel_does() {
        // As Excel shows these numbers as dates.
        for (text, n) in [
            ("2023-03-15T00:00:00.000", 45_000.0),
            ("1900-01-01T00:00:00.000", 1.0),
            ("1900-02-28T00:00:00.000", 59.0),
            ("1900-03-01T00:00:00.000", 61.0),
            ("2000-02-29T12:00:00.000", 36_585.5),
            ("9999-12-31T00:00:00.000", 2_958_465.0),
            ("1899-12-31T06:00:00.000", 0.25),
        ] {
            assert_eq!(serial(text), Some(n), "{text}");
        }
        assert_eq!(serial("2023-13-01"), None);
        assert_eq!(serial("today"), None);
    }
}
