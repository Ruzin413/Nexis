//! The look of another workbook for this one: theme, cell styles, the looks
//! of headings, rows and totals, widths, number formats, frozen rows and the
//! printed page. Columns belong together by their headings. Values, formulas
//! and names stay as they are.

use std::collections::HashMap;

use ed_ai_client::serde_json::{Value, json};
use ed_ai_tools::SheetMatch;
use ed_editor::rich::is_page_word;
use ed_model::history::Document;
use ed_model::sheet::{
    Cell, CellRef, CellValue, Frozen, HeaderTexts, PageSetup, Sheet, SheetPart, Style, StyleId,
    Workbook,
};
use ed_model::sheet_ops::{Formulas, SheetOp};

/// Most cells that get a look in one go.
const MOST_CELLS: usize = 20_000;
const MOST_COLS: u32 = 200;
/// How far down headings are looked for.
const MOST_HEAD: u32 = 200;

/// A table as a person sees it on a sheet: a row of headings and what is
/// below it.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    head: u32,
    first: u32,
    last: u32,
    /// The last row of it, the total included.
    bottom: u32,
    total: Option<u32>,
}

fn words(cell: Option<&Cell>) -> Option<&str> {
    match &cell?.value {
        CellValue::Text(t) if !t.trim().is_empty() => Some(t.trim()),
        _ => None,
    }
}

fn is_filled(c: &Cell) -> bool {
    c.formula.is_some() || !matches!(c.value, CellValue::Empty)
}

fn row_of(s: &Sheet, row: u32) -> impl Iterator<Item = (u32, &Cell)> {
    let from = CellRef { row, col: 0 };
    let to = CellRef {
        row,
        col: MOST_COLS,
    };
    let cells = s.cells.range(from..=to);
    cells.filter(|c| is_filled(c.1)).map(|(at, c)| (at.col, c))
}

fn is_total(s: &Sheet, row: u32) -> bool {
    let named = row_of(s, row).next().and_then(|c| words(Some(c.1)));
    let named = named.is_some_and(|t| {
        let t = t.to_lowercase();
        ["total", "sum", "जम्मा", "कुल"].iter().any(|w| t.contains(w))
    });
    named || {
        let sums = |c: &Cell| {
            let f = c.formula.as_deref().unwrap_or_default().to_uppercase();
            f.starts_with("SUM(") || f.starts_with("SUBTOTAL(")
        };
        row_of(s, row).any(|c| sums(c.1))
    }
}

/// The first table of a sheet: a row with several words and nothing else,
/// and rows below it.
fn seen(s: &Sheet) -> Option<Seen> {
    let mut rows: Vec<u32> = s.cells.keys().map(|c| c.row).take(MOST_CELLS).collect();
    rows.dedup();
    rows.retain(|r| *r < MOST_HEAD);
    let head = rows.into_iter().find(|row| {
        let cells: Vec<_> = row_of(s, *row).collect();
        let all_words = cells
            .iter()
            .all(|c| words(Some(c.1)).is_some() && c.1.formula.is_none());
        cells.len() > 1 && all_words && row_of(s, row + 1).count() > 1
    })?;
    let cols: Vec<u32> = row_of(s, head).map(|c| c.0).collect();
    let mut bottom = head;
    while row_of(s, bottom + 1).next().is_some() {
        bottom += 1;
    }
    let total = (bottom > head + 1 && is_total(s, bottom)).then_some(bottom);
    Some(Seen {
        head,
        first: *cols.first()?,
        last: *cols.last()?,
        bottom,
        total,
    })
}

/// What a number format makes of a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    General,
    Number,
    Money,
    Percent,
    Date,
    Text,
}

