//! Copy, cut and paste: tab-separated text for other programs, and cells
//! with formulas whose relative references shift, as in Excel.

use std::collections::HashMap;

use ed_formula::{number_to_text, parse, shift_relative};
use ed_model::sheet::{Cell, CellRef, CellValue, Comment, SheetPart, Style};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS, SheetOp};

use crate::book::{Book, BookError};
use crate::format::general_number;
use crate::nav::Rect;
use crate::paste::{Extras, PasteSpecial};

/// Most cells a tiled paste writes; beyond it the block is pasted once.
pub(crate) const MAX_PASTE_CELLS: u64 = 200_000;

/// Cells copied or cut inside the app.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub sheet: usize,
    pub rect: Rect,
    /// Cells by offset from the rectangle's top-left corner.
    pub cells: Vec<(u32, u32, Cell)>,
    /// Notes on the cells, by the same offsets.
    pub notes: Vec<(u32, u32, Comment)>,
    /// What went on the system clipboard; a paste of other text is a paste
    /// from another program.
    pub text: String,
    pub cut: bool,
    /// The row each row of `cells` came from, when the filter left some out.
    rows: Option<Vec<u32>>,
    pub(crate) extras: Extras,
    /// Styles that cells of another program need. Their numbers follow those
    /// that the workbook has.
    pub(crate) styles: Vec<Style>,
    /// The cells are not of this workbook.
    pub(crate) outside: bool,
}

impl Clip {
    /// Nothing, of cells at `rect`.
    pub(crate) fn blank(sheet: usize, rect: Rect) -> Clip {
        Clip {
            sheet,
            rect,
            cells: Vec::new(),
            notes: Vec::new(),
            text: String::new(),
            cut: false,
            rows: None,
            extras: Extras::default(),
            styles: Vec::new(),
            outside: false,
        }
    }

    /// How many rows a paste fills.
    fn height(&self) -> u32 {
        let shown = self.rows.as_ref().map(|r| r.len() as u32);
        shown.unwrap_or(self.rect.rows())
    }

    /// How many rows and columns a paste fills.
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.height(), self.rect.cols())
    }

    /// The notes with rows as columns, for a paste of notes only.
    pub(crate) fn turned(&self) -> Clip {
        let (rows, cols) = self.size();
        let (bottom, right) = (self.rect.top + cols - 1, self.rect.left + rows - 1);
        Clip {
            sheet: self.sheet,
            rect: Rect {
                bottom,
                right,
                ..self.rect
            },
            cells: Vec::new(),
            notes: self
                .notes
                .iter()
                .map(|(r, c, n)| (*c, *r, n.clone()))
                .collect(),
            text: String::new(),
            cut: false,
            rows: None,
            extras: Extras::default(),
            styles: Vec::new(),
            outside: false,
        }
    }

    /// The row that row `offset` of `cells` came from.
    pub(crate) fn source_row(&self, offset: u32) -> u32 {
        let row = self.rows.as_ref().and_then(|r| r.get(offset as usize));
        row.copied().unwrap_or(self.rect.top + offset)
    }
}

