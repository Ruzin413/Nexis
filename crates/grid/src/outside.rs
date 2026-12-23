//! Cells of other programs, and cells for them: tables of web pages, Word and
//! Excel become a [`Clip`] like one copied here, and a clip becomes a table.

use std::collections::HashMap;

use ed_formula::{Expr, parse, visit_parts};
use ed_html::{Block, Cell as OutCell, Content, Line, LineKind, Para, Row, Table, Upright, Value};
use ed_model::doc::{
    Align, CharFormat, Color, FontRef, Link, OBJECT, ParaFormat, Paragraph, RichText, Twips,
    Underline, VerticalAlign,
};
use ed_model::sheet::{
    Border, BorderLine, Borders, Cell, CellLink, CellRange, CellRef, CellValue, HAlign, Script,
    Sheet, Style, StyleId, UnderlineKind, VAlign,
};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS};

use crate::book::{Book, DEFAULT_COL_WIDTH};
use crate::clip::{Clip, MAX_PASTE_CELLS, cell_text};
use crate::entry::{Entry, MAX_TEXT, parse_entry};
use crate::format::is_general;
use crate::nav::Rect;
use crate::view::width_px;

/// What is copied goes out as text only when it is more than this: 100,000
/// cells with their look take 0.8 seconds more than their text alone.
const MOST_CELLS: u64 = 30_000;

/// One paragraph or cell of what was copied, in one look.
fn words(blocks: &[Block], out: &mut String, chars: &mut Option<CharFormat>) {
    for b in blocks {
        match b {
            Block::Para(p) => {
                if !out.is_empty() {
                    out.push('\n');
                }
                let text = &p.text.text;
                // The look of its first letter that is seen.
                if chars.is_none()
                    && let Some(at) = text.text.find(|c: char| !c.is_whitespace())
                {
                    *chars = text.format_at(at).cloned();
                }
                out.extend(text.text.chars().filter(|c| *c != OBJECT));
            }
            Block::Table(t) => {
                for c in t.rows.iter().flat_map(|r| &r.cells) {
                    words(&c.blocks, out, chars);
                }
            }
        }
    }
}

/// Everything as rows: a paragraph is one, with a column for each tab.
fn rows_of(content: &Content) -> Vec<Row> {
    let mut out = Vec::new();
    for b in &content.blocks {
        match b {
            Block::Table(t) => out.extend(t.rows.iter().cloned()),
            Block::Para(p) => {
                let mut cells = Vec::new();
                let text = &p.text.text;
                let mut at = 0;
                for (column, part) in text.text.split('\t').enumerate() {
                    let piece = Para {
                        text: Paragraph {
                            text: text.slice(at..at + part.len()),
                            format: p.text.format.clone(),
                        },
                        ..p.clone()
                    };
                    at += part.len() + 1;
                    if !part.is_empty() {
                        cells.push(OutCell {
                            column,
                            columns: 1,
                            rows: 1,
                            blocks: vec![Block::Para(piece)],
                            ..OutCell::default()
                        });
                    }
                }
                out.push(Row {
                    cells,
                    ..Row::default()
                });
            }
        }
    }
    // Empty lines at the end are nothing to paste.
    let empty = |r: &Row| {
        r.cells.iter().all(|c| {
            let mut text = String::new();
            words(&c.blocks, &mut text, &mut None);
            let bare = c.fill.is_none() && c.lines.iter().all(Option::is_none);
            text.trim().is_empty() && c.value.is_none() && bare
        })
    };
    while out.last().is_some_and(empty) {
        out.pop();
    }
    out
}

fn border(line: Line) -> Border {
    let line_of = |thin, medium| if line.width >= 8 { medium } else { thin };
    Border {
        line: match line.kind {
            LineKind::Solid if line.width >= 16 => BorderLine::Thick,
            LineKind::Solid => line_of(BorderLine::Thin, BorderLine::Medium),
            LineKind::Double => BorderLine::Double,
            LineKind::Dotted => BorderLine::Dotted,
            LineKind::Dashed => line_of(BorderLine::Dashed, BorderLine::MediumDashed),
            LineKind::DotDash => line_of(BorderLine::DashDot, BorderLine::MediumDashDot),
            LineKind::DotDotDash => line_of(BorderLine::DashDotDot, BorderLine::MediumDashDotDot),
            LineKind::Hair => BorderLine::Hair,
        },
        color: line.color.filter(|c| *c != 0),
    }
}

