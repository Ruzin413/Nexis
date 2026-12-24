//! The functions of the Excel ribbon lent to the chat model: each task is
//! done in a book on a copy, and what it did comes back as operations to be
//! proposed. Sheets are drawn and checked the same way.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ed_ai_client::serde_json::{Value, json};
use ed_ai_tools::{
    MakePivot, MakeTable, PrintArgs, Range, ScenarioOf, SheetHands, SheetLayout, SheetLooks,
    SheetSeen, SheetTask, SheetWorked, TotalOf,
};
use ed_grid::format::show;
use ed_grid::nav::cell_name;
use ed_grid::{Book, BookError, PageAbout, PivotDone, PivotPlace, Rect};
use ed_model::doc::Media;
use ed_model::history::Document;
use ed_model::sheet::{
    Anchor, CellRef, CellValue, HeaderTexts, Margins, PageSetup, Paper, PivotAxis, PivotGroup,
    PivotSort, PivotValue, PrintTitles, Scenario, Scenarios, Sheet, SheetPart, ShowAs, SparkKind,
    Summary, Total, Workbook,
};
use ed_model::sheet_ops::{PivotArea, SheetOp};
use ed_model::suggest::{SuggestionId, Suggestions};
use ed_render::Affine;
use ed_ui::chat::Drawing;

use super::dashboard;
use super::eyes::{SMALL, WHITE, card_picture};
use super::given::{Look, Read};
use super::sheet_like;
use crate::canvas::{Area, Artist, Canvas};
use crate::print::source::FromMedia;
use crate::view::objects_drawn::png;

/// Styles of tables by what they look like; 1 to 6 are the accents of the
/// theme.
const TABLES: [(&str, &str); 12] = [
    ("accent1", "TableStyleMedium2"),
    ("accent2", "TableStyleMedium3"),
    ("accent3", "TableStyleMedium4"),
    ("accent4", "TableStyleMedium5"),
    ("accent5", "TableStyleMedium6"),
    ("accent6", "TableStyleMedium7"),
    ("gray", "TableStyleMedium1"),
    ("light", "TableStyleLight1"),
    ("light_accent1", "TableStyleLight9"),
    ("strong", "TableStyleMedium9"),
    ("dark", "TableStyleDark1"),
    ("plain", "TableStyleLight15"),
];
/// Cards of one answer that get a picture.
const MOST_CARDS: usize = 4;
const MOST_PROBLEMS: usize = 12;
/// Cells looked at for problems, and shown in the picture.
const MOST_CELLS: usize = 20_000;
const SHOWN: (u32, u32) = (60, 26);
/// Width of the picture.
const WIDE: usize = 1000;
/// Characters of a column nobody gave a width.
const USUAL_WIDTH: f64 = 9.14;

#[derive(Default)]
pub struct SheetWork {
    artist: Artist,
    /// Files whose look can be taken over.
    files: Vec<Arc<Read>>,
}

impl SheetWork {
    pub fn with_files(files: Vec<Arc<Read>>) -> SheetWork {
        SheetWork {
            files,
            ..SheetWork::default()
        }
    }

    fn take_layout(&self, wb: &Workbook, t: &SheetLayout) -> Result<SheetWorked, String> {
        let file = t.file.checked_sub(1).and_then(|i| self.files.get(i));
        let file = file.ok_or("There is no file with this number.")?;
        let (ops, notes) = match &file.look {
            Look::Sheet(like) => sheet_like::take(wb, like, &t.matches)?,
            other => {
                let note = "Only its colors and fonts could be taken over, as it is no workbook.";
                (sheet_like::dress(wb, other.theme()), vec![note.to_owned()])
            }
        };
        let about = match notes.is_empty() {
            true => json!({}),
            false => json!({"tell_the_user": notes}),
        };
        Ok(SheetWorked {
            ops,
            about,
            found: None,
        })
    }
}

pub(super) fn words(e: BookError) -> String {
    format!("{e}.")
}

pub(super) fn rect(r: &Range) -> Rect {
    Rect::spanning(r.first, r.last)
}

/// A column of records by its header, or by its letter.
pub(super) fn column(book: &Book, r: &Range, name: &str) -> Result<u32, String> {
    let head = |col: u32| {
        let at = CellRef {
            row: r.first.row,
            col,
        };
        book.edit_text(r.sheet, at).trim().to_lowercase()
    };
    let wanted = name.trim().to_lowercase();
    let all = r.first.col..=r.last.col;
    if let Some(col) = all.clone().find(|c: &u32| head(*c) == wanted) {
        return Ok(col);
    }
    let letter = ed_ai_tools::parse_cell(&format!("{}1", name.trim()), book.workbook(), r.sheet);
    let letter = letter.ok().map(|c| c.first.col);
    if let Some(col) = letter.filter(|c| all.contains(c)) {
        return Ok(col);
    }
    let heads: Vec<String> = all
        .take(40)
        .map(|col| {
            book.edit_text(
                r.sheet,
                CellRef {
                    row: r.first.row,
                    col,
                },
            )
        })
        .filter(|h| !h.trim().is_empty())
        .collect();
    Err(format!(
        "There is no column \u{201c}{name}\u{201d}. There are: {}.",
        heads.join(", ")
    ))
}

fn total(t: &TotalOf) -> Total {
    match t.calc.trim().to_lowercase().as_str() {
        "average" => Total::Average,
        "count" => Total::Count,
        "min" => Total::Min,
        "max" => Total::Max,
        "none" => Total::None,
        _ => Total::Sum,
    }
}

