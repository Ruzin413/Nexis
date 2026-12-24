//! A dashboard set from a short description: large numbers on top, charts
//! and small tables below, two beside each other. Everything stays live:
//! grouped numbers are formulas on a sheet of their own, and charts and
//! cells follow them.

use std::collections::HashMap;

use ed_ai_client::serde_json::{Value, json};
use ed_ai_tools::{DashPart, Dashboard, PartKind, PrintArgs, Range, quote_sheet};
use ed_grid::nav::cell_name;
use ed_grid::{Book, Merge, Rect, format};
use ed_model::sheet::{
    Anchor, Border, BorderLine, CellRef, CellValue, Corner, HAlign, Style, VAlign, apply_tint,
};
use ed_slides::charts::{Kind, Stacking};

use super::sheet_hands::{column, print, shown, usual_format, words};

/// Twelve columns between two margins, in characters.
const COLUMNS: u32 = 12;
const COLUMN: f64 = 10.0;
const MARGIN: f64 = 2.5;
/// Rows of a chart, with its title.
const CHART_ROWS: u32 = 15;
/// Numbers beside each other.
const IN_ROW: usize = 4;
/// The most entries of a chart, of a pie and of a table, unless it says.
const MOST: (usize, usize, usize) = (12, 6, 10);
/// Records looked through for the entries of a group.
const MOST_RECORDS: u32 = 200_000;
/// More than this many dates apart are shown by month.
const DAYS: f64 = 45.0;

/// What the records of one entry come to.
#[derive(Clone, Copy)]
struct Size {
    records: f64,
    numbers: f64,
    sum: f64,
    min: f64,
    max: f64,
}

impl Default for Size {
    fn default() -> Self {
        Size {
            records: 0.0,
            numbers: 0.0,
            sum: 0.0,
            min: f64::MAX,
            max: f64::MIN,
        }
    }
}

impl Size {
    fn add(&mut self, n: f64) {
        self.numbers += 1.0;
        self.sum += n;
        self.min = self.min.min(n);
        self.max = self.max.max(n);
    }

    fn of(&self, calc: &str) -> f64 {
        match calc {
            "count" => self.records,
            "average" => self.sum / self.numbers.max(1.0),
            "min" => self.min,
            "max" => self.max,
            _ => self.sum,
        }
    }
}

struct Colors {
    band: u32,
    accent: u32,
    pale: u32,
    line: u32,
}

/// Work on the two sheets of a dashboard.
struct Maker<'a> {
    book: &'a mut Book,
    sheet: usize,
    /// The sheet with the grouped numbers, once there is one, and its next
    /// free column.
    data: Option<(usize, u32)>,
    name: String,
    colors: Colors,
    notes: Vec<String>,
}

fn at(row: u32, col: u32) -> CellRef {
    CellRef { row, col }
}

fn area(top: u32, left: u32, rows: u32, cols: u32) -> Rect {
    Rect::spanning(
        at(top, left),
        at(top + rows.max(1) - 1, left + cols.max(1) - 1),
    )
}

/// The cell as formulas on other sheets write it.
fn absolute(sheet: &str, r: Rect) -> String {
    let one = |at: CellRef| {
        let name = cell_name(at);
        let digits = name.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
        format!("${}${}", &name[..digits], &name[digits..])
    };
    let cells = match r.is_cell() {
        true => one(r.top_left()),
        false => format!("{}:{}", one(r.top_left()), one(at(r.bottom, r.right))),
    };
    format!("{}!{cells}", quote_sheet(sheet))
}

/// How many entries go into each row: 5 are 3 and 2.
fn rows_of(n: usize) -> Vec<usize> {
    let rows = n.div_ceil(IN_ROW);
    (0..rows)
        .map(|i| n / rows + usize::from(i < n % rows))
        .collect()
}