fn kind(format: &str) -> Kind {
    let mut plain = String::new();
    let mut quoted = false;
    let mut in_brackets = false;
    for c in format.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => in_brackets = true,
            ']' if !quoted => in_brackets = false,
            // `[$Rs-4009]` is money, `[Red]` a color.
            '$' if in_brackets => plain.push('$'),
            _ if quoted || in_brackets => {}
            c => plain.push(c.to_ascii_lowercase()),
        }
    }
    let quoted_money = ["rs", "npr", "रु", "€", "£"]
        .iter()
        .any(|m| format.to_lowercase().contains(m));
    match plain.trim() {
        "" | "general" => Kind::General,
        "@" => Kind::Text,
        p if p.contains('%') => Kind::Percent,
        p if p.contains(['$', '€', '£', '¥', '₹']) || quoted_money => Kind::Money,
        p if p.contains(['y', 'd', 'h', 's']) || p.contains("mm") => Kind::Date,
        _ => Kind::Number,
    }
}

/// The number format of a cell: theirs, where it says the same kind of
/// thing or the columns have the same heading and nothing was said here.
fn number_format(own: &str, theirs: &str, by_name: bool) -> bool {
    let (own, theirs) = (kind(own), kind(theirs));
    if theirs == Kind::Text || theirs == Kind::General {
        return false;
    }
    match own {
        Kind::General => by_name || theirs == Kind::Number,
        own => own == theirs,
    }
}

struct Painter<'b> {
    like: &'b Workbook,
    wb: Workbook,
    ops: Vec<SheetOp>,
    made: HashMap<(StyleId, StyleId, bool), StyleId>,
    left: usize,
    cut: bool,
}