fn table(book: &mut Book, r: &Range, t: &MakeTable) -> Result<Value, String> {
    let style = match t.style.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(name) => {
            let found = TABLES.iter().find(|s| s.0.eq_ignore_ascii_case(name));
            let names = || TABLES.map(|s| s.0).join(", ");
            Some(
                found
                    .ok_or_else(|| format!("There is no style {name}. There are: {}.", names()))?
                    .1,
            )
        }
    };
    let there = |book: &Book| {
        let tables = book.sheet(r.sheet).map_or(&[][..], |s| &s.tables);
        let found = tables.iter().find(|t| rect(r).intersects(&t.range.into()));
        found.map(|t| (t.id, t.name.clone()))
    };
    if there(book).is_none() {
        let header = t.header.unwrap_or(true);
        let style = style.unwrap_or(TABLES[0].1);
        book.create_table(r.sheet, rect(r), header, Some(style))
            .map_err(words)?;
    } else if style.is_some() {
        let id = there(book).map_or(0, |t| t.0);
        let look = |t: &mut ed_model::sheet::Table| t.style = style.map(str::to_owned);
        book.change_table(r.sheet, id, "Table look", look)
            .map_err(words)?;
    }
    let (id, name) = there(book).ok_or("The table could not be made.")?;
    if let Some(new) = t
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && *n != name)
    {
        // One word, as formulas need it.
        let new: String = new
            .chars()
            .map(|c| {
                if c.is_whitespace() || c == '-' {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        book.rename_table(r.sheet, id, &new).map_err(words)?;
    }
    let asked = t
        .totals
        .iter()
        .map(|t| Ok((column(book, r, &t.column)?, total(t))));
    let asked = asked.collect::<Result<Vec<_>, String>>()?;
    let on = t.total_row.or((!asked.is_empty()).then_some(true));
    if let Some(on) = on {
        let now = book.table_of(r.sheet, r.first).is_some_and(|t| t.totals);
        // The kinds of totals go in while the row is off: it is written then.
        if now && !asked.is_empty() {
            book.show_totals(r.sheet, id, false).map_err(words)?;
        }
        if !asked.is_empty() {
            let set = |t: &mut ed_model::sheet::Table| {
                for (col, total) in &asked {
                    let i = col.saturating_sub(t.range.left) as usize;
                    if let Some(c) = t.columns.get_mut(i) {
                        c.total = total.clone();
                    }
                }
            };
            book.change_table(r.sheet, id, "Totals", set)
                .map_err(words)?;
        }
        let now = book.table_of(r.sheet, r.first).is_some_and(|t| t.totals);
        if now != on {
            book.show_totals(r.sheet, id, on).map_err(words)?;
        }
    }
    if let Some(on) = t.first_column {
        let look = |t: &mut ed_model::sheet::Table| t.first_col = on;
        book.change_table(r.sheet, id, "Table look", look)
            .map_err(words)?;
    }
    let made = book
        .table_of(r.sheet, r.first)
        .ok_or("The table could not be made.")?;
    let cells: Rect = made.range.into();
    let (name, totals) = (made.name.clone(), made.totals);
    let mut about = json!({"table": name, "cells": cells.name()});
    widen(book, r.sheet, cells)?;
    if totals {
        let shown = (cells.left..=cells.right).map(|col| {
            shown(
                book,
                r.sheet,
                CellRef {
                    row: cells.bottom,
                    col,
                },
            )
        });
        about["totals"] = shown.take(40).collect();
    }
    Ok(about)
}

/// Makes columns wider that would show #### or cut their header off. None
/// gets narrower.
fn widen(book: &mut Book, sheet: usize, r: Rect) -> Result<(), String> {
    let Some(s) = book.sheet(sheet) else {
        return Ok(());
    };
    let mut wider = Vec::new();
    for col in r.left..=r.right.min(r.left + 100) {
        let now = s.col_widths.get(&col).copied().unwrap_or(USUAL_WIDTH);
        let mut needed = now;
        for row in (r.top..=r.bottom).take(2_000) {
            let text = shown(book, sheet, CellRef { row, col });
            // The header has a button beside its words.
            let room = if row == r.top { 4.0 } else { 1.5 };
            needed = f64::max(needed, letters(&text) + room);
        }
        if needed > now {
            wider.push((col, needed.min(40.0).max(now)));
        }
    }
    for (col, width) in wider {
        book.set_col_width(sheet, col, Some(width))
            .map_err(|e| format!("{e}."))?;
    }
    Ok(())
}

/// The format of numbers that have none: thousands are set apart.
pub(super) fn usual_format(largest: f64) -> Option<&'static str> {
    (largest.abs() >= 1_000.0).then_some("#,##0")
}

/// What a cell shows.
pub(super) fn shown(book: &Book, sheet: usize, at: CellRef) -> String {
    let Some(cell) = book.cell(sheet, at) else {
        return String::new();
    };
    let code = &book.style(cell.style).number_format;
    let date1904 = book.workbook().date1904;
    show(&cell.value, code, date1904).text.unwrap_or_default()
}

fn units(by: &[String]) -> Vec<PivotGroup> {
    let one = |u: &String| match u.trim().to_lowercase().as_str() {
        "year" | "years" => Some(PivotGroup::Years),
        "quarter" | "quarters" => Some(PivotGroup::Quarters),
        "month" | "months" => Some(PivotGroup::Months),
        _ => None,
    };
    by.iter().filter_map(one).collect()
}

fn pivot(book: &mut Book, place: Option<&Range>, t: &MakePivot) -> Result<Value, String> {
    let at = match place {
        Some(r) => PivotPlace::At(r.sheet, r.first),
        None => PivotPlace::NewSheet(book.sheet_count()),
    };
    let (sheet, id) = book.create_pivot(&t.source, at).map_err(words)?;
    let date1904 = book.workbook().date1904;
    let mut p = book
        .pivot(sheet, id)
        .cloned()
        .ok_or("The pivot table could not be made.")?;
    let names: Vec<String> = p.fields.iter().map(|f| f.name.clone()).collect();
    let field = |name: &str| {
        let wanted = name.trim().to_lowercase();
        let found = names.iter().position(|n| n.trim().to_lowercase() == wanted);
        found.ok_or_else(|| {
            format!(
                "There is no column \u{201c}{name}\u{201d}. There are: {}.",
                names.join(", ")
            )
        })
    };
    let by = match t.dates_by.is_empty() {
        true => vec![PivotGroup::Years, PivotGroup::Months],
        false => units(&t.dates_by),
    };
    for (list, area) in [
        (&t.rows, PivotArea::Rows),
        (&t.columns, PivotArea::Columns),
        (&t.filters, PivotArea::Filters),
    ] {
        for name in list {
            let f = field(name)?;
            let dates = p.cache.columns.get(f).is_some_and(|c| {
                let day = |v: &CellValue| matches!(v, CellValue::Number(_) | CellValue::Empty);
                c.has_dates() && c.items.iter().all(day)
            });
            let grouped = match dates && area != PivotArea::Filters {
                true => p.group_dates(f, &by),
                false => Vec::new(),
            };
            match grouped.is_empty() {
                true => p.put_field(f, area, usize::MAX, date1904),
                false => {
                    for g in grouped {
                        p.put_field(g, area, usize::MAX, date1904);
                    }
                }
            }
        }
    }
    for v in &t.values {
        let f = field(&v.column)?;
        p.put_field(f, PivotArea::Values, usize::MAX, date1904);
        let Some(value) = p.values.last_mut() else {
            continue;
        };
        let summary = match v.calc.trim().to_lowercase().as_str() {
            "average" => Some(Summary::Average),
            "count" => Some(Summary::Count),
            "min" => Some(Summary::Min),
            "max" => Some(Summary::Max),
            "sum" => Some(Summary::Sum),
            _ => None,
        };
        set_value(
            value,
            summary,
            &names[f],
            v.name.as_deref(),
            v.percent_of.as_deref(),
        );
        // As the records show it.
        if value.show == ShowAs::Value && value.summary != Summary::Count {
            let column = p.cache.columns.get(f);
            let code = column.map(|c| c.format.clone());
            let largest = column
                .into_iter()
                .flat_map(|c| &c.items)
                .filter_map(|v| match v {
                    CellValue::Number(n) => Some(n.abs()),
                    _ => None,
                });
            let usual = usual_format(largest.fold(0.0, f64::max)).map(str::to_owned);
            let code = code.filter(|c| !c.is_empty() && c != "General");
            value.number_format = code.or(usual);
        }
    }
    if t.largest_first
        && let Some(PivotAxis::Field(f)) = p.rows.last().copied()
    {
        p.fields[f].sort = PivotSort {
            descending: true,
            by_value: Some(0),
        };
    }
    if let Some(name) = t.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        p.name = name.to_owned();
    }
    // The columns by their names instead of "Row Labels".
    let caption = |list: &[String]| {
        let first = list.first().map(|n| field(n)).transpose()?;
        Ok::<_, String>(first.map(|f| names[f].trim().to_owned()))
    };
    p.row_caption = caption(&t.rows)?;
    p.col_caption = caption(&t.columns)?;
    // On cells with content the user would have to be asked first.
    match book
        .change_pivot("Pivot table", sheet, p, false)
        .map_err(words)?
    {
        PivotDone::Done => {}
        PivotDone::Covers => {
            return Err("It would cover cells with content. Leave place out, and it gets a sheet of its own.".into());
        }
    }
    if place.is_none() {
        let what = t.values.first().map_or("", |v| v.column.trim());
        let title = match (&t.name, t.rows.first().or(t.columns.first())) {
            (Some(name), _) if !name.trim().is_empty() => name.trim().to_owned(),
            (_, Some(by)) => format!("{what} by {}", by.trim()),
            _ => what.to_owned(),
        };
        let title = dashboard::sheet_name(book, &title);
        book.rename_sheet(sheet, &title)
            .map_err(|e| format!("{e}."))?;
    }
    let made = book
        .pivot(sheet, id)
        .ok_or("The pivot table could not be made.")?;
    let r: Rect = made.full_range().into();
    let rows = (r.top..=r.bottom).take(20).map(|row| {
        let cells = (r.left..=r.right).take(12);
        cells
            .map(|col| json!(shown(book, sheet, CellRef { row, col })))
            .collect::<Vec<_>>()
    });
    let name = book.sheet(sheet).map_or("", |s| &s.name);
    Ok(json!({"sheet": name, "cells": r.name(), "shows": rows.collect::<Vec<_>>()}))
}