/// Copies a rectangle. The text holds each cell as it is shown, tab
/// separated, one line per row, as Excel puts it on the clipboard. Rows the
/// filter hides are not copied.
pub fn copy(book: &Book, sheet: usize, rect: Rect, cut: bool) -> Clip {
    let own = book.sheet(sheet).and_then(|s| s.cells.last_key_value());
    let filled = book.arrays_in(sheet, rect).map(|a| a.bottom).max();
    let last_row = own
        .map(|(p, _)| p.row)
        .max(filled)
        .unwrap_or(0)
        .max(rect.top);
    let rows: Vec<u32> = (rect.top..=rect.bottom.min(last_row))
        .filter(|row| !book.left_out_row(sheet, rect, *row))
        .collect();
    let all = rows.len() as u32 == rect.bottom.min(last_row) - rect.top + 1;
    let rows = Some(rows).filter(|r| !all && !r.is_empty());
    let offset = |row: u32| match &rows {
        Some(rows) => rows.binary_search(&row).ok().map(|i| i as u32),
        None => Some(row - rect.top),
    };
    // An array copied with its formula fills its cells again by itself; a
    // part of it without the formula is copied as values.
    let mut values: HashMap<CellRef, Cell> = HashMap::new();
    for at in book.filled_in(sheet, rect) {
        let formula = book.array_at(sheet, at).map(|(anchor, _)| anchor);
        if formula.is_some_and(|f| rect.contains(f) && offset(f.row).is_some()) {
            continue;
        }
        if let Some(c) = book.cell_shown(sheet, at) {
            values.insert(at, c.into_owned());
        }
    }
    let own = book.cells_in(sheet, rect);
    let own: Vec<_> = own.filter(|(p, _)| !values.contains_key(p)).collect();
    let own = own.into_iter().map(|(p, c)| (*p, c.clone()));
    let cells: Vec<(u32, u32, Cell)> = own
        .chain(values)
        .filter_map(|(p, c)| Some((offset(p.row)?, p.col - rect.left, c)))
        .collect();
    let notes = book.sheet(sheet).into_iter().flat_map(|s| &s.comments);
    let notes = notes
        .filter(|(at, _)| rect.contains(**at))
        .filter_map(|(at, n)| Some((offset(at.row)?, at.col - rect.left, n.clone())))
        .collect();
    let mut lines = Vec::new();
    // Only rows and columns up to the last cell with content are written.
    let filled = book.arrays_in(sheet, rect).collect::<Vec<_>>();
    let filled_rows = filled.iter().map(|a| match &rows {
        Some(rows) => rows.partition_point(|r| *r <= a.bottom) as u32,
        None => a.bottom - rect.top + 1,
    });
    let used_rows = cells.iter().map(|c| c.0 + 1).chain(filled_rows).max();
    let used_rows = used_rows.unwrap_or(1);
    let filled_cols = filled.iter().map(|a| a.right - rect.left + 1);
    let used_cols = cells.iter().map(|c| c.1 + 1).chain(filled_cols).max();
    let used_cols = used_cols.unwrap_or(1);
    for r in 0..used_rows.min(rect.rows()) {
        let mut row = Vec::new();
        for c in 0..used_cols.min(rect.cols()) {
            let at = CellRef {
                row: rows.as_ref().map_or(rect.top + r, |rows| rows[r as usize]),
                col: rect.left + c,
            };
            row.push(cell_text(book, sheet, at));
        }
        lines.push(row);
    }
    Clip {
        sheet,
        rect,
        cells,
        notes,
        text: to_tsv(&lines),
        cut,
        extras: Extras::of(book, sheet, rect, rows.as_deref()),
        rows,
        styles: Vec::new(),
        outside: false,
    }
}

/// A cell's text as it reads, without a width to fit.
pub(crate) fn cell_text(book: &Book, sheet: usize, at: CellRef) -> String {
    let shown = book.shown(sheet, at);
    let number = |n| general_number(n, 11).unwrap_or_else(|| number_to_text(n));
    match (shown.text, shown.general) {
        (Some(t), _) => t,
        (None, Some(n)) => number(n),
        // A date before 1900 fills its cell with #.
        (None, None) => match *book.value_at(sheet, at) {
            CellValue::Number(n) => number(n),
            _ => String::new(),
        },
    }
}