impl Painter<'_> {
    fn add(&mut self, op: SheetOp) -> Result<(), String> {
        self.wb.apply(&op).map_err(|e| format!("{e}."))?;
        self.ops.push(op);
        Ok(())
    }

    /// Their style on a cell here that has `own`.
    fn style(&mut self, theirs: StyleId, own: StyleId, by_name: bool) -> Result<StyleId, String> {
        let key = (theirs, own, by_name);
        if let Some(known) = self.made.get(&key) {
            return Ok(*known);
        }
        let usual = Style::default();
        let get = |wb: &Workbook, id: StyleId| wb.styles.get(id.0 as usize).cloned();
        let was = get(&self.wb, own).unwrap_or_default();
        let mut new = get(self.like, theirs).unwrap_or(usual);
        if !number_format(&was.number_format, &new.number_format, by_name) {
            new.number_format.clone_from(&was.number_format);
        }
        (new.unlocked, new.formula_hidden) = (was.unlocked, was.formula_hidden);
        let known = |n: &std::sync::Arc<str>| self.wb.cell_styles.iter().any(|s| s.name == *n);
        new.cell_style = new.cell_style.filter(known);
        let id = match self.wb.styles.iter().position(|s| *s == new) {
            Some(at) => StyleId(at as u32),
            None => {
                let id = StyleId(self.wb.styles.len() as u32);
                self.add(SheetOp::AddStyle(new))?;
                id
            }
        };
        self.made.insert(key, id);
        Ok(id)
    }

    fn paint(
        &mut self,
        sheet: usize,
        at: CellRef,
        theirs: StyleId,
        by_name: bool,
    ) -> Result<(), String> {
        if self.left == 0 {
            self.cut = true;
            return Ok(());
        }
        let own = self.wb.sheets[sheet].style_at(at);
        let style = self.style(theirs, own, by_name)?;
        // Files often have one look under several numbers.
        let look = |id: StyleId| self.wb.styles.get(id.0 as usize);
        if look(style) != look(own) {
            self.left -= 1;
            self.add(SheetOp::SetStyle { sheet, at, style })?;
        }
        Ok(())
    }

    fn sheet(&mut self, sheet: usize, theirs: usize, m: Option<&SheetMatch>) -> Result<(), String> {
        let t = &self.like.sheets[theirs];
        let s = self.wb.sheets[sheet].clone();
        let (own, there) = (seen(&s), seen(t));
        if let (Some(own), Some(there)) = (&own, &there) {
            self.table(sheet, &s, own, t, there, m)?;
        }
        self.pages(sheet, &s, t)?;
        if s.screen.gridlines != t.screen.gridlines {
            let mut screen = s.screen.clone();
            screen.gridlines = t.screen.gridlines;
            let part = SheetPart::Screen(screen);
            self.add(SheetOp::SetPart { sheet, part })?;
        }
        if t.frozen.rows > 0
            && s.frozen.rows == 0
            && let Some(own) = &own
        {
            let part = SheetPart::Frozen(Frozen {
                rows: own.head + 1,
                cols: s.frozen.cols.max(t.frozen.cols.min(1)),
            });
            self.add(SheetOp::SetPart { sheet, part })?;
        }
        Ok(())
    }

    fn table(
        &mut self,
        sheet: usize,
        s: &Sheet,
        own: &Seen,
        t: &Sheet,
        there: &Seen,
        m: Option<&SheetMatch>,
    ) -> Result<(), String> {
        let name = |s: &Sheet, row: u32, col: u32| {
            let head = words(s.cells.get(&CellRef { row, col }));
            head.map(|h| h.to_lowercase()).unwrap_or_default()
        };
        let named = m.map(|m| m.columns.as_slice()).unwrap_or_default();
        // The column there for each one here, and whether they are the same.
        let column = |col: u32| -> (u32, bool) {
            let here = name(s, own.head, col);
            let meant = named.iter().find(|n| n.here.trim().to_lowercase() == here);
            let wanted = meant.map_or(here, |n| n.there.trim().to_lowercase());
            let mut all = there.first..=there.last;
            let found = all.find(|c| !wanted.is_empty() && name(t, there.head, *c) == wanted);
            match found {
                Some(col) => (col, true),
                None => ((there.first + col - own.first).min(there.last), false),
            }
        };
        let columns: Vec<(u32, u32, bool)> = (own.first..=own.last)
            .map(|c| {
                let (there, same) = column(c);
                (c, there, same)
            })
            .collect();
        for (col, theirs, same) in &columns {
            let width = t.col_widths.get(theirs).copied();
            let placed = *theirs - there.first == *col - own.first;
            if *same || placed {
                self.width(sheet, s, *col, own, width)?;
            }
        }
        // Lines above the headings: titles.
        for (n, row) in (0..own.head).enumerate() {
            let row_there = (n as u32).min(there.head.saturating_sub(1));
            let first = row_of(t, row_there).next().filter(|_| there.head > 0);
            let Some((_, like)) = first else { continue };
            for (col, _) in row_of(s, row) {
                self.paint(sheet, CellRef { row, col }, like.style, false)?;
            }
        }
        let is_table = |s: &Sheet, row: u32, col: u32| {
            s.tables.iter().any(|t| {
                let r = t.range;
                (r.top..=r.bottom).contains(&row) && (r.left..=r.right).contains(&col)
            })
        };
        let style_there = |row: u32, col: u32| t.style_at(CellRef { row, col });
        let body = there.head + 1;
        let last_body = there.total.unwrap_or(there.bottom + 1).max(body + 1) - 1;
        // Real tables have a style for all of this.
        if !is_table(s, own.head, own.first) {
            for row in own.head..=own.bottom {
                for (col, theirs, same) in &columns {
                    let at = CellRef { row, col: *col };
                    let row_there = if row == own.head {
                        there.head
                    } else if Some(row) == own.total {
                        there.total.unwrap_or(last_body)
                    } else {
                        // Every other row may be shaded.
                        (body + (row - own.head - 1) % 2).min(last_body)
                    };
                    self.paint(sheet, at, style_there(row_there, *theirs), *same)?;
                }
            }
        } else if let Some(style) = t.tables.first().map(|t| t.style.clone()) {
            let mut tables = s.tables.clone();
            for own in &mut tables {
                own.style.clone_from(&style);
            }
            if tables != s.tables {
                self.add(SheetOp::ChangeTables {
                    sheet,
                    tables,
                    formulas: Formulas::default(),
                })?;
            }
        }
        // Heights that were set for the headings and titles.
        let mut heights = s.row_heights.clone();
        if let Some(h) = t.row_heights.get(there.head) {
            heights.set(own.head, own.head, Some(h));
        }
        for row in 0..own.head.min(there.head) {
            if let Some(h) = t.row_heights.get(row) {
                heights.set(row, row, Some(h));
            }
        }
        if heights != s.row_heights {
            let part = SheetPart::RowHeights(heights);
            self.add(SheetOp::SetPart { sheet, part })?;
        }
        Ok(())
    }

    /// Their width, but never so narrow that what is here is cut off.
    fn width(
        &mut self,
        sheet: usize,
        s: &Sheet,
        col: u32,
        own: &Seen,
        theirs: Option<f64>,
    ) -> Result<(), String> {
        let was = s.col_widths.get(&col).copied();
        let rows = own.head..=own.bottom.min(own.head + 200);
        let long = rows.filter_map(|row| {
            let c = s.cells.get(&CellRef { row, col })?;
            Some(match &c.value {
                CellValue::Text(t) => t.chars().count(),
                // As shown, with commas and a currency.
                CellValue::Number(n) => format!("{n:.0}").len() + 4,
                _ => 0,
            })
        });
        let needs = long.max().unwrap_or(0).min(40) as f64 + 1.5;
        let usual = 9.14;
        let new = theirs.unwrap_or(usual);
        let new = if new < needs {
            needs.min(was.unwrap_or(usual).max(new))
        } else {
            new
        };
        let width = (new != usual || was.is_some()).then_some(new);
        if width != was {
            self.add(SheetOp::SetColWidth { sheet, col, width })?;
        }
        Ok(())
    }

    fn pages(&mut self, sheet: usize, s: &Sheet, t: &Sheet) -> Result<(), String> {
        let mut new = PageSetup {
            row_breaks: s.page.row_breaks.clone(),
            col_breaks: s.page.col_breaks.clone(),
            first_page: s.page.first_page,
            header: s.page.header.clone(),
            comments: s.page.comments,
            errors: s.page.errors,
            ..t.page.clone()
        };
        let own = &s.page.header.odd;
        if own.header.is_empty() && own.footer.is_empty() {
            new.header.odd = HeaderTexts {
                header: codes(&t.page.header.odd.header),
                footer: codes(&t.page.header.odd.footer),
            };
        }
        if new != s.page {
            let part = SheetPart::PageSetup(Box::new(new));
            self.add(SheetOp::SetPart { sheet, part })?;
        }
        Ok(())
    }
}