/// A free name for a sheet that Excel takes.
pub(super) fn sheet_name(book: &Book, wanted: &str) -> String {
    let good: String = wanted
        .chars()
        .filter(|c| !r":\/?*[]'".contains(*c) && !c.is_control())
        .take(25)
        .collect();
    let base = match good.trim() {
        "" => "Dashboard",
        name => name,
    };
    let taken = |n: &str| {
        let sheets = &book.workbook().sheets;
        sheets
            .iter()
            .any(|s| s.name.to_lowercase() == n.to_lowercase())
    };
    let more = (2..).map(|i| format!("{base} {i}"));
    let mut all = std::iter::once(base.to_owned()).chain(more);
    all.find(|n| !taken(n)).unwrap_or_default()
}

fn new_sheet(book: &mut Book, name: &str) -> Result<usize, String> {
    let sheet = book.add_sheet().map_err(|e| format!("{e}."))?;
    let name = sheet_name(book, name);
    book.rename_sheet(sheet, &name)
        .map_err(|e| format!("{e}."))?;
    Ok(sheet)
}

/// Text that is no formula, however it begins.
fn plain(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.starts_with(['=', '+', '-', '@', '\'']) {
        true => format!("'{text}"),
        false => text,
    }
}

/// A formula of the model: it stands on a new sheet, so cells without the
/// name of theirs would be the empty ones around it.
fn formula(text: &str) -> Result<String, String> {
    let text = text.trim();
    let text = format!("={}", text.trim_start_matches('='));
    let mut quoted = false;
    let bare: String = text
        .chars()
        .filter(|c| {
            quoted ^= *c == '"';
            !quoted
        })
        .collect();
    let named = bare.contains(['!', '[']);
    let mut words = bare.split(|c: char| !c.is_ascii_alphanumeric() && c != '$');
    let cell = |w: &str| {
        let w = w.replace('$', "");
        let letters = w.chars().take_while(char::is_ascii_uppercase).count();
        (1..=3).contains(&letters)
            && w.len() > letters
            && w[letters..].bytes().all(|b| b.is_ascii_digit())
    };
    match !named && words.any(cell) {
        true => Err(format!(
            "{text} names cells without their sheet. Write it as =SUM(Data!D2:D90) or with the name of a table."
        )),
        false => Ok(text),
    }
}