fn line(b: Border) -> Line {
    use BorderLine as B;
    let (kind, width) = match b.line {
        B::Thin => (LineKind::Solid, 4),
        B::Medium => (LineKind::Solid, 8),
        B::Thick => (LineKind::Solid, 12),
        B::Double => (LineKind::Double, 18),
        B::Hair => (LineKind::Hair, 4),
        B::Dotted => (LineKind::Dotted, 4),
        B::Dashed => (LineKind::Dashed, 4),
        B::MediumDashed => (LineKind::Dashed, 8),
        B::DashDot => (LineKind::DotDash, 4),
        B::MediumDashDot | B::SlantDashDot => (LineKind::DotDash, 8),
        B::DashDotDot => (LineKind::DotDotDash, 4),
        B::MediumDashDotDot => (LineKind::DotDotDash, 8),
    };
    Line {
        kind,
        width,
        color: b.color,
    }
}

/// Text as a cell can hold it.
fn cut(text: &str) -> String {
    if text.len() <= MAX_TEXT || text.encode_utf16().count() <= MAX_TEXT {
        return text.to_owned();
    }
    let mut left = MAX_TEXT;
    let fits = |c: &char| match left.checked_sub(c.len_utf16()) {
        Some(rest) => {
            left = rest;
            true
        }
        None => false,
    };
    text.chars().take_while(fits).collect()
}

/// A formula in R1C1 style as the cell `at` has it. `None` when it reaches out
/// of the sheet or is about things that only the other workbook has.
pub(crate) fn from_r1c1(formula: &str, at: CellRef) -> Option<String> {
    let mut out = String::with_capacity(formula.len());
    let mut rest = formula;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            // Doubled quotes begin another text, which is as well.
            let end = rest[1..].find('"')? + 2;
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            before = '"';
            continue;
        }
        let in_word = before.is_alphanumeric() || matches!(before, '_' | '.' | '\\');
        if matches!(c, 'R' | 'C')
            && !in_word
            && let Some((first, after)) = one_end(rest, at)?
        {
            let (mut end, mut after) = (None, after);
            if let Some(next) = after.strip_prefix(':')
                && let Some((second, rest)) = one_end(next, at)?
            {
                (end, after) = (Some(second), rest);
            }
            let whole = first.row.is_none() || first.col.is_none();
            out.push_str(&first.text());
            if let Some(end) = end.or_else(|| whole.then(|| first.clone())) {
                out.push(':');
                out.push_str(&end.text());
            }
            rest = after;
            before = 'A';
            continue;
        }
        // Another sheet or file, a name in quotes, or a table.
        if matches!(c, '!' | '\'' | '[' | '#') && !rest.starts_with("#N/A") {
            return None;
        }
        out.push(c);
        before = c;
        rest = &rest[c.len_utf8()..];
    }
    // Names mean something else here, or nothing.
    let expr = parse(&out).ok()?;
    let mut named = false;
    visit_parts(&expr, &mut |e| {
        named |= matches!(e, Expr::Name(_) | Expr::Table(_));
    });
    (!named).then_some(out)
}

/// A row or a column: its number from 0, and whether it stays when the
/// formula moves.
type Side = (u32, bool);

#[derive(Clone)]
struct End {
    row: Option<Side>,
    col: Option<Side>,
}

impl End {
    fn text(&self) -> String {
        let stays = |s: Side| if s.1 { "$" } else { "" };
        let mut out = String::new();
        if let Some(c) = self.col {
            out.push_str(stays(c));
            out.push_str(&ed_formula::column_name(c.0));
        }
        if let Some(r) = self.row {
            out.push_str(stays(r));
            out.push_str(&(r.0 + 1).to_string());
        }
        out
    }
}