/// A header or footer without its words: the numbers of the pages, the
/// date, the name of the file and how they look.
fn codes(text: &str) -> String {
    let mut out = String::new();
    let mut said = false;
    let mut words = String::new();
    let mut chars = text.chars().peekable();
    let end = |words: &mut String, out: &mut String| {
        let known = words
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .all(is_page_word);
        if known {
            out.push_str(words);
        }
        words.clear();
    };
    while let Some(c) = chars.next() {
        if c != '&' {
            words.push(c);
            continue;
        }
        let Some(code) = chars.next() else { break };
        if code == '&' {
            words.push_str("and");
            continue;
        }
        end(&mut words, &mut out);
        // Its picture stays in the other file.
        if code.eq_ignore_ascii_case(&'g') {
            continue;
        }
        out.push('&');
        out.push(code);
        match code {
            '"' => {
                for c in chars.by_ref() {
                    out.push(c);
                    if c == '"' {
                        break;
                    }
                }
            }
            'K' => out.extend(chars.by_ref().take(6)),
            c if c.is_ascii_digit() => {
                while let Some(c) = chars.next_if(char::is_ascii_digit) {
                    out.push(c);
                }
            }
            c => said |= "PNDTFAZpndtfaz".contains(c),
        }
    }
    end(&mut words, &mut out);
    match said {
        true => out,
        false => String::new(),
    }
}

/// What the other workbook has, for the model: no words of it.
pub(super) fn told(wb: &Workbook) -> Value {
    let sheets = wb.sheets.iter().take(20).map(|s| {
        let table = seen(s);
        json!({
            "columns": table.as_ref().map(|t| t.last - t.first + 1),
            "headings": table.is_some(), "total_row": table.is_some_and(|t| t.total.is_some()),
            "tables": s.tables.len(), "frozen_rows": s.frozen.rows,
            "landscape": s.page.landscape,
        })
    });
    json!({"sheets": sheets.collect::<Vec<_>>()})
}