impl Maker<'_> {
    fn enter(&mut self, sheet: usize, cells: &[(CellRef, String)]) -> Result<(), String> {
        self.book
            .enter_many(sheet, "Dashboard", cells)
            .map_err(words)
    }

    fn style(&mut self, r: Rect, change: impl Fn(&mut Style)) -> Result<(), String> {
        self.book
            .format_range(self.sheet, r, "Dashboard", change)
            .map_err(words)
    }

    fn height(&mut self, row: u32, points: f64) -> Result<(), String> {
        self.book
            .set_row_height(self.sheet, row, row, Some(points))
            .map_err(words)
    }

    /// One cell over several columns with a text or formula.
    fn put(&mut self, r: Rect, text: &str, change: impl Fn(&mut Style)) -> Result<(), String> {
        if !text.is_empty() {
            self.enter(self.sheet, &[(r.top_left(), text.to_owned())])?;
        }
        if !r.is_cell() {
            self.book.merge(self.sheet, r, Merge::One).map_err(words)?;
        }
        self.style(r, change)
    }

    /// The numbers of a group as formulas: headers, then each entry with its
    /// result. Gives the cells on the sheet of the data.
    fn grouped(&mut self, p: &DashPart, r: &Range, most: usize) -> Result<(usize, Rect), String> {
        let by = column(self.book, r, p.by.as_deref().unwrap_or_default())?;
        let calc = p.calc.trim().to_lowercase();
        let value = match (&p.value, calc.as_str()) {
            (Some(v), _) => column(self.book, r, v)?,
            (None, "count") => by,
            (None, _) => {
                return Err("Say in value which column to work out, or take calc count.".into());
            }
        };
        let first = r.first.row + 1;
        let last = r.last.row.min(first + MOST_RECORDS);
        if last < first {
            return Err("The source has a header but no records.".into());
        }
        let source = self.book.sheet(r.sheet).ok_or("There is no such sheet.")?;
        // The name of a table goes on being right when records are added.
        let table = source
            .tables
            .iter()
            .find(|t| t.range.top == r.first.row && t.range.left == r.first.col && t.header);
        let cells = |col: u32| match table
            .and_then(|t| Some((t, t.columns.get((col - t.range.left) as usize)?)))
        {
            Some((t, c)) => format!("{}[{}]", t.name, ed_model::sheet::escaped(&c.name)),
            None => absolute(&source.name, Rect::spanning(at(first, col), at(last, col))),
        };
        let (keys, values) = (cells(by), cells(value));
        // Each entry with what decides its place: its size.
        let mut found: Vec<(CellValue, Size)> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for row in first..=last {
            let Some(cell) = source.cells.get(&at(row, by)) else {
                continue;
            };
            let id = match &cell.value {
                CellValue::Number(n) => format!("n{n}"),
                CellValue::Text(t) if !t.trim().is_empty() => format!("t{}", t.to_lowercase()),
                CellValue::Bool(b) => format!("b{b}"),
                _ => continue,
            };
            let i = *seen.entry(id).or_insert_with(|| {
                found.push((cell.value.clone(), Size::default()));
                found.len() - 1
            });
            if let Some(CellValue::Number(n)) = source.cells.get(&at(row, value)).map(|c| &c.value)
            {
                found[i].1.add(*n);
            }
            found[i].1.records += 1.0;
        }
        let head = |col: u32| self.book.edit_text(r.sheet, at(r.first.row, col));
        let (by_name, value_name) = (head(by), head(value));
        let style = |col: u32| {
            let cell = source.cells.get(&at(first, col));
            cell.map(|c| self.book.style(c.style).number_format.clone())
                .unwrap_or_default()
        };
        let (by_code, code) = (style(by), style(value));
        let sizes = found.iter().map(|(_, s)| s.of(&calc).abs());
        let largest = usual_format(sizes.fold(0.0, f64::max));
        let days: Vec<f64> = found
            .iter()
            .filter_map(|(v, _)| match v {
                CellValue::Number(n) => Some(*n),
                _ => None,
            })
            .collect();
        let dates = !days.is_empty()
            && days.len() == found.len()
            && matches!(
                format::kind(&by_code),
                format::Kind::Date { date: true, .. }
            );
        let unit = dates.then(|| {
            let (a, b) = days
                .iter()
                .fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
            match p.dates_by.as_deref().map(str::trim) {
                Some("year") => 12,
                Some("quarter") => 3,
                Some("month") => 1,
                Some("day") => 0,
                _ if b - a > DAYS => 1,
                _ => 0,
            }
        });
        let result = |test: &str| {
            let some = |name: &str| format!("={name}({values},{test})");
            match calc.as_str() {
                "count" => format!("=COUNTIFS({test})"),
                "average" => format!("=IFERROR(AVERAGEIFS({values},{test}),0)"),
                "min" => some("MINIFS"),
                "max" => some("MAXIFS"),
                _ => some("SUMIFS"),
            }
        };
        let (sheet, left) = match self.data {
            Some(d) => d,
            None => {
                let name = format!("{} data", self.name.chars().take(18).collect::<String>());
                (new_sheet(self.book, &name)?, 0)
            }
        };
        self.data = Some((sheet, left + 3));
        let title = match calc.as_str() {
            "" | "sum" => value_name.clone(),
            "count" => "Count".to_owned(),
            c => format!("{value_name}, {c}"),
        };
        let mut entries = vec![
            (at(0, left), plain(&by_name)),
            (at(0, left + 1), plain(&title)),
        ];
        let count;
        match unit {
            // One entry for each month between the first and the last.
            Some(months) => {
                let start = format!("MIN({keys})");
                let begin = match months {
                    0 => format!("=INT({start})"),
                    3 => format!("=DATE(YEAR({start}),3*INT((MONTH({start})-1)/3)+1,1)"),
                    12 => format!("=DATE(YEAR({start}),1,1)"),
                    _ => format!("=DATE(YEAR({start}),MONTH({start}),1)"),
                };
                let next = |cell: &str| match months {
                    0 => format!("{cell}+1"),
                    m => format!("EDATE({cell},{m})"),
                };
                let (a, b) = days
                    .iter()
                    .fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
                let long = match months {
                    0 => b.floor() - a.floor(),
                    m => {
                        month_of(b, self.book).div_euclid(m) as f64
                            - month_of(a, self.book).div_euclid(m) as f64
                    }
                };
                count = (long.max(0.0) as usize + 1).min(p.top.unwrap_or(120).clamp(1, 366));
                for i in 0..count as u32 {
                    let key = cell_name(at(i + 1, left));
                    entries.push((
                        at(i + 1, left),
                        match i {
                            0 => begin.clone(),
                            _ => format!("={}", next(&cell_name(at(i, left)))),
                        },
                    ));
                    let test = format!("{keys},\">=\"&{key},{keys},\"<\"&{}", next(&key));
                    entries.push((at(i + 1, left + 1), result(&test)));
                }
            }
            None => {
                let put = |v: &CellValue| match v {
                    CellValue::Number(n) => format!("{n}"),
                    CellValue::Bool(b) => b.to_string().to_uppercase(),
                    CellValue::Text(t) => format!("'{t}"),
                    _ => String::new(),
                };
                let all = found.len();
                let line = |i: usize, v: &CellValue| {
                    let row = i as u32 + 1;
                    let test = format!("{keys},{}", cell_name(at(row, left)));
                    [(at(row, left), put(v)), (at(row, left + 1), result(&test))]
                };
                let limit = p.top.unwrap_or(most).clamp(1, 40);
                // Numbers such as years keep their order, names go by size.
                let ordered = days.len() == all && p.top.is_none();
                if ordered {
                    found.sort_by(|a, b| match (&a.0, &b.0) {
                        (CellValue::Number(a), CellValue::Number(b)) => a.total_cmp(b),
                        _ => std::cmp::Ordering::Equal,
                    });
                } else {
                    found.sort_by(|a, b| b.1.of(&calc).total_cmp(&a.1.of(&calc)));
                }
                count = found.len().min(limit);
                // A bar chart begins at the bottom: the largest stands on top.
                if p.kind == PartKind::Chart && p.look.trim().eq_ignore_ascii_case("bar") {
                    found[..count].reverse();
                }
                entries.extend(
                    found[..count]
                        .iter()
                        .enumerate()
                        .flat_map(|(i, (v, _))| line(i, v)),
                );
                if all > count {
                    self.notes.push(format!(
                        "\u{201c}{}\u{201d} shows the {} {count} of {all}.",
                        p.title,
                        if ordered { "first" } else { "largest" }
                    ));
                }
            }
        }
        self.enter(sheet, &entries)?;
        let date = match unit {
            Some(0) | None => by_code,
            Some(12) => "yyyy".to_owned(),
            Some(_) => "mmm yyyy".to_owned(),
        };
        let long = count as u32;
        let label = "Dashboard";
        let result = p.format.clone().unwrap_or(match calc.as_str() {
            "count" => "#,##0".to_owned(),
            _ if code.is_empty() || code == "General" => {
                let largest = largest.unwrap_or_default().to_owned();
                if largest.is_empty() { code } else { largest }
            }
            _ => code,
        });
        self.book
            .format_range(sheet, area(1, left, long, 1), label, |s| {
                s.number_format.clone_from(&date)
            })
            .map_err(words)?;
        self.book
            .format_range(sheet, area(1, left + 1, long, 1), label, |s| {
                s.number_format.clone_from(&result)
            })
            .map_err(words)?;
        self.book
            .format_range(sheet, area(0, left, 1, 2), label, |s| s.bold = true)
            .map_err(words)?;
        self.book
            .set_col_widths(sheet, left, left + 1, Some(18.0))
            .map_err(words)?;
        Ok((sheet, area(0, left, long + 1, 2)))
    }

    /// A row of large numbers; gives the first row below them.
    fn numbers(&mut self, top: u32, parts: &[&(DashPart, Option<Range>)]) -> Result<u32, String> {
        let wide = COLUMNS / parts.len().max(1) as u32;
        for (row, points) in [
            (top, 20.0),
            (top + 1, 34.0),
            (top + 2, 18.0),
            (top + 3, 10.0),
        ] {
            self.height(row, points)?;
        }
        for (i, (p, source)) in parts.iter().enumerate() {
            let left = 1 + i as u32 * wide;
            let text = match (p.formula.trim(), source) {
                (_, Some(_)) if p.by.is_some() => String::new(),
                ("", Some(r)) => {
                    let col = column(self.book, r, p.value.as_deref().unwrap_or_default())?;
                    let name = self
                        .book
                        .sheet(r.sheet)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    let cells = Rect::spanning(
                        at(r.first.row + 1, col),
                        at(r.last.row.max(r.first.row + 1), col),
                    );
                    let function = match p.calc.trim().to_lowercase().as_str() {
                        "average" => "AVERAGE",
                        "count" => "COUNTA",
                        "min" => "MIN",
                        "max" => "MAX",
                        _ => "SUM",
                    };
                    format!("={function}({})", absolute(&name, cells))
                }
                (text, _) => formula(text)?,
            };
            let mut note = match p.note.trim().starts_with('=') {
                true => formula(&p.note)?,
                false => plain(&p.note),
            };
            // The name of the best one, such as a shop, over its number.
            let text = match (&p.by, source) {
                (Some(_), Some(r)) => {
                    let all = DashPart {
                        top: Some(40),
                        ..p.clone()
                    };
                    let (sheet, cells) = self.grouped(&all, r, 40)?;
                    let name = self.book.sheet(sheet).map(|s| s.name.clone());
                    let name = name.unwrap_or_default();
                    let column = |col: u32| {
                        let cells = Rect {
                            top: cells.top + 1,
                            left: col,
                            right: col,
                            ..cells
                        };
                        absolute(&name, cells)
                    };
                    let (names, values) = (column(cells.left), column(cells.right));
                    let words = match note.as_str() {
                        "" => String::new(),
                        words if words.starts_with('=') => String::new(),
                        words => format!("&\" {}\"", words.replace('"', "\"\"")),
                    };
                    note = format!("=TEXT(MAX({values}),\"#,##0\"){words}");
                    format!("=INDEX({names},MATCH(MAX({values}),{values},0))")
                }
                _ => text,
            };
            let Colors { accent, pale, .. } = self.colors;
            let card = |s: &mut Style| {
                s.fill_color = Some(pale);
                s.h_align = HAlign::Left;
                s.indent = 1;
                s.v_align = VAlign::Center;
            };
            self.put(area(top, left, 1, wide), &plain(&p.title), |s| {
                card(s);
                s.font_color = Some(0x59_59_59);
                s.font_size = Some(10.0);
            })?;
            let code = p.format.clone();
            self.put(area(top + 1, left, 1, wide), &text, |s| {
                card(s);
                s.bold = true;
                s.font_color = Some(accent);
                s.font_size = Some(22.0);
                s.shrink = true;
                if let Some(code) = &code {
                    s.number_format.clone_from(code);
                }
            })?;
            if code.is_none() {
                let value = self
                    .book
                    .cell(self.sheet, at(top + 1, left))
                    .map(|c| &c.value);
                let code = match value {
                    Some(CellValue::Number(n)) if n.abs() >= 1000.0 => "#,##0",
                    Some(CellValue::Number(n)) if n.fract() != 0.0 => "0.0",
                    _ => "General",
                };
                self.style(area(top + 1, left, 1, 1), |s| {
                    s.number_format = code.to_owned()
                })?;
            }
            self.put(area(top + 2, left, 1, wide), &note, |s| {
                card(s);
                s.font_color = Some(0x59_59_59);
                s.font_size = Some(9.0);
                s.shrink = true;
            })?;
            // A line of the accent before each, and white between them.
            let line = |color, line| {
                Some(Border {
                    line,
                    color: Some(color),
                })
            };
            self.style(area(top, left, 3, 1), |s| {
                s.borders.left = line(accent, BorderLine::Thick)
            })?;
            if i + 1 < parts.len() {
                self.style(area(top, left + wide - 1, 3, 1), |s| {
                    s.borders.right = line(0xFF_FF_FF, BorderLine::Thick)
                })?;
            }
        }
        Ok(top + 4)
    }

    fn heading(&mut self, top: u32, left: u32, wide: u32, text: &str) -> Result<(), String> {
        let color = self.colors.band;
        self.put(area(top, left, 1, wide), &plain(text), |s| {
            s.bold = true;
            s.font_size = Some(12.0);
            s.font_color = Some(color);
        })
    }

    /// A small table that follows its source; gives how many rows it takes.
    fn table(
        &mut self,
        p: &DashPart,
        r: &Range,
        top: u32,
        left: u32,
        wide: u32,
    ) -> Result<u32, String> {
        let most = p.top.unwrap_or(MOST.2).clamp(1, 40);
        let (sheet, cells) = match p.by {
            Some(_) => self.grouped(p, r, most)?,
            None => (r.sheet, Rect::spanning(r.first, r.last)),
        };
        let rows = cells.rows().min(most as u32 + 1);
        let cols = cells.cols().min(6);
        if cols < cells.cols() {
            self.notes.push(format!(
                "\u{201c}{}\u{201d} shows the first {cols} columns.",
                p.title
            ));
        }
        if rows < cells.rows() && p.by.is_none() {
            self.notes.push(format!(
                "\u{201c}{}\u{201d} shows the first {} rows.",
                p.title,
                rows - 1
            ));
        }
        self.heading(top, left, wide, &p.title)?;
        let name = self
            .book
            .sheet(sheet)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let base = wide / cols;
        let Colors { band, line, .. } = self.colors;
        let mut from = left;
        for c in 0..cols {
            // What does not divide goes to the names in front.
            let span = base + if c == 0 { wide % cols } else { 0 };
            for i in 0..rows {
                let of = at(cells.top + i, cells.left + c);
                let cell = self.book.cell(sheet, of);
                let number = cell.is_some_and(|c| matches!(c.value, CellValue::Number(_)));
                let below = self.book.cell(sheet, at(cells.top + 1, of.col));
                let numbers = below.is_some_and(|c| matches!(c.value, CellValue::Number(_)));
                let code = cell
                    .map(|c| self.book.style(c.style).number_format.clone())
                    .unwrap_or_default();
                let to = absolute(&name, Rect::cell(of));
                let text = match cell.is_some() {
                    true if number => format!("={to}"),
                    true => format!("=IF({to}=\"\",\"\",{to})"),
                    false => String::new(),
                };
                self.put(area(top + 1 + i, from, 1, span), &text, |s| {
                    s.number_format.clone_from(&code);
                    s.h_align = if numbers { HAlign::Right } else { HAlign::Left };
                    s.shrink = true;
                    if i == 0 {
                        s.bold = true;
                        s.fill_color = Some(band);
                        s.font_color = Some(0xFF_FF_FF);
                    } else {
                        s.borders.bottom = Some(Border {
                            line: BorderLine::Thin,
                            color: Some(line),
                        });
                    }
                })?;
            }
            from += span;
        }
        Ok(rows + 1)
    }

    fn chart(&mut self, p: &DashPart, r: &Range, place: Rect) -> Result<(), String> {
        let kind = match p.look.trim().to_lowercase().as_str() {
            "bar" => Kind::Bar(Stacking::Beside),
            "line" => Kind::LineMarkers(Stacking::Beside),
            "area" => Kind::Area(Stacking::Beside),
            "pie" => Kind::Pie,
            "doughnut" => Kind::Doughnut,
            _ => Kind::Column(Stacking::Beside),
        };
        let most = match kind {
            Kind::Pie | Kind::Doughnut => MOST.1,
            _ => MOST.0,
        };
        let source = match p.by {
            Some(_) => self.grouped(p, r, most)?,
            None => (r.sheet, Rect::spanning(r.first, r.last)),
        };
        // A little air around it.
        let gap = 60_000;
        let anchor = Anchor::Cells {
            from: Corner {
                cell: place.top_left(),
                dx: gap,
                dy: gap,
            },
            to: Corner {
                cell: at(place.bottom, place.right),
                dx: 500_000,
                dy: 130_000,
            },
            sized: true,
        };
        self.book
            .add_chart_of(self.sheet, source, kind, Some(&p.title), anchor)
            .map(|_| ())
            .map_err(|e| format!("\u{201c}{}\u{201d}: {e}.", p.title))
    }

    /// Charts, tables and texts side by side; gives the first row below.
    fn blocks(&mut self, top: u32, parts: &[&(DashPart, Option<Range>)]) -> Result<u32, String> {
        let wide = COLUMNS / parts.len().max(1) as u32;
        // What is beside a table is as high as the table.
        let mut rows = 0;
        let mut charts = Vec::new();
        for (i, (p, source)) in parts.iter().enumerate() {
            let left = 1 + i as u32 * wide;
            // A free column between two of them.
            let inner = if i + 1 < parts.len() && p.kind != PartKind::Chart {
                wide - 1
            } else {
                wide
            };
            match (p.kind, source) {
                (PartKind::Chart, Some(r)) => {
                    rows = rows.max(CHART_ROWS);
                    charts.push((p, r, left));
                }
                (PartKind::Table, Some(r)) => rows = rows.max(self.table(p, r, top, left, inner)?),
                _ => {
                    self.heading(top, left, inner, &p.title)?;
                    let lines = (p.note.chars().count() as u32 / (inner * 9)).clamp(1, 12) + 1;
                    self.put(area(top + 1, left, lines, inner), &plain(&p.note), |s| {
                        s.wrap = true;
                        s.v_align = VAlign::Top;
                    })?;
                    rows = rows.max(lines + 1);
                }
            }
        }
        for (p, r, left) in charts {
            self.chart(p, r, area(top, left, rows, wide))?;
        }
        Ok(top + rows + 1)
    }
}