/// `R[-1]C5` at the start of `text`, and what follows it. The outer `None` is
/// a place that is not on the sheet, the inner one another word.
fn one_end(text: &str, at: CellRef) -> Option<Option<(End, &str)>> {
    let side = |text: &str, letter: char, own: u32, most: u32| -> Option<(Option<Side>, usize)> {
        let Some(rest) = text.strip_prefix(letter) else {
            return Some((None, 0));
        };
        if let Some(inside) = rest.strip_prefix('[') {
            let end = inside.find(']')?;
            let by: i64 = inside[..end].parse().ok()?;
            let to = u32::try_from(i64::from(own) + by).ok()?;
            return (to < most).then_some((Some((to, false)), end + 3));
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return Some((Some((own, false)), 1));
        }
        let n: u32 = rest[..digits].parse().ok()?;
        let there = (1..=most).contains(&n);
        there.then(|| (Some((n - 1, true)), digits + 1))
    };
    let (row, used) = side(text, 'R', at.row, MAX_ROWS)?;
    let (col, more) = side(&text[used..], 'C', at.col, MAX_COLS)?;
    let after = &text[used + more..];
    // `ROUND(`, `COUNT(` and names begin with these letters too.
    let word = after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '('));
    if word || row.is_none() && col.is_none() {
        return Some(None);
    }
    Some(Some((End { row, col }, after)))
}