/// The words of a workbook, sheet by sheet.
pub(super) fn text(wb: &Workbook, most: usize) -> String {
    let mut out = String::new();
    for s in &wb.sheets {
        out.push_str(&format!("Sheet {}\n", s.name));
        let mut row = None;
        for (at, c) in s.cells.iter().filter(|c| is_filled(c.1)) {
            if row.is_some_and(|r| r != at.row) {
                out.push('\n');
            } else if row.is_some() {
                out.push('\t');
            }
            row = Some(at.row);
            match &c.value {
                CellValue::Text(t) => out.push_str(t),
                CellValue::Number(n) => out.push_str(&n.to_string()),
                CellValue::Bool(b) => out.push_str(if *b { "TRUE" } else { "FALSE" }),
                CellValue::Error(e) => out.push_str(e),
                CellValue::Empty => {}
            }
            if out.len() > most {
                return out;
            }
        }
        out.push('\n');
    }
    out
}

/// Which of their sheets each of ours is like: of the same name, else at the
/// same place, else the first one.
fn sheet_there(like: &Workbook, at: usize, name: &str, meant: Option<&SheetMatch>) -> usize {
    let wanted = meant
        .map(|m| m.like.as_str())
        .filter(|l| !l.trim().is_empty());
    let wanted = wanted.unwrap_or(name).trim().to_lowercase();
    let mut all = like.sheets.iter();
    all.position(|s| s.name.trim().to_lowercase() == wanted)
        .unwrap_or(if at < like.sheets.len() { at } else { 0 })
}

/// Only the colors and fonts, of a file of another kind.
pub(super) fn dress(wb: &Workbook, theme: ed_model::doc::Theme) -> Vec<SheetOp> {
    match *wb.design() == theme {
        true => Vec::new(),
        false => vec![SheetOp::SetDesign(Box::new(wb.designed(theme)))],
    }
}

/// What makes `wb` look like `like`, and what was left.
pub(super) fn take(
    wb: &Workbook,
    like: &Workbook,
    matches: &[SheetMatch],
) -> Result<(Vec<SheetOp>, Vec<String>), String> {
    let mut p = Painter {
        like,
        wb: wb.clone(),
        ops: Vec::new(),
        made: HashMap::new(),
        left: MOST_CELLS,
        cut: false,
    };
    let mut design = wb.designed(ed_model::doc::Theme::clone(&like.design()));
    if let (Some(own), Some(theirs)) = (design.styles.first_mut(), like.styles.first()) {
        own.font_name.clone_from(&theirs.font_name);
        own.font_size = theirs.font_size;
        own.themed = theirs.themed;
    }
    if *wb.design() == *like.design() {
        design.design.clone_from(&wb.design);
    }
    for s in &like.cell_styles {
        match design.cell_styles.iter_mut().find(|o| o.name == s.name) {
            Some(own) => *own = s.clone(),
            None => design.cell_styles.push(s.clone()),
        }
    }
    p.add(SheetOp::SetDesign(Box::new(design)))?;
    let mut notes = Vec::new();
    for (i, s) in wb.sheets.iter().enumerate() {
        let is = |m: &&SheetMatch| m.sheet.trim().eq_ignore_ascii_case(s.name.trim());
        let meant = matches.iter().find(is);
        p.sheet(i, sheet_there(like, i, &s.name, meant), meant)?;
    }
    for m in matches {
        let here = wb
            .sheets
            .iter()
            .any(|s| s.name.trim().eq_ignore_ascii_case(m.sheet.trim()));
        if !here {
            notes.push(format!(
                "There is no sheet \u{201c}{}\u{201d} here.",
                m.sheet.trim()
            ));
        }
    }
    if p.cut {
        notes.push(format!("Only the first {MOST_CELLS} cells got the look."));
    }
    // One that changes nothing is no proposal.
    match p.wb == *wb {
        true => Ok((Vec::new(), notes)),
        false => Ok((p.ops, notes)),
    }
}

#[cfg(test)]
#[path = "sheet_like_tests.rs"]
mod tests;