/// Months since the year 0.
fn month_of(day: f64, book: &Book) -> i64 {
    let part = |code: &str| -> i64 {
        let shown = format::format_number(day, code, book.workbook().date1904);
        shown.text.and_then(|t| t.parse().ok()).unwrap_or(1)
    };
    part("yyyy") * 12 + part("m") - 1
}

pub(super) fn make(
    book: &mut Book,
    d: &Dashboard,
    sources: &[Option<Range>],
) -> Result<Value, String> {
    let theme = book.workbook().theme.0;
    let colors = Colors {
        band: theme[3],
        accent: theme[4],
        pale: apply_tint(theme[4], 0.88),
        line: 0xD9_D9_D9,
    };
    // A table of one line is a number with a name.
    let one = |p: &DashPart| {
        let kind = match p.kind {
            PartKind::Table if p.by.is_some() && p.top == Some(1) => PartKind::Number,
            kind => kind,
        };
        DashPart { kind, ..p.clone() }
    };
    let parts: Vec<(DashPart, Option<Range>)> = d
        .items
        .iter()
        .map(one)
        .zip(sources.iter().copied())
        .collect();
    let sheet = new_sheet(book, d.name.as_deref().unwrap_or("Dashboard"))?;
    let name = book
        .sheet(sheet)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let mut m = Maker {
        book: &mut *book,
        sheet,
        data: None,
        name: name.clone(),
        colors,
        notes: Vec::new(),
    };
    m.book
        .set_col_widths(sheet, 1, COLUMNS, Some(COLUMN))
        .map_err(words)?;
    for col in [0, COLUMNS + 1] {
        m.book
            .set_col_widths(sheet, col, col, Some(MARGIN))
            .map_err(words)?;
    }
    m.book
        .set_screen(sheet, "Dashboard", |s| s.gridlines = false)
        .map_err(words)?;
    // The band with the title.
    let band = m.colors.band;
    m.style(area(0, 0, 2, COLUMNS + 2), |s| s.fill_color = Some(band))?;
    m.height(0, 36.0)?;
    m.height(1, 20.0)?;
    m.height(2, 10.0)?;
    m.put(area(0, 1, 1, COLUMNS), &plain(&d.title), |s| {
        s.bold = true;
        s.font_size = Some(22.0);
        s.font_color = Some(0xFF_FF_FF);
        s.v_align = VAlign::Center;
        s.shrink = true;
    })?;
    m.put(area(1, 1, 1, COLUMNS), &plain(&d.subtitle), |s| {
        s.font_size = Some(11.0);
        s.font_color = Some(0xFF_FF_FF);
        s.v_align = VAlign::Center;
    })?;
    let mut row = 3;
    let (numbers, blocks): (Vec<_>, Vec<_>) =
        parts.iter().partition(|p| p.0.kind == PartKind::Number);
    let mut rest = numbers.as_slice();
    for n in rows_of(numbers.len()) {
        let (now, later) = rest.split_at(n);
        row = m.numbers(row, now)?;
        rest = later;
    }
    let mut i = 0;
    while let Some(first) = blocks.get(i) {
        let alone = first.0.wide || blocks.get(i + 1).is_none_or(|n| n.0.wide);
        let n = if alone { 1 } else { 2 };
        row = m.blocks(row, &blocks[i..i + n])?;
        i += n;
    }
    let fit = PrintArgs {
        landscape: Some(row < 45),
        fit_wide: Some(1),
        fit_high: Some(1),
        margins: Some("narrow".into()),
        ..PrintArgs::default()
    };
    let notes = std::mem::take(&mut m.notes);
    let data = m.data.map(|d| d.0);
    if let Some(data) = data {
        let fit = PrintArgs {
            fit_wide: Some(1),
            ..PrintArgs::default()
        };
        print(book, data, &fit, None)?;
    }
    print(book, sheet, &fit, Some(area(0, 0, row, COLUMNS + 2)))?;
    book.set_page_setup(sheet, "Dashboard", |p| p.center_x = true)
        .map_err(words)?;
    // What the large numbers say, so that the answer can speak of them.
    let mut says = Vec::new();
    let mut row = 3;
    let mut rest = numbers.as_slice();
    for n in rows_of(numbers.len()) {
        let (now, later) = rest.split_at(n);
        let wide = COLUMNS / n as u32;
        for (i, (p, _)) in now.iter().enumerate() {
            let cell = at(row + 1, 1 + i as u32 * wide);
            says.push(json!({"title": p.title, "shows": shown(book, sheet, cell), "cell": cell_name(cell)}));
        }
        row += 4;
        rest = later;
    }
    let mut about = json!({"sheet": name, "numbers": says});
    if !notes.is_empty() {
        about["notes"] = json!(notes);
    }
    Ok(about)
}