impl Book {
    /// What another program copied, as if it had been copied here from cells
    /// at `dest`, so that it can be pasted in every way there is.
    pub fn clip_from(&self, sheet: usize, content: &Content, dest: Rect) -> Option<Clip> {
        let rows = rows_of(content);
        let places = rows.iter().enumerate().flat_map(|(r, row)| {
            let ends = move |c: &OutCell| (r + c.rows.max(1), c.column + c.columns.max(1));
            row.cells.iter().map(ends)
        });
        let (height, width) = places.fold((rows.len(), 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let height = height.min((MAX_ROWS - dest.top) as usize) as u32;
        let width = width.min((MAX_COLS - dest.left) as usize) as u32;
        if height == 0 || width == 0 {
            return None;
        }
        let mut clip = Clip::blank(
            sheet,
            Rect {
                top: dest.top,
                left: dest.left,
                bottom: dest.top + height - 1,
                right: dest.left + width - 1,
            },
        );
        clip.outside = true;
        let mut made: HashMap<String, StyleId> = HashMap::new();
        let mut count = 0u64;
        for (r, row) in rows.iter().enumerate().take(height as usize) {
            for c in row.cells.iter().filter(|c| c.column < width as usize) {
                let (r, column) = (r as u32, c.column as u32);
                let right = (c.column + c.columns.max(1)).min(width as usize) as u32;
                let down = (r as usize + c.rows.max(1)).min(height as usize) as u32;
                let mut text = String::new();
                let mut chars = None;
                words(&c.blocks, &mut text, &mut chars);
                let at = CellRef {
                    row: dest.top + r,
                    col: dest.left + column,
                };
                let (value, formula, format) = self.content_of(c, &text, at);
                let style = self.style_of(c, chars.as_ref(), &value, &text, format);
                let id = *made.entry(format!("{style:?}")).or_insert_with(|| {
                    let all = self.workbook().styles.iter().chain(&clip.styles);
                    let known = all.clone().position(|s| *s == style);
                    let id = known.unwrap_or_else(|| all.count());
                    if known.is_none() {
                        clip.styles.push(style.clone());
                    }
                    StyleId(id as u32)
                });
                let link = chars.as_ref().and_then(|c| c.link.as_ref()?.url.clone());
                if let Some(target) = link {
                    clip.extras.links.push(CellLink {
                        range: CellRange::from(Rect::cell(CellRef {
                            row: r,
                            col: column,
                        })),
                        target,
                        tip: String::new(),
                    });
                }
                if right - column > 1 || down - r > 1 {
                    clip.extras.merges.push(CellRange {
                        top: r,
                        left: column,
                        bottom: down - 1,
                        right: right - 1,
                    });
                }
                count += u64::from(right - column) * u64::from(down - r);
                if count > 10 * MAX_PASTE_CELLS {
                    return None;
                }
                // The lines of merged cells are on every one of them.
                for y in r..down {
                    for x in column..right {
                        let first = (y, x) == (r, column);
                        if id == StyleId::default() && !first {
                            continue;
                        }
                        let cell = Cell {
                            value: match first {
                                true => value.clone(),
                                false => CellValue::Empty,
                            },
                            formula: formula.clone().filter(|_| first),
                            style: id,
                            ..Cell::default()
                        };
                        if cell != Cell::default() {
                            clip.cells.push((y, x, cell));
                        }
                    }
                }
            }
        }
        clip.extras.links.retain(CellLink::is_valid);
        Some(clip)
    }

    /// The value, formula and number format of a cell.
    fn content_of(
        &self,
        c: &OutCell,
        text: &str,
        at: CellRef,
    ) -> (CellValue, Option<String>, Option<String>) {
        let own = c.number_format.as_deref().map(ed_html::number_code);
        let own = own.filter(|f| !is_general(f)).map(str::to_owned);
        let formula = c.formula.as_deref().and_then(|f| from_r1c1(f, at));
        let value = match &c.value {
            Some(Value::Number(n)) => CellValue::Number(*n),
            Some(Value::Bool(b)) => CellValue::Bool(*b),
            Some(Value::Error) => CellValue::Error(text.trim().to_owned()),
            Some(Value::Text) => CellValue::Text(cut(text)),
            // Only shown: read as if it was typed, but never as a formula,
            // for a page could have anything in it.
            None => {
                let shown = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{a0}');
                let as_text = own.as_deref() == Some("@") || shown.starts_with(['=', '\'']);
                let entry = match as_text {
                    true => None,
                    false => parse_entry(shown, self.workbook().date1904).ok(),
                };
                match entry {
                    Some(Entry::Value { value, format }) => {
                        return (value, None, own.or(format.map(str::to_owned)));
                    }
                    _ if shown.is_empty() => CellValue::Empty,
                    _ => CellValue::Text(cut(shown)),
                }
            }
        };
        (value, formula, own)
    }

    fn style_of(
        &self,
        c: &OutCell,
        chars: Option<&CharFormat>,
        value: &CellValue,
        text: &str,
        number_format: Option<String>,
    ) -> Style {
        let (font, points) = self.default_font();
        let none = CharFormat::default();
        let f = chars.unwrap_or(&none);
        // Letters of Nepali have a font and a size of their own there.
        let complex = text.chars().any(|c| matches!(c, '\u{900}'..='\u{97F}'));
        let (name, size) = match complex {
            true => (&f.font_cs, f.size_cs.or(f.size)),
            false => (&f.font, f.size),
        };
        let name = match name.as_ref().or(f.font.as_ref()) {
            Some(FontRef::Name(n)) if !n.eq_ignore_ascii_case(font) => Some(n.clone()),
            _ => None,
        };
        let size = size.map(|s| f64::from(s) / 2.0).filter(|s| *s != points);
        let para = c.blocks.iter().find_map(|b| match b {
            Block::Para(p) => p.text.format.align.clone(),
            Block::Table(_) => None,
        });
        let is_number = matches!(value, CellValue::Number(_));
        let [left, right, top, bottom] = c.lines.map(|l| l.map(border));
        let underline = f.underline.as_ref().filter(|u| **u != Underline::None);
        Style {
            number_format: number_format.unwrap_or_default(),
            bold: f.bold == Some(true),
            italic: f.italic == Some(true),
            font_color: match f.color {
                Some(Color::Rgb(c)) if c != 0 => Some(c),
                _ => None,
            },
            fill_color: c.fill.filter(|f| *f != 0xFF_FFFF || c.value.is_some()),
            font_name: name,
            font_size: size,
            underline: underline.is_some(),
            underline_kind: match underline {
                Some(Underline::Double) => UnderlineKind::Double,
                _ => UnderlineKind::Single,
            },
            strike: f.strike == Some(true),
            script: match f.vertical {
                Some(VerticalAlign::Superscript) => Script::Super,
                Some(VerticalAlign::Subscript) => Script::Sub,
                _ => Script::Normal,
            },
            h_align: match c.align.clone().or(para) {
                Some(Align::Left) if is_number => HAlign::Left,
                Some(Align::Center) => HAlign::Center,
                Some(Align::Right) if !is_number => HAlign::Right,
                Some(Align::Justify | Align::Distribute) => HAlign::Justify,
                _ => HAlign::General,
            },
            v_align: match c.upright {
                Some(Upright::Top) => VAlign::Top,
                Some(Upright::Middle) => VAlign::Center,
                _ => VAlign::Bottom,
            },
            wrap: text.contains('\n') || c.value.is_some() && !c.no_wrap,
            borders: Borders {
                left,
                right,
                top,
                bottom,
                diagonal: None,
            },
            ..Style::default()
        }
    }

    /// Copied cells for other programs, as they look here. `None` when these
    /// are too many.
    pub fn content_from(&self, clip: &Clip) -> Option<Content> {
        let used = |f: fn(&(u32, u32, Cell)) -> u32| clip.cells.iter().map(f).max();
        let (height, width) = clip.size();
        let merged = |f: fn(&CellRange) -> u32| clip.extras.merges.iter().map(f).max();
        let rows = used(|c| c.0).max(merged(|m| m.bottom)).unwrap_or(0) + 1;
        let cols = used(|c| c.1).max(merged(|m| m.right)).unwrap_or(0) + 1;
        let (rows, cols) = (rows.min(height), cols.min(width));
        if u64::from(rows) * u64::from(cols) > MOST_CELLS {
            return None;
        }
        // By the first cell of the merged ones: how many columns and rows; and
        // those that are covered.
        let mut firsts = HashMap::new();
        let mut covered = std::collections::HashSet::new();
        for m in &clip.extras.merges {
            firsts.insert(
                (m.top, m.left),
                (m.right - m.left + 1, m.bottom - m.top + 1),
            );
            for r in m.top..=m.bottom.min(rows - 1) {
                covered.extend((m.left..=m.right).map(|c| (r, c)));
            }
            covered.remove(&(m.top, m.left));
        }
        let twips = |px: f32| (px * 15.0) as Twips;
        let sheet = self.sheet(clip.sheet)?;
        let width_of = |c: u32| sheet.col_widths.get(&(clip.rect.left + c)).copied();
        let mut table = Table {
            columns: (0..cols)
                .map(|c| Some(twips(width_px(width_of(c).unwrap_or(DEFAULT_COL_WIDTH)))))
                .collect(),
            ..Table::default()
        };
        let mut looks = HashMap::new();
        for r in 0..rows {
            let mut cells = Vec::new();
            for c in (0..cols).filter(|c| !covered.contains(&(r, *c))) {
                let at = CellRef {
                    row: clip.source_row(r),
                    col: clip.rect.left + c,
                };
                let (columns, down) = firsts.get(&(r, c)).copied().unwrap_or((1, 1));
                let mut cell = self.cell_for_others(sheet, clip, at, &mut looks);
                cell.column = c as usize;
                (cell.columns, cell.rows) = (columns as usize, down as usize);
                cells.push(cell);
            }
            table.rows.push(Row {
                cells,
                ..Row::default()
            });
        }
        Some(Content {
            blocks: vec![Block::Table(table)],
            ..Content::default()
        })
    }

    /// How cells of a style look, and the text in them.
    fn look_for_others(&self, style: &Style) -> (OutCell, CharFormat) {
        let (font, points) = self.font_of(style);
        let name = Some(FontRef::Name(font.to_owned()));
        let size = Some((points * 2.0).round() as u32);
        let on = |v: bool| v.then_some(true);
        let chars = CharFormat {
            bold: on(style.bold),
            bold_cs: on(style.bold),
            italic: on(style.italic),
            italic_cs: on(style.italic),
            strike: on(style.strike),
            underline: style
                .underline
                .then_some(match style.underline_kind.is_double() {
                    true => Underline::Double,
                    false => Underline::Single,
                }),
            font_cs: name.clone(),
            font: name,
            size,
            size_cs: size,
            color: style.font_color.map(Color::Rgb),
            vertical: match style.script {
                Script::Super => Some(VerticalAlign::Superscript),
                Script::Sub => Some(VerticalAlign::Subscript),
                Script::Normal => None,
            },
            ..CharFormat::default()
        };
        let b = &style.borders;
        let cell = OutCell {
            fill: style.fill_color,
            lines: [b.left, b.right, b.top, b.bottom].map(|b| b.map(line)),
            upright: Some(match style.v_align {
                VAlign::Top => Upright::Top,
                VAlign::Center => Upright::Middle,
                VAlign::Bottom => Upright::Bottom,
            }),
            no_wrap: !style.wrap,
            number_format: Some(style.number_format.clone()).filter(|f| !is_general(f)),
            align: match style.h_align {
                HAlign::General => None,
                HAlign::Left => Some(Align::Left),
                HAlign::Center => Some(Align::Center),
                HAlign::Right => Some(Align::Right),
                HAlign::Justify => Some(Align::Justify),
            },
            ..OutCell::default()
        };
        (cell, chars)
    }

    /// A cell of a copy with the look that its style gives.
    fn cell_for_others(
        &self,
        sheet: &Sheet,
        clip: &Clip,
        at: CellRef,
        looks: &mut HashMap<StyleId, (OutCell, CharFormat)>,
    ) -> OutCell {
        let id = sheet.style_at(at);
        let look = looks.entry(id);
        let (cell, chars) = look.or_insert_with(|| self.look_for_others(self.style(id)));
        let mut chars = chars.clone();
        if !sheet.links.is_empty() {
            let place = CellRange::from(Rect::cell(at));
            let link = sheet.links.iter().find(|l| l.range.intersects(&place));
            chars.link = link.filter(|l| l.place().is_none()).map(|l| Link {
                url: Some(l.target.clone()),
                ..Link::default()
            });
        }
        let value = match &*self.value_at(clip.sheet, at) {
            CellValue::Number(n) => Some(Value::Number(*n)),
            CellValue::Text(_) => Some(Value::Text),
            CellValue::Bool(b) => Some(Value::Bool(*b)),
            CellValue::Error(_) => Some(Value::Error),
            CellValue::Empty => None,
        };
        let text = cell_text(self, clip.sheet, at);
        OutCell {
            blocks: vec![Block::Para(Para {
                text: Paragraph {
                    text: RichText::plain(&text, chars),
                    format: ParaFormat::default(),
                },
                ..Para::default()
            })],
            value,
            ..cell.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::copy;
    use crate::{PasteSpecial, PasteWhat};
    use ed_html::{Kind, read, read_sheet, unwrap, wrap, write};

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/../html/tests/data/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn page(html: &str) -> Content {
        read(html, &mut |_| None)
    }

    fn cells_of_excel() -> Content {
        let xml = String::from_utf8(data("excel.xml")).unwrap();
        Content {
            blocks: vec![Block::Table(read_sheet(&xml).unwrap())],
            ..Content::default()
        }
    }

    /// Pasted at B3.
    fn pasted(content: &Content) -> Book {
        let mut book = Book::new();
        let dest = Rect::cell(at(2, 1));
        let clip = book.clip_from(0, content, dest).unwrap();
        book.paste_clip(0, &clip, dest).unwrap();
        book
    }

    #[test]
    fn cells_of_excel_come_exactly() {
        let mut book = pasted(&cells_of_excel());
        let value = |r, c| book.value_at(0, at(r, c)).into_owned();
        let text = |t: &str| CellValue::Text(t.into());
        assert_eq!(value(2, 1), text("Item"));
        assert_eq!(value(3, 1), text("नेपाली"));
        assert_eq!(value(3, 2), CellValue::Number(1234.5));
        assert_eq!(value(3, 3), CellValue::Number(45_000.0));
        assert_eq!(value(4, 1), text("007"));
        assert_eq!(value(4, 2), CellValue::Number(2469.0));
        assert_eq!(value(4, 3), CellValue::Bool(true));
        assert_eq!(value(6, 1), CellValue::Error("#DIV/0!".into()));
        assert_eq!(value(7, 1), text("two\nlines"));
        // The formula is about the same cells as there.
        assert_eq!(
            book.cell(0, at(4, 2)).unwrap().formula.as_deref(),
            Some("C4*2")
        );
        let shown = |r, c| cell_text(&book, 0, at(r, c));
        assert_eq!(
            (shown(3, 2), shown(3, 3)),
            ("1,234.50".into(), "2023-03-15".into())
        );
        assert_eq!(shown(5, 3), "12.5%");
        let merged = CellRange {
            top: 5,
            left: 1,
            bottom: 5,
            right: 2,
        };
        assert_eq!(book.sheet(0).unwrap().merges, [merged]);
        let head = book.cell_style(0, at(2, 1));
        assert!(head.bold && head.fill_color == Some(0xFFFF00));
        assert_eq!((&head.font_name, head.font_size), (&None, None));
        assert_eq!(head.borders.left.unwrap().line, BorderLine::Thin);
        assert_eq!(book.cell_style(0, at(5, 1)).h_align, HAlign::Center);
        assert!(book.cell_style(0, at(7, 1)).wrap);
        // One step.
        assert!(book.undo());
        assert_eq!(book.cells_in(0, Rect::cell(at(3, 2))).count(), 0);
        assert!(book.sheet(0).unwrap().merges.is_empty());
        assert!(!book.can_undo());
    }

    #[test]
    fn values_alone_take_the_look_of_the_place() {
        let mut book = Book::new();
        book.enter(0, at(3, 2), "1").unwrap();
        book.format_ranges(0, &[Rect::cell(at(3, 2))], "Italic", |s| s.italic = true)
            .unwrap();
        let dest = Rect::cell(at(2, 1));
        let clip = book.clip_from(0, &cells_of_excel(), dest).unwrap();
        let how = PasteSpecial {
            what: PasteWhat::Values,
            ..PasteSpecial::default()
        };
        book.paste_special(0, &clip, dest, how).unwrap();
        assert_eq!(*book.value_at(0, at(3, 2)), CellValue::Number(1234.5));
        assert!(book.cell_style(0, at(3, 2)).italic);
        assert!(!book.cell_style(0, at(2, 1)).bold);
        assert_eq!(book.cell(0, at(4, 2)).unwrap().formula, None);
    }

    #[test]
    fn tables_of_pages_are_read_as_typed_but_run_nothing() {
        let book = pasted(&page(
            "<table><tr><th>Name<th>Sum<tr><td>=1+1<td>1,200<tr><td>12%<td>2024-05-06\
             <tr><td colspan=2><a href='https://a.example/x'>link</a></table>",
        ));
        let value = |r, c| book.value_at(0, at(r, c)).into_owned();
        assert_eq!(value(3, 1), CellValue::Text("=1+1".into()));
        assert_eq!(value(3, 2), CellValue::Number(1200.0));
        assert_eq!(value(4, 1), CellValue::Number(0.12));
        assert_eq!(value(4, 2), CellValue::Number(45_418.0));
        assert!(book.cell_style(0, at(2, 1)).bold);
        assert!(
            book.sheet(0)
                .unwrap()
                .cells
                .values()
                .all(|c| c.formula.is_none())
        );
        let link = &book.sheet(0).unwrap().links[0];
        assert_eq!(link.target, "https://a.example/x");
    }

    #[test]
    fn lines_of_text_go_below_each_other() {
        let book = pasted(&page(
            "<p>a\u{a0}b</p><p>c<span style='mso-tab-count:1'>   </span><b>7</b></p>",
        ));
        let value = |r, c| book.value_at(0, at(r, c)).into_owned();
        assert_eq!(value(2, 1), CellValue::Text("a\u{a0}b".into()));
        assert_eq!(
            (value(3, 1), value(3, 2)),
            (CellValue::Text("c".into()), CellValue::Number(7.0))
        );
        assert!(book.cell_style(0, at(3, 2)).bold);
    }

    #[test]
    fn formulas_change_from_numbers_to_letters() {
        let to = |f: &str| from_r1c1(f, at(9, 3));
        for (from, a1) in [
            ("R[-1]C*2", "D9*2"),
            ("SUM(R1C1:R[-1]C[2])", "SUM($A$1:F9)"),
            ("RC[-1]+RC1", "C10+$A10"),
            ("SUM(C[-1])", "SUM(C:C)"),
            ("SUM(R2:R3)", "SUM($2:$3)"),
            ("ROUND(RC[-1],2)&\"R1C1\"", "ROUND(C10,2)&\"R1C1\""),
            ("COUNTIF(C1:C2,\"a\"\"R\")", "COUNTIF($A:$B,\"a\"\"R\")"),
            ("1/0", "1/0"),
        ] {
            assert_eq!(to(from).as_deref(), Some(a1), "{from}");
        }
        for wrong in [
            "R[-10]C",
            "Sheet2!R1C1",
            "Rate*2",
            "Table1[Sum]",
            "'a b'!RC",
            "\"open",
            "R0C1",
        ] {
            assert_eq!(to(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn cells_go_out_and_come_back() {
        let book = pasted(&cells_of_excel());
        let area = Rect {
            top: 2,
            left: 1,
            bottom: 7,
            right: 3,
        };
        let content = book.content_from(&copy(&book, 0, area, false)).unwrap();
        let html = write(&content, Kind::Sheet, &mut |_, _| None);
        let back = page(&unwrap(&wrap(&html)).unwrap());
        let other = pasted(&back);
        for r in 2..=7 {
            for c in 1..=3 {
                let at = at(r, c);
                assert_eq!(other.value_at(0, at), book.value_at(0, at), "{at:?}");
                assert_eq!(cell_text(&other, 0, at), cell_text(&book, 0, at), "{at:?}");
                let (a, b) = (book.cell_style(0, at), other.cell_style(0, at));
                assert_eq!((b.bold, b.fill_color), (a.bold, a.fill_color), "{at:?}");
                assert_eq!(b.borders, a.borders, "{at:?}");
            }
        }
        assert_eq!(
            other.sheet(0).unwrap().merges,
            book.sheet(0).unwrap().merges
        );
    }

    #[test]
    fn large_copies_go_out_as_text() {
        let mut book = Book::new();
        book.enter(0, at(0, 0), "1").unwrap();
        book.enter(0, at(99_999, 9), "1").unwrap();
        let all = Rect {
            top: 0,
            left: 0,
            bottom: 99_999,
            right: 9,
        };
        assert!(book.content_from(&copy(&book, 0, all, false)).is_none());
    }

    proptest::proptest! {
        #[test]
        fn no_table_breaks_a_sheet(parts in proptest::collection::vec(proptest::sample::select(vec![
            "<table>", "<tr>", "<td colspan=3>", "<td rowspan=900>", "<td x:num='1e300'>", "<td x:str>", "</table>",
            "<p>", "=1+1", "7", "\u{905}", "<td style='mso-number-format:\"0;;;@\"'>", "<b>", "<li>", "<br>",
        ]), 0..50), row in proptest::sample::select(vec![0, 1_048_570]), col in proptest::sample::select(vec![0, 16_380])) {
            let mut book = Book::new();
            let dest = Rect::cell(at(row, col));
            if let Some(clip) = book.clip_from(0, &page(&parts.concat()), dest) {
                let area = book.paste_clip(0, &clip, dest).unwrap();
                proptest::prop_assert!(area.bottom < MAX_ROWS && area.right < MAX_COLS);
                book.undo();
            }
            proptest::prop_assert_eq!(book.cells_in(0, Rect { top: 0, left: 0, bottom: MAX_ROWS - 1, right: MAX_COLS - 1 }).count(), 0);
        }

        #[test]
        fn no_formula_breaks_it(text in "[RC\\[\\]:0-9+\"('!-]{0,30}") {
            from_r1c1(&text, at(5, 5));
        }
    }
}
