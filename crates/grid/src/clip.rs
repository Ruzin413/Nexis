//! Copy, cut and paste: tab-separated text for other programs, and cells
//! with formulas whose relative references shift, as in Excel.

use ed_formula::{number_to_text, parse, shift_relative};
use ed_model::sheet::{Cell, CellRef, CellValue};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS, SheetOp};

use crate::book::{Book, BookError};
use crate::format::general_number;
use crate::nav::Rect;

/// Most cells a tiled paste writes; beyond it the block is pasted once.
const MAX_PASTE_CELLS: u64 = 200_000;

/// Cells copied or cut inside the app.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub sheet: usize,
    pub rect: Rect,
    /// Cells by offset from the rectangle's top-left corner.
    pub cells: Vec<(u32, u32, Cell)>,
    /// What went on the system clipboard; a paste of other text is a paste
    /// from another program.
    pub text: String,
    pub cut: bool,
    /// The row each row of `cells` came from, when the filter left some out.
    rows: Option<Vec<u32>>,
}

impl Clip {
    /// How many rows a paste fills.
    fn height(&self) -> u32 {
        let shown = self.rows.as_ref().map(|r| r.len() as u32);
        shown.unwrap_or(self.rect.rows())
    }

    /// The row that row `offset` of `cells` came from.
    fn source_row(&self, offset: u32) -> u32 {
        let row = self.rows.as_ref().and_then(|r| r.get(offset as usize));
        row.copied().unwrap_or(self.rect.top + offset)
    }
}

/// Copies a rectangle. The text holds each cell as it is shown, tab
/// separated, one line per row, as Excel puts it on the clipboard. Rows the
/// filter hides are not copied.
pub fn copy(book: &Book, sheet: usize, rect: Rect, cut: bool) -> Clip {
    let last_row = book
        .sheet(sheet)
        .and_then(|s| s.cells.last_key_value())
        .map_or(rect.top, |(p, _)| p.row.max(rect.top));
    let rows: Vec<u32> = (rect.top..=rect.bottom.min(last_row))
        .filter(|row| !book.left_out_row(sheet, rect, *row))
        .collect();
    let all = rows.len() as u32 == rect.bottom.min(last_row) - rect.top + 1;
    let rows = Some(rows).filter(|r| !all && !r.is_empty());
    let offset = |row: u32| match &rows {
        Some(rows) => rows.binary_search(&row).ok().map(|i| i as u32),
        None => Some(row - rect.top),
    };
    let cells: Vec<(u32, u32, Cell)> = book
        .cells_in(sheet, rect)
        .filter_map(|(p, c)| Some((offset(p.row)?, p.col - rect.left, c.clone())))
        .collect();
    let mut lines = Vec::new();
    // Only rows and columns up to the last cell with content are written.
    let used_rows = cells.iter().map(|c| c.0 + 1).max().unwrap_or(1);
    let used_cols = cells.iter().map(|c| c.1 + 1).max().unwrap_or(1);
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
        text: to_tsv(&lines),
        cut,
        rows,
    }
}

/// A cell's text as it reads, without a width to fit.
pub(crate) fn cell_text(book: &Book, sheet: usize, at: CellRef) -> String {
    let shown = book.shown(sheet, at);
    match (shown.text, &book.cell(sheet, at).map(|c| &c.value)) {
        (Some(t), _) => t,
        (None, Some(CellValue::Number(n))) => {
            general_number(*n, 11).unwrap_or_else(|| number_to_text(*n))
        }
        _ => String::new(),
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
        let once = paste_area(Rect::cell(dest.top_left()), rows, cols);
        let tiled = paste_area(dest, rows, cols);
        let too_many = u64::from(tiled.rows() / rows)
            * u64::from(tiled.cols() / cols)
            * clip.cells.len() as u64
            > MAX_PASTE_CELLS;
        let area = if clip.cut || too_many { once } else { tiled };
        let mut ops = Vec::new();
        if clip.cut {
            for (r, c, _) in &clip.cells {
                let at = CellRef {
                    row: clip.source_row(*r),
                    col: clip.rect.left + c,
                };
                if clip.sheet != sheet || !area.contains(at) {
                    ops.push(SheetOp::clear_cell(clip.sheet, at));
                }
            }
        }
        // Every position of the block is written, so what was there and
        // was not copied over is cleared.
        ops.extend(
            self.cells_in(sheet, area)
                .map(|(p, _)| SheetOp::clear_cell(sheet, *p)),
        );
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
                    ops.push(SheetOp::set_cell(sheet, at, cell));
                }
                col = col.saturating_add(cols);
            }
            row = row.saturating_add(rows);
        }
        let label = if clip.cut { "Move" } else { "Paste" };
        self.apply(label, &ops)?;
        Ok(area)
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