fn set_value(
    v: &mut PivotValue,
    summary: Option<Summary>,
    field: &str,
    name: Option<&str>,
    share: Option<&str>,
) {
    if let Some(s) = summary {
        v.summary = s;
        v.name = format!("{} of {field}", s.label());
    }
    v.show = match share.map(str::trim) {
        Some("total") => ShowAs::PercentOfTotal,
        Some("row") => ShowAs::PercentOfRow,
        Some("column") => ShowAs::PercentOfColumn,
        _ => ShowAs::Value,
    };
    // A value cannot be called as its column.
    if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
        v.name = match name.eq_ignore_ascii_case(field) {
            true => format!("{name} "),
            false => name.to_owned(),
        };
    }
}

fn scenarios(
    book: &mut Book,
    sheet: usize,
    list: &[ScenarioOf],
    results: &[Range],
) -> Result<Value, String> {
    let one = |s: &ScenarioOf| Scenario {
        name: s.name.clone(),
        note: s.note.clone(),
        user: String::new(),
        cells: s.values.iter().map(|(r, v)| (r.first, v.clone())).collect(),
        locked: true,
        hidden: false,
    };
    let mut all = book
        .sheet(sheet)
        .map(|s| s.scenarios.clone())
        .unwrap_or_default();
    for new in list.iter().map(one) {
        // The same name again changes the one there is.
        match all
            .list
            .iter_mut()
            .find(|s| s.name.eq_ignore_ascii_case(&new.name))
        {
            Some(old) => *old = new,
            None => all.list.push(new),
        }
    }
    let formula = |r: &Rect| {
        book.cell(sheet, r.top_left())
            .is_some_and(|c| c.formula.is_some())
    };
    let mut to: Vec<Rect> = results.iter().map(rect).collect();
    if let Some(r) = to.iter().find(|r| !formula(r)) {
        return Err(format!(
            "{} has no formula: results are cells that follow from the values.",
            r.name()
        ));
    }
    if to.is_empty() {
        to = book.guessed_results(sheet, &all);
    }
    if to.is_empty() {
        return Err(
            "No formula follows from these cells. Give results, the cells to compare.".into(),
        );
    }
    if !Scenarios::is_valid(&all) {
        return Err("Each scenario needs a name of its own and at most 32 cells.".into());
    }
    book.set_scenarios(sheet, all).map_err(words)?;
    let made = book.compare_scenarios(sheet, &to).map_err(words)?;
    let s = book.sheet(made).ok_or("The sheet could not be made.")?;
    let last = ed_grid::nav::last_cell(&s.cells);
    let rows = (0..=last.row.min(40)).map(|row| {
        let cells =
            (0..=last.col.min(13)).map(|col| json!(shown(book, made, CellRef { row, col })));
        cells.collect::<Vec<_>>()
    });
    Ok(json!({"sheet": s.name, "shows": rows.collect::<Vec<_>>()}))
}

/// Rows such as `1` or `1:2`, counted from 0.
fn rows(text: &str) -> Option<(u32, u32)> {
    let text = text.replace('$', "");
    let (a, b) = text.split_once(':').unwrap_or((&text, &text));
    let row = |t: &str| t.trim().parse::<u32>().ok()?.checked_sub(1);
    let (a, b) = (row(a)?, row(b)?);
    (a <= b && b < 50).then_some((a, b))
}

/// The text of the middle of a header, as the file writes it.
fn header(text: &str) -> String {
    let text = text.trim().replace('&', "&&");
    match text.is_empty() {
        true => text,
        false => format!(
            "&C{}",
            text.replace("[page]", "&P").replace("[pages]", "&N")
        ),
    }
}