/// Rows of fields as tab-separated text with CRLF line ends. Fields with a
/// tab, line break or quote are quoted, with quotes doubled.
pub fn to_tsv(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for row in rows {
        for (i, field) in row.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            if field.contains(['\t', '\n', '\r', '"']) {
                out.push('"');
                out.push_str(&field.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
        out.push_str("\r\n");
    }
    out
}

/// Reads tab-separated text into rows of fields. A final line break does not
/// start another row.
pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut at_field_start = true;
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_field_start => {
                quoted = true;
                at_field_start = false;
                continue;
            }
            '\t' => {
                row.push(std::mem::take(&mut field));
                at_field_start = true;
                continue;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_field_start = true;
                continue;
            }
            c => field.push(c),
        }
        at_field_start = false;
    }
    if !field.is_empty() || !row.is_empty() || quoted {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Formula text moved by `rows` and `cols`, relative references following.
/// Text that does not parse is returned unchanged.
pub fn shift_formula(formula: &str, rows: i64, cols: i64) -> String {
    match parse(formula) {
        Ok(mut e) => {
            shift_relative(&mut e, rows, cols);
            e.to_formula()
        }
        Err(_) => formula.to_owned(),
    }
}

/// Where a paste lands: the copied block repeated over the selection when
/// the selection is a whole multiple of it, otherwise once at its corner.
pub fn paste_area(dest: Rect, rows: u32, cols: u32) -> Rect {
    let (rows, cols) = (rows.max(1), cols.max(1));
    let tiles = |len: u32, n: u32| {
        if len.is_multiple_of(n) && len > n {
            len / n
        } else {
            1
        }
    };
    let (tr, tc) = (tiles(dest.rows(), rows), tiles(dest.cols(), cols));
    let bottom = (u64::from(dest.top) + u64::from(rows * tr) - 1).min(u64::from(MAX_ROWS - 1));
    let right = (u64::from(dest.left) + u64::from(cols * tc) - 1).min(u64::from(MAX_COLS - 1));
    Rect {
        top: dest.top,
        left: dest.left,
        bottom: bottom as u32,
        right: right as u32,
    }
}

impl Book {
    /// Pastes copied cells at `dest`, as one undo step. Copied formulas
    /// shift by the distance moved; cut cells move with their formulas
    /// unchanged and the source is cleared. Returns the pasted area.
    pub fn paste_clip(&mut self, sheet: usize, clip: &Clip, dest: Rect) -> Result<Rect, BookError> {
        let rows = clip.height();
        let cols = clip.rect.cols();
        let dest = self.paste_target(sheet, clip, dest);
        let once = paste_area(Rect::cell(dest.top_left()), rows, cols);
        let tiled = paste_area(dest, rows, cols);
        let too_many = u64::from(tiled.rows() / rows)
            * u64::from(tiled.cols() / cols)
            * clip.cells.len() as u64
            > MAX_PASTE_CELLS;
        let area = if clip.cut || too_many { once } else { tiled };
        let mut cells = Vec::new();
        let mut ops: Vec<SheetOp> = clip.styles.iter().cloned().map(SheetOp::AddStyle).collect();
        if clip.cut {
            for (r, c, _) in &clip.cells {
                let at = CellRef {
                    row: clip.source_row(*r),
                    col: clip.rect.left + c,
                };
                if clip.sheet != sheet {
                    ops.push(SheetOp::clear_cell(clip.sheet, at));
                } else if !area.contains(at) {
                    cells.push((at, None));
                }
            }
        }
        // Every position of the block is written, so what was there and
        // was not copied over is cleared.
        cells.extend(self.cells_in(sheet, area).map(|(p, _)| (*p, None)));
        let mut row = area.top;
        while row <= area.bottom {
            let mut col = area.left;
            while col <= area.right {
                let dc = i64::from(col) - i64::from(clip.rect.left);
                for (r, c, cell) in &clip.cells {
                    let at = CellRef {
                        row: row + r,
                        col: col + c,
                    };
                    if !area.contains(at) {
                        continue;
                    }
                    let mut cell = cell.clone();
                    if !clip.cut
                        && let Some(f) = &cell.formula
                    {
                        let dr = i64::from(at.row) - i64::from(clip.source_row(*r));
                        cell.formula = Some(shift_formula(f, dr, dc));
                    }
                    cells.push((at, Some(cell)));
                }
                col = col.saturating_add(cols);
            }
            row = row.saturating_add(rows);
        }
        ops.extend(self.pasted_parts(sheet, clip, area, PasteSpecial::default())?);
        ops.extend(self.pasted_notes(sheet, clip, area));
        let label = if clip.cut { "Move" } else { "Paste" };
        self.put(label, sheet, cells, ops)?;
        Ok(area)
    }

    /// The operations that bring the notes of `clip` to `area`, in place of
    /// those there.
    pub(crate) fn pasted_notes(&self, sheet: usize, clip: &Clip, area: Rect) -> Vec<SheetOp> {
        let mut out = Vec::new();
        let Some(s) = self.sheet(sheet) else {
            return out;
        };
        let mut notes = s.comments.clone();
        if clip.cut {
            let here = clip.sheet == sheet;
            let there = (!here).then(|| self.sheet(clip.sheet)).flatten();
            let mut there = there.map(|s| s.comments.clone());
            let from = match &mut there {
                Some(there) => Some(there),
                None if here => Some(&mut notes),
                None => None,
            };
            if let Some(from) = from {
                let before = from.len();
                for (r, c, _) in &clip.notes {
                    from.remove(&CellRef {
                        row: clip.source_row(*r),
                        col: clip.rect.left + c,
                    });
                }
                if !here && from.len() != before {
                    let part = SheetPart::Comments(std::mem::take(from));
                    out.push(SheetOp::SetPart {
                        sheet: clip.sheet,
                        part,
                    });
                }
            }
        }
        notes.retain(|at, _| !area.contains(*at));
        for (r, c, note) in &clip.notes {
            for top in (area.top..=area.bottom).step_by(clip.height() as usize) {
                for left in (area.left..=area.right).step_by(clip.rect.cols() as usize) {
                    let at = CellRef {
                        row: top.saturating_add(*r),
                        col: left.saturating_add(*c),
                    };
                    if area.contains(at) {
                        notes.insert(at, note.clone());
                    }
                }
            }
        }
        if notes != s.comments {
            let part = SheetPart::Comments(notes);
            out.push(SheetOp::SetPart { sheet, part });
        }
        out
    }

    /// Pastes text from another program: tab-separated fields, each read
    /// as if typed. Returns the pasted area.
    pub fn paste_text(&mut self, sheet: usize, text: &str, dest: Rect) -> Result<Rect, BookError> {
        let rows = parse_tsv(text);
        let height = rows.len() as u32;
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u32;
        if height == 0 || width == 0 {
            return Ok(Rect::cell(dest.top_left()));
        }
        let area = paste_area(dest, height, width);
        let mut entries = Vec::new();
        for row in area.top..=area.bottom {
            for col in area.left..=area.right {
                let r = ((row - area.top) % height) as usize;
                let c = ((col - area.left) % width) as usize;
                let text = rows[r].get(c).cloned().unwrap_or_default();
                entries.push((CellRef { row, col }, text));
            }
        }
        self.enter_many(sheet, "Paste", &entries)?;
        Ok(area)
    }
}