pub(super) fn print(
    book: &mut Book,
    sheet: usize,
    t: &PrintArgs,
    area: Option<Rect>,
) -> Result<Value, String> {
    let titles = match t.repeat_rows.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(r) => Some(Some(
            rows(r).ok_or("repeat_rows is a row or two at the top, such as 1:1.")?,
        )),
    };
    let texts = [&t.header, &t.footer].map(|x| x.as_deref().map(header));
    if texts
        .iter()
        .flatten()
        .any(|x| x.encode_utf16().count() > 250)
    {
        return Err("The header or footer is too long: at most 250 letters.".into());
    }
    let change = |p: &mut PageSetup| {
        match t.paper.as_deref().map(str::trim) {
            Some("a4") => p.paper = Paper::A4,
            Some("letter") => p.paper = Paper::LETTER,
            _ => {}
        }
        p.landscape = t.landscape.unwrap_or(p.landscape);
        p.gridlines = t.gridlines.unwrap_or(p.gridlines);
        match t.margins.as_deref().map(str::trim) {
            Some("normal") => p.margins = Margins::NORMAL,
            Some("narrow") => p.margins = Margins::NARROW,
            Some("wide") => p.margins = Margins::WIDE,
            _ => {}
        }
        if t.fit_wide.is_some() || t.fit_high.is_some() {
            p.fit.on = true;
            p.fit.wide = t.fit_wide.unwrap_or(1).min(100);
            p.fit.tall = t.fit_high.unwrap_or(0).min(100);
        }
        let HeaderTexts { header, footer } = &mut p.header.odd;
        let [head, foot] = &texts;
        if let Some(text) = head {
            header.clone_from(text);
        }
        if let Some(text) = foot {
            footer.clone_from(text);
        }
    };
    book.set_page_setup(sheet, "Page setup", change)
        .map_err(words)?;
    if let Some(r) = area {
        book.set_print_area(sheet, &[r]).map_err(words)?;
    }
    if let Some(rows) = titles {
        let cols = book.workbook().print_titles(sheet).cols;
        book.set_print_titles(sheet, PrintTitles { rows, cols })
            .map_err(words)?;
    }
    let shaper = crate::fonts::shaper().map_err(|_| "The fonts are not there.".to_owned())?;
    Ok(json!({"pages": book.pages(sheet, &shaper).count()}))
}

/// Letters that take room of their own: signs above and below others do not.
fn letters(text: &str) -> f64 {
    let wide = |c: char| match c {
        '\u{900}'..='\u{903}' | '\u{93A}'..='\u{93C}' | '\u{941}'..='\u{948}' | '\u{94D}' => 0.0,
        '.' | ',' | ' ' | ':' | ';' | '\'' | '|' | '!' | 'i' | 'l' | 'j' | 'I' => 0.5,
        'm' | 'w' | 'M' | 'W' | '%' | '@' => 1.5,
        _ => 1.0,
    };
    text.chars().map(wide).sum()
}

fn list_of(cells: &[CellRef]) -> String {
    let names: Vec<String> = cells.iter().take(6).map(|at| cell_name(*at)).collect();
    match cells.len() {
        0..=6 => names.join(", "),
        n => format!("{} and {} more", names.join(", "), n - 6),
    }
}

/// The cells a drawing lies on.
fn under(s: &Sheet, anchor: &Anchor) -> Option<Rect> {
    match *anchor {
        Anchor::Cells { from, to, .. } => {
            // One that ends at the edge of a cell does not touch it.
            let last = CellRef {
                row: to.cell.row.saturating_sub(u32::from(to.dy == 0)),
                col: to.cell.col.saturating_sub(u32::from(to.dx == 0)),
            };
            Some(Rect::spanning(from.cell, last))
        }
        Anchor::Cell {
            from,
            width,
            height,
        } => {
            let mut last = from.cell;
            let mut left = width + from.dx;
            while left > 0 && last.col < from.cell.col + 100 {
                let chars = s.col_widths.get(&last.col).copied().unwrap_or(USUAL_WIDTH);
                left -= (chars * 7.0 * 9_525.0) as i64;
                last.col += 1;
            }
            last.row += u32::try_from((height + from.dy) / 190_500)
                .unwrap_or(0)
                .min(500);
            last.col = last.col.saturating_sub(1).max(from.cell.col);
            Some(Rect::spanning(from.cell, last))
        }
        Anchor::Sheet { .. } => None,
    }
}

/// A part with all of the merged cells, charts and sparklines that begin in
/// it or stand right beside it.
fn extended(book: &Book, at: &Range) -> Rect {
    let mut part = rect(at);
    let Some(s) = book.sheet(at.sheet) else {
        return part;
    };
    let near = |part: &Rect, r: &Rect| {
        let more = Rect {
            bottom: part.bottom.saturating_add(3),
            right: part.right.saturating_add(2),
            ..*part
        };
        more.intersects(r)
    };
    let sparks = s
        .sparks
        .iter()
        .flat_map(|g| &g.sparks)
        .map(|x| Rect::cell(x.at));
    let mut all: Vec<Rect> = s.merges.iter().map(|m| (*m).into()).collect();
    all.extend(s.drawings.iter().filter_map(|d| under(s, &d.anchor)));
    all.extend(sparks);
    all.sort_by_key(|r| (r.top, r.left));
    for r in all {
        if near(&part, &r) {
            part = part.union(&r);
        }
    }
    part
}

/// What is wrong in a part of a sheet, in words.
fn problems(book: &Book, place: &Range) -> Vec<String> {
    let Some(s) = book.sheet(place.sheet) else {
        return Vec::new();
    };
    let part = rect(place);
    let wide = |col: u32| s.col_widths.get(&col).copied().unwrap_or(USUAL_WIDTH);
    let filled = |at: CellRef| s.cells.get(&at).is_some_and(ed_grid::nav::has_content);
    let (mut hashes, mut cut, mut errors, mut texts) = (vec![], vec![], vec![], vec![]);
    let usual = book.default_font().1.max(1.0);
    let cells = s.cells.range(
        CellRef {
            row: part.top,
            col: 0,
        }..,
    );
    for (at, cell) in cells
        .take_while(|(at, _)| at.row <= part.bottom)
        .take(MOST_CELLS)
    {
        if !part.contains(*at) || s.hidden_cols.contains(at.col) || s.hidden_rows.contains(at.row) {
            continue;
        }
        let style = book.style(cell.style);
        let merged = book.merge_at(place.sheet, *at);
        let cols = merged.map_or(at.col..=at.col, |m| m.left..=m.right);
        let room: f64 = cols.clone().map(wide).sum();
        let scale = style.font_size.unwrap_or(usual) / usual * if style.bold { 1.06 } else { 1.0 };
        match &cell.value {
            CellValue::Error(e) => errors.push((*at, e.clone())),
            CellValue::Number(_) if !style.shrink => {
                let shown = show(&cell.value, &style.number_format, book.workbook().date1904);
                // In General format a number is shortened to fit.
                let text = shown.text.filter(|_| shown.general.is_none());
                let digits = |t: &str| {
                    t.chars()
                        .map(|c| {
                            if matches!(c, '.' | ',' | ' ') {
                                0.5
                            } else {
                                1.0
                            }
                        })
                        .sum::<f64>()
                };
                if text.is_some_and(|t| digits(&t) * scale > room + 0.2) {
                    hashes.push(*at);
                }
            }
            CellValue::Text(t) => {
                let number = t.trim().replace(',', "");
                if cell.formula.is_none()
                    && number.len() > 1
                    && number.parse::<f64>().is_ok()
                    && !number.starts_with('0')
                {
                    texts.push(*at);
                }
                let next = CellRef {
                    row: at.row,
                    col: *cols.end() + 1,
                };
                let stopped = merged.is_some() || filled(next);
                if stopped
                    && !style.wrap
                    && !style.shrink
                    && letters(t) * scale * 0.92 > room * 1.12
                {
                    cut.push(*at);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    if let Some((at, e)) = errors.first() {
        let cells: Vec<CellRef> = errors.iter().map(|e| e.0).collect();
        out.push(format!(
            "Errors, {e} in {} first: {}. explain_errors says why.",
            cell_name(*at),
            list_of(&cells)
        ));
    }
    if !hashes.is_empty() {
        out.push(format!(
            "The column is too narrow, so it shows ####: {}.",
            list_of(&hashes)
        ));
    }
    if !cut.is_empty() {
        out.push(format!(
            "The text is cut off: {}. Make the column wider or wrap it.",
            list_of(&cut)
        ));
    }
    if !texts.is_empty() {
        out.push(format!(
            "Numbers kept as text, which formulas leave out: {}.",
            list_of(&texts)
        ));
    }
    let places: Vec<(&str, Rect)> = s
        .drawings
        .iter()
        .filter_map(|d| Some((d.name.as_str(), under(s, &d.anchor)?)))
        .filter(|(_, r)| r.intersects(&part))
        .collect();
    for (i, (name, r)) in places.iter().enumerate() {
        let covered: Vec<CellRef> = s
            .cells
            .range(CellRef { row: r.top, col: 0 }..)
            .take_while(|(at, _)| at.row <= r.bottom)
            .filter(|(at, c)| r.contains(**at) && ed_grid::nav::has_content(c))
            .map(|(at, _)| *at)
            .take(500)
            .collect();
        if !covered.is_empty() {
            out.push(format!(
                "{name} covers cells with content: {}.",
                list_of(&covered)
            ));
        }
        if let Some((other, _)) = places[i + 1..].iter().find(|(_, o)| o.intersects(r)) {
            out.push(format!("{name} and {other} lie on each other."));
        }
    }
    out
}

impl SheetWork {
    /// A part of a sheet, as large as it is and at most `most` pixels wide.
    /// The page of the sheet is set up another way for it.
    fn picture(
        &mut self,
        book: &mut Book,
        sheet: usize,
        part: Rect,
        most: usize,
        headings: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let shaper = crate::fonts::shaper().map_err(|_| "The fonts are not there.".to_owned())?;
        let part = Rect {
            bottom: part.bottom.min(part.top + SHOWN.0),
            right: part.right.min(part.left + SHOWN.1),
            ..part
        };
        let gridlines = book.sheet(sheet).is_none_or(|s| s.screen.gridlines);
        let whole = |p: &mut PageSetup| {
            *p = PageSetup {
                landscape: true,
                gridlines,
                headings,
                margins: Margins::NARROW,
                ..PageSetup::default()
            };
            (p.fit.on, p.fit.wide, p.fit.tall) = (true, 1, 1);
        };
        book.set_page_setup(sheet, "Look", whole).map_err(words)?;
        book.set_print_area(sheet, &[part]).map_err(words)?;
        let pages = book.pages(sheet, &shaper);
        let page = book.draw_page(sheet, &pages, 0, &PageAbout::default(), &shaper);
        Ok(page.map(|page| {
            let kind = |b: &[u8]| {
                crate::pdf_export::content_type(b)
                    .unwrap_or("image/png")
                    .to_owned()
            };
            let media: BTreeMap<String, Media> = page
                .media
                .into_iter()
                .map(|(key, bytes)| {
                    let content_type = kind(&bytes);
                    (
                        key,
                        Media {
                            content_type,
                            bytes,
                        },
                    )
                })
                .collect();
            let mut pictures = HashMap::new();
            let mut draw = |scale: f32, (x, y): (f32, f32), (width, height): (usize, usize)| {
                let whole = Area {
                    left: 0,
                    top: 0,
                    width,
                    height,
                };
                let mut canvas = Canvas::new(whole, WHITE);
                let mut sources = FromMedia {
                    media: &media,
                    pictures: &mut pictures,
                    shaper: &shaper,
                };
                let map = Affine([scale, 0.0, 0.0, scale, -x * scale, -y * scale]);
                self.artist
                    .draw(&page.list.items, &map, &mut canvas, &mut sources);
                canvas.pixels
            };
            // First small, to see how much of the paper is used.
            let small = 0.25;
            let size = (
                (page.width * small) as usize + 1,
                (page.height * small) as usize + 1,
            );
            let dots = draw(small, (0.0, 0.0), size);
            let used = dots
                .iter()
                .enumerate()
                .filter(|(_, p)| p[..3].iter().any(|c| *c < 250));
            let ends = used.fold(None, |ends: Option<[usize; 4]>, (i, _)| {
                let (x, y) = (i % size.0, i / size.0);
                let e = ends.unwrap_or([x, y, x, y]);
                Some([e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)])
            });
            let e = ends.unwrap_or([0, 0, size.0 - 1, size.1 - 1]);
            let from = |v: usize| (v.saturating_sub(1)) as f32 / small;
            let (left, top) = (from(e[0]), from(e[1]));
            let (wide, high) = (
                (e[2] + 2) as f32 / small - left,
                (e[3] + 2) as f32 / small - top,
            );
            let scale = (most as f32 / wide.max(1.0)).min(2.5);
            let size = |v: f32| ((v * scale).ceil() as usize).clamp(1, 2 * most);
            let (wide, high) = (size(wide), size(high));
            let dots: Vec<u8> = draw(scale, (left, top), (wide, high))
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            png(wide, high, &dots)
        }))
    }

    /// Pictures for the cards of suggestions that make a sheet, a table, a
    /// chart or sparklines.
    pub fn cards(
        &mut self,
        mut wb: Workbook,
        list: &Suggestions<Workbook>,
    ) -> Vec<(SuggestionId, Drawing)> {
        let mut out = Vec::new();
        for s in list.iter() {
            let mut new: Option<usize> = None;
            let mut part: Option<(usize, Rect)> = None;
            for p in s.ops() {
                match &p.op {
                    SheetOp::AddSheet { index, .. } => new = new.or(Some(*index)),
                    SheetOp::ChangeTables { sheet, tables, .. } => {
                        let old = wb.sheets.get(*sheet).map_or(&[][..], |s| &s.tables);
                        let changed = tables.iter().find(|t| !old.contains(t));
                        part = changed.map(|t| (*sheet, t.range.into())).or(part);
                    }
                    SheetOp::SetPart {
                        sheet,
                        part: SheetPart::Drawings(all),
                    } => {
                        let before = wb.sheets.get(*sheet);
                        let old = before.map_or(&[][..], |s| &s.drawings);
                        let changed = all.iter().find(|d| !old.contains(d));
                        let on = changed.zip(before).and_then(|(d, s)| under(s, &d.anchor));
                        part = on.map(|r| (*sheet, r)).or(part);
                    }
                    SheetOp::SetPart {
                        sheet,
                        part: SheetPart::Sparks(groups),
                    } => {
                        let cells = groups.last().into_iter().flat_map(|g| &g.sparks);
                        let cells = cells.map(|x| Rect::cell(x.at)).reduce(|a, b| a.union(&b));
                        part = cells.map(|r| (*sheet, Rect { left: 0, ..r })).or(part);
                    }
                    _ => {}
                }
                // It worked for the request, on the same content.
                let _ = wb.apply(&p.op);
            }
            let whole = |sheet: usize| {
                let s = wb.sheets.get(sheet)?;
                let all = Range {
                    sheet,
                    first: CellRef::default(),
                    last: ed_grid::nav::last_cell(&s.cells),
                };
                Some((sheet, all))
            };
            if out.len() >= MOST_CARDS || new.is_none() && part.is_none() {
                continue;
            }
            let mut book = Book::from_workbook(wb.clone());
            let place = match new.and_then(whole) {
                Some((sheet, all)) => Some((sheet, extended(&book, &all))),
                None => part,
            };
            let Some((sheet, r)) = place else { continue };
            let r = Rect {
                bottom: r
                    .bottom
                    .min(r.top + if new.is_some() { SHOWN.0 } else { 12 }),
                ..r
            };
            let picture = self.picture(&mut book, sheet, r, SMALL, false);
            let picture = picture.ok().flatten().and_then(card_picture);
            out.extend(picture.map(|p| (s.id(), p)));
        }
        out
    }
}

impl SheetHands for SheetWork {
    fn looks(&self) -> SheetLooks {
        SheetLooks {
            tables: TABLES.iter().map(|t| t.0.to_owned()).collect(),
        }
    }

    fn work(&mut self, wb: &Workbook, task: &SheetTask) -> Result<SheetWorked, String> {
        if let SheetTask::Layout(t) = task {
            return self.take_layout(wb, t);
        }
        let mut book = Book::from_workbook(wb.clone());
        let about = match task {
            SheetTask::Table(r, t) => table(&mut book, r, t)?,
            SheetTask::Pivot(place, t) => pivot(&mut book, place.as_ref(), t)?,
            SheetTask::Dashboard(d, sources) => dashboard::make(&mut book, d, sources)?,
            SheetTask::Goal(result, goal, change) => {
                let place = |r: &Range| (r.sheet, r.first);
                let found = book.goal_seek(place(result), *goal, place(change))?;
                let nearest = format!("The nearest is {} with {}.", found.result, found.value);
                return Ok(SheetWorked {
                    found: found.reached.then_some(found.value),
                    about: json!({"nearest": nearest}),
                    ..SheetWorked::default()
                });
            }
            SheetTask::Scenarios(sheet, list, results) => {
                scenarios(&mut book, *sheet, list, results)?
            }
            SheetTask::Sparks(kind, source, to) => {
                let kind = match kind.trim() {
                    "column" => SparkKind::Column,
                    "win_loss" => SparkKind::WinLoss,
                    _ => SparkKind::Line,
                };
                book.add_sparks(to.sheet, kind, (source.sheet, rect(source)), rect(to))
                    .map_err(words)?;
                json!({})
            }
            SheetTask::Print(sheet, t, area) => {
                print(&mut book, *sheet, t, area.as_ref().map(rect))?
            }
            SheetTask::Layout(_) => json!({}),
        };
        let ops = book.into_ops().map_err(|e| format!("{e}."))?;
        Ok(SheetWorked {
            ops,
            about,
            found: None,
        })
    }

    fn look(&mut self, wb: &Workbook, at: &Range, picture: bool) -> Result<SheetSeen, String> {
        let mut book = Book::from_workbook(wb.clone());
        let shaper = crate::fonts::shaper().map_err(|_| "The fonts are not there.".to_owned())?;
        let whole = extended(&book, at);
        let mut problems = problems(&book, at);
        let across = book
            .pages(at.sheet, &shaper)
            .areas
            .iter()
            .map(|a| a.cols.len())
            .max();
        if let Some(n) = across.filter(|n| *n > 1) {
            problems.push(format!("Printed, the sheet is {n} pages wide. print_setup with fit_wide 1 or landscape helps."));
        }
        problems.truncate(MOST_PROBLEMS);
        if !picture {
            return Ok(SheetSeen {
                problems,
                picture: None,
            });
        }
        let picture = self.picture(&mut book, at.sheet, whole, WIDE, true)?;
        Ok(SheetSeen { problems, picture })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_ai_client::ToolExecutor;
    use ed_ai_tools::{Tools, utc_now};
    use ed_grid::Book;
    use ed_model::history::History;

    /// Sales of four months in three cities.
    fn sales() -> Workbook {
        let mut book = Book::new();
        let rows = [
            "Date\tCity\tAmount\tTrees",
            "2026-01-05\tPokhara\t1200\t12",
            "2026-01-20\tकाठमाडौँ\t800\t8",
            "2026-02-11\tPokhara\t1500\t15",
            "2026-03-02\tButwal\t400\t4",
            "2026-04-09\tकाठमाडौँ\t2100\t21",
        ];
        let mut cells = Vec::new();
        for (row, line) in rows.iter().enumerate() {
            for (col, text) in line.split('\t').enumerate() {
                let at = CellRef {
                    row: row as u32,
                    col: col as u32,
                };
                cells.push((at, text.to_owned()));
            }
        }
        for (at, text) in &cells {
            book.enter(0, *at, text).unwrap();
        }
        book.workbook().clone()
    }

    /// Runs the calls and accepts all as the app does; undoing brings the
    /// workbook back.
    fn run(before: &Workbook, calls: &[(&str, Value)]) -> (Book, Vec<Value>) {
        let (mut hands, mut list) = (SheetWork::default(), Suggestions::new());
        let mut tools =
            Tools::new(before.clone(), &mut list, "AI", 0, utc_now()).with_hands(&mut hands, true);
        let answers = calls.iter().map(|(name, args)| {
            let done = tools.call(name, &args.to_string());
            done.unwrap_or_else(|e| panic!("{name} {args}: {e}"))
        });
        let answers: Vec<Value> = answers.collect();
        let after = tools.scratch().clone();
        let (mut real, mut history) = (before.clone(), History::new());
        list.accept_all(&mut real, &mut history).unwrap();
        assert!(real == after);
        while history.undo(&mut real).unwrap() {}
        assert!(real.sheets == before.sheets);
        (Book::from_workbook(after), answers)
    }

    fn cell(book: &Book, sheet: usize, name: &str) -> String {
        let at = ed_ai_tools::parse_cell(name, book.workbook(), sheet).unwrap();
        shown(book, sheet, at.first)
    }

    #[test]
    fn records_become_a_table_with_totals() {
        let calls = [
            (
                "make_table",
                json!({"range": "A1:D6", "name": "Sales 2026", "style": "accent6",
                "totals": [{"column": "Amount", "calc": "sum"}, {"column": "Trees", "calc": "max"}]}),
            ),
            // By its name, with another total.
            (
                "make_table",
                json!({"range": "Sales_2026", "totals": [{"column": "Trees", "calc": "average"}]}),
            ),
        ];
        let (book, answers) = run(&sales(), &calls);
        let t = &book.sheet(0).unwrap().tables[0];
        assert_eq!(
            (t.name.as_str(), t.style.as_deref()),
            ("Sales_2026", Some("TableStyleMedium7"))
        );
        assert!(t.totals && t.range.bottom == 6, "{answers:?}");
        // The longest date, 1/20/2026, fits with room beside it.
        assert!(book.sheet(0).unwrap().col_widths[&0] > 10.0);
        assert_eq!(cell(&book, 0, "C7"), "6000");
        assert_eq!(cell(&book, 0, "D7"), "12");
    }

    #[test]
    fn a_pivot_table_adds_up_by_city() {
        let args = json!({"source": "A1:D6", "rows": ["city"], "largest_first": true,
            "values": [{"column": "Amount", "calc": "sum", "name": "Total"}, {"column": "Amount", "calc": "count"}]});
        let (book, answers) = run(&sales(), &[("pivot_table", args)]);
        assert_eq!(book.sheet_count(), 2);
        let shows = answers[0]["shows"].to_string();
        // 2900 in Kathmandu, 2700 in Pokhara, 400 in Butwal.
        let place = |t: &str| shows.find(t).unwrap_or_else(|| panic!("{t}: {shows}"));
        assert!(
            place("2,900") < place("2,700") && place("2,700") < place("\"400"),
            "{shows}"
        );
        assert!(
            shows.contains("6,000") && shows.contains("Total") && shows.contains("City"),
            "{shows}"
        );
    }

    #[test]
    fn a_dashboard_is_set_from_a_short_description() {
        let args = json!({"title": "Sales 2026", "subtitle": "पहिलो चार महिना", "items": [
            {"kind": "number", "title": "All sales", "formula": "=SUM(Sheet1!C2:C6)", "note": "rupees"},
            {"kind": "number", "title": "Largest", "source": "Sheet1!A1:D6", "value": "Amount", "calc": "max"},
            {"kind": "chart", "title": "By month", "type": "line", "source": "Sheet1!A1:D6", "by": "Date", "value": "Amount", "calc": "sum"},
            {"kind": "chart", "title": "By city", "type": "bar", "source": "Sheet1!A1:D6", "by": "City", "value": "Amount"},
            {"kind": "table", "title": "Trees by city", "source": "Sheet1!A1:D6", "by": "City", "value": "Trees", "top": 2, "wide": true},
        ]});
        let (book, answers) = run(&sales(), &[("dashboard", args)]);
        let about = &answers[0];
        assert_eq!(about["sheet"], "Dashboard");
        assert_eq!(about["numbers"][0]["shows"], "6,000", "{about}");
        assert_eq!(about["numbers"][1]["shows"], "2,100", "{about}");
        assert!(about.get("problems").is_none(), "{about}");
        assert!(
            about["notes"].to_string().contains("largest 2 of 3"),
            "{about}"
        );
        let s = book.sheet(1).unwrap();
        assert_eq!((s.drawings.len(), s.screen.gridlines), (2, false));
        // The months come from the dates, and the cities by size.
        let data = 2;
        let column = |c: char| {
            (2..=5)
                .map(|r| cell(&book, data, &format!("{c}{r}")))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            column('A'),
            ["Jan 2026", "Feb 2026", "Mar 2026", "Apr 2026"]
        );
        assert_eq!(column('B'), ["2,000", "1,500", "400", "2,100"]);
        assert_eq!(column('D')[..3], ["Butwal", "Pokhara", "काठमाडौँ"]);
        assert_eq!(column('E')[..3], ["400", "2,700", "2,900"]);
        // They are formulas: another amount shows at once.
        let mut book = book;
        book.enter(0, CellRef { row: 1, col: 2 }, "2200").unwrap();
        assert_eq!(cell(&book, data, "B2"), "3,000");
        assert_eq!(cell(&book, 1, "B5"), "7,000");
        // What was proposed is seen on the card.
        let look = SheetWork::default().look(
            book.workbook(),
            &Range {
                sheet: 1,
                first: CellRef::default(),
                last: CellRef { row: 45, col: 13 },
            },
            true,
        );
        assert!(look.unwrap().picture.is_some());
    }

    #[test]
    fn the_best_one_is_shown_by_its_name() {
        let best = json!({"title": "Best city", "source": "Sheet1!A1:D6", "by": "City", "value": "Amount", "calc": "sum"});
        for kind in ["number", "table"] {
            let mut item = best.clone();
            item["kind"] = json!(kind);
            item["note"] = json!("rupees");
            // A table of one line is the same.
            if kind == "table" {
                item["top"] = json!(1);
            }
            let args = json!({"title": "Sales", "items": [item]});
            let (mut book, answers) = run(&sales(), &[("dashboard", args)]);
            assert_eq!(answers[0]["numbers"][0]["shows"], "काठमाडौँ", "{answers:?}");
            assert_eq!(cell(&book, 1, "B6"), "2,900 rupees");
            // Another one is the best as soon as it is.
            book.enter(0, CellRef { row: 1, col: 2 }, "9000").unwrap();
            assert_eq!(cell(&book, 1, "B5"), "Pokhara");
        }
    }

    #[test]
    fn what_if_finds_values_and_compares_scenarios() {
        let mut book = Book::new();
        for (name, text) in [
            ("A1", "Price"),
            ("B1", "50"),
            ("A2", "Guests"),
            ("B2", "100"),
            ("A3", "Income"),
            ("B3", "=B1*B2"),
        ] {
            let at = ed_ai_tools::parse_cell(name, book.workbook(), 0).unwrap();
            book.enter(0, at.first, text).unwrap();
        }
        let before = book.workbook().clone();
        let goal = json!({"kind": "goal_seek", "result": "B3", "goal": 8000, "change": "B1"});
        let (after, answers) = run(&before, &[("what_if", goal)]);
        assert_eq!(answers[0]["found"], json!(80.0));
        assert_eq!(cell(&after, 0, "B1"), "80");
        let compare = json!({"kind": "scenarios", "scenarios": [
            {"name": "Few", "values": [{"cell": "B2", "value": 60}]},
            {"name": "Many", "values": [{"cell": "B2", "value": 150}, {"cell": "B1", "value": 45}]}]});
        let (after, answers) = run(&before, &[("what_if", compare)]);
        assert_eq!(after.sheet(0).unwrap().scenarios.list.len(), 2);
        let shows = answers[0]["shows"].to_string();
        for n in ["5000", "3000", "6750"] {
            assert!(shows.contains(n), "{n}: {shows}");
        }
    }

    #[test]
    fn small_charts_and_the_printed_page() {
        let calls = [
            (
                "sparklines",
                json!({"source": "C2:D6", "cells": "F2:F6", "kind": "column"}),
            ),
            (
                "print_setup",
                json!({"landscape": true, "fit_wide": 1, "repeat_rows": "1:1", "area": "A1:D6",
                "footer": "Page [page] of [pages]"}),
            ),
        ];
        let (book, answers) = run(&sales(), &calls);
        let s = book.sheet(0).unwrap();
        assert_eq!(s.sparks[0].sparks.len(), 5);
        assert!(s.page.landscape && s.page.fit.on && s.page.fit.tall == 0);
        assert_eq!(s.page.header.odd.footer, "&CPage &P of &N");
        assert_eq!(book.workbook().print_titles(0).rows, Some((0, 0)));
        assert_eq!(answers[1]["pages"], 1);
    }

    #[test]
    fn a_look_says_what_is_wrong() {
        let mut book = Book::from_workbook(sales());
        for (name, text) in [
            ("F1", "A long heading that is cut"),
            ("G1", "x"),
            ("F2", "=1/0"),
            ("F3", "'125"),
        ] {
            let at = ed_ai_tools::parse_cell(name, book.workbook(), 0).unwrap();
            book.enter(0, at.first, text).unwrap();
        }
        let at = |row, col| CellRef { row, col };
        book.enter(0, at(8, 0), "123456789").unwrap();
        book.format_range(0, Rect::cell(at(8, 0)), "", |s| {
            s.number_format = "#,##0.00".into()
        })
        .unwrap();
        book.set_col_width(0, 0, Some(8.0)).unwrap();
        let place = Anchor::Cell {
            from: ed_model::sheet::Corner {
                cell: at(3, 2),
                dx: 0,
                dy: 0,
            },
            width: 3_000_000,
            height: 1_500_000,
        };
        book.add_chart(
            0,
            Rect::spanning(at(0, 2), at(5, 3)),
            ed_grid::ChartKind::Column,
            place,
        )
        .unwrap();
        let mut list = Suggestions::new();
        let mut hands = SheetWork::default();
        let mut tools = Tools::new(book.workbook().clone(), &mut list, "AI", 0, utc_now())
            .with_hands(&mut hands, true);
        let seen = tools.call("look", "{}").unwrap();
        let problems = seen["problems"].to_string();
        for part in [
            "#DIV/0! in F2",
            "####: ",
            "A9",
            "cut off: F1",
            "as text",
            "F3",
            "covers cells with content",
        ] {
            assert!(problems.contains(part), "{part}: {problems}");
        }
        assert_eq!(tools.pictures().len(), 1);
        // A tidy sheet has no faults.
        let clean = SheetWork::default().look(
            &sales(),
            &Range {
                sheet: 0,
                first: at(0, 0),
                last: at(5, 3),
            },
            false,
        );
        assert_eq!(clean.unwrap().problems, Vec::<String>::new());
    }

    #[test]
    fn wrong_calls_say_what_is_right_and_change_nothing() {
        let before = sales();
        let (mut hands, mut list) = (SheetWork::default(), Suggestions::new());
        let mut tools =
            Tools::new(before.clone(), &mut list, "AI", 0, utc_now()).with_hands(&mut hands, true);
        for (name, args, part) in [
            (
                "make_table",
                json!({"range": "A1:D6", "style": "pink"}),
                "There are: accent1",
            ),
            (
                "make_table",
                json!({"range": "A1:D6", "totals": [{"column": "Cost", "calc": "sum"}]}),
                "Date, City",
            ),
            (
                "pivot_table",
                json!({"source": "A1:D6", "values": [{"column": "Cost"}]}),
                "Date, City",
            ),
            (
                "pivot_table",
                json!({"source": "A1:D6", "values": []}),
                "at least one",
            ),
            (
                "pivot_table",
                json!({"source": "A1:D6", "rows": ["City"], "values": [{"column": "Amount"}], "place": "B3"}),
                "something in this cell",
            ),
            (
                "dashboard",
                json!({"title": "X", "items": [{"kind": "chart", "title": "Y"}]}),
                "source",
            ),
            (
                "dashboard",
                json!({"title": "X", "items": [{"kind": "number", "title": "Y", "formula": "=SUM(C2:C6)"}]}),
                "Data!D2:D90",
            ),
            (
                "what_if",
                json!({"kind": "goal_seek", "result": "C2", "goal": 5, "change": "D2"}),
                "no formula",
            ),
            ("what_if", json!({"kind": "goal_seek"}), "goal"),
            ("what_if", json!({"kind": "scenarios"}), "Good year"),
            ("print_setup", json!({}), "Say what to set"),
            (
                "sparklines",
                json!({"source": "A1:D6", "cells": "F1:F2"}),
                "",
            ),
        ] {
            let error = tools.call(name, &args.to_string()).unwrap_err();
            assert!(error.contains(part), "{name} {args}: {error}");
        }
        assert!(tools.proposals().is_empty() && *tools.scratch() == before);
    }
}
