//! Tables: inserting them, adding and deleting rows and columns with merged
//! cells kept right, moving between cells, and resizing.

use ed_model::doc::Emu;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::{
    Shape, ShapeId, ShapeKind, SlideCell, SlideError, SlidePara, SlideRow, SlideTable, TextBody,
    TextLoc, Transform,
};
use ed_text::Shaper;

use crate::editor::{SlideEditor, View};
use crate::scene::MEDIUM_STYLE_2;
use crate::table_look::owner;

/// PowerPoint's height of a new row: 0.41 inches.
const ROW_HEIGHT: Emu = 370_840;
pub(crate) const MIN_COLUMN: Emu = 91_440;
/// Most rows and columns the Insert button makes, as in PowerPoint.
pub const MAX_SIDE: usize = 75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableEdit {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    DeleteTable,
    /// The first row stands out.
    HeaderRow,
    BandedRows,
}

/// A cell like `c`, without its text.
fn emptied(c: &SlideCell) -> SlideCell {
    let first = c.text.paragraphs.first();
    SlideCell {
        text: TextBody {
            paragraphs: vec![SlidePara {
                text: Default::default(),
                format: first.map(|p| p.format.clone()).unwrap_or_default(),
                end: first.map(|p| p.end.clone()).unwrap_or_default(),
            }],
            ..c.text.clone()
        },
        grid_span: 1,
        row_span: 1,
        h_merge: false,
        v_merge: false,
        fill: c.fill.clone(),
        lines: c.lines.clone(),
        origin: c.origin.clone(),
    }
}

/// Adds a row so that it is row `at`, looking like row `like`.
pub fn insert_row(t: &mut SlideTable, at: usize, like: usize) {
    let mut row = SlideRow {
        height: t.rows[like].height,
        cells: t.rows[like].cells.iter().map(emptied).collect(),
    };
    if at < t.rows.len() {
        for c in 0..t.columns.len() {
            let below = &t.rows[at].cells[c];
            if !below.v_merge {
                continue;
            }
            // Inside a cell merged downwards, which grows.
            row.cells[c] = SlideCell {
                grid_span: below.grid_span,
                h_merge: below.h_merge,
                v_merge: true,
                ..emptied(below)
            };
            if let Some(top) = (0..at).rev().find(|r| !t.rows[*r].cells[c].v_merge) {
                t.rows[top].cells[c].row_span += 1;
            }
        }
    }
    t.rows.insert(at, row);
}

/// Adds a column so that it is column `at`, looking like column `like`.
pub fn insert_column(t: &mut SlideTable, at: usize, like: usize) {
    for row in &mut t.rows {
        let mut cell = emptied(&row.cells[like]);
        if let Some(right) = row.cells.get(at).filter(|c| c.h_merge) {
            cell.row_span = right.row_span;
            cell.v_merge = right.v_merge;
            cell.h_merge = true;
            if let Some(left) = (0..at).rev().find(|c| !row.cells[*c].h_merge) {
                row.cells[left].grid_span += 1;
            }
        }
        row.cells.insert(at, cell);
    }
    t.columns.insert(at, t.columns[like]);
}

/// Removes a row. A cell merged downwards from it moves into the next row.
pub fn delete_row(t: &mut SlideTable, at: usize) {
    for c in 0..t.columns.len() {
        let cell = t.rows[at].cells[c].clone();
        if cell.v_merge {
            if let Some(top) = (0..at).rev().find(|r| !t.rows[*r].cells[c].v_merge) {
                let span = &mut t.rows[top].cells[c].row_span;
                *span = (*span - 1).max(1);
            }
        } else if cell.row_span > 1 && at + 1 < t.rows.len() {
            t.rows[at + 1].cells[c] = SlideCell {
                row_span: cell.row_span - 1,
                ..cell
            };
        }
    }
    t.rows.remove(at);
}

/// Removes a column. A cell merged to the right from it moves along.
pub fn delete_column(t: &mut SlideTable, at: usize) {
    for row in &mut t.rows {
        let cell = row.cells[at].clone();
        if cell.h_merge {
            if let Some(left) = (0..at).rev().find(|c| !row.cells[*c].h_merge) {
                let span = &mut row.cells[left].grid_span;
                *span = (*span - 1).max(1);
            }
        } else if cell.grid_span > 1 && at + 1 < row.cells.len() {
            row.cells[at + 1] = SlideCell {
                grid_span: cell.grid_span - 1,
                ..cell
            };
        }
        row.cells.remove(at);
    }
    t.columns.remove(at);
}

/// Makes a table `width` by `height`, its columns and rows in proportion.
pub fn resized(t: &SlideTable, width: Emu, height: Emu) -> SlideTable {
    let mut t = t.clone();
    let (w, h): (Emu, Emu) = (
        t.columns.iter().sum(),
        t.rows.iter().map(|r| r.height).sum(),
    );
    let scale = |v: Emu, to: Emu, from: Emu| (v as f64 * to as f64 / from.max(1) as f64) as Emu;
    for c in &mut t.columns {
        *c = scale(*c, width, w).max(MIN_COLUMN);
    }
    for r in &mut t.rows {
        r.height = scale(r.height, height, h).max(0);
    }
    t
}

pub(crate) fn toggle(options: &mut Vec<String>, name: &str) {
    match options.iter().position(|o| o == name) {
        Some(i) => {
            options.remove(i);
        }
        None => options.push(name.to_string()),
    }
}

/// Operations giving a table another grid and the box that fits it.
pub(crate) fn table_ops(
    slide: ed_model::slides::SlideId,
    shape: ShapeId,
    at: Transform,
    table: SlideTable,
) -> Vec<SlideOp> {
    let transform = Some(Transform {
        width: table.columns.iter().sum(),
        height: table.rows.iter().map(|r| r.height).sum(),
        ..at
    });
    vec![
        SlideOp::SetTable {
            slide,
            shape,
            table: Box::new(table),
        },
        SlideOp::SetTransform {
            slide,
            shape,
            transform,
        },
    ]
}

impl<S: Shaper> SlideEditor<S> {
    /// A new table in the middle of the slide, ready to type in its first
    /// cell. It takes the place of an empty content placeholder.
    pub fn insert_table(&mut self, rows: usize, columns: usize) -> Result<ShapeId, SlideError> {
        let Some(slide) = self.deck.view.slide else {
            return Err(SlideError::NoSlide(ed_model::slides::SlideId(0)));
        };
        let (rows, columns) = (rows.clamp(1, MAX_SIDE), columns.clamp(1, MAX_SIDE));
        let size = self.deck.pres.size;
        let empty = self.empty_body();
        let place = empty.and_then(|id| self.deck.pres.shape_transform(slide, id));
        let (x, y, width) = match place {
            Some(t) => (t.x, t.y, t.width),
            None => {
                let w = size.width * 2 / 3;
                let h = ROW_HEIGHT * rows as Emu;
                ((size.width - w) / 2, ((size.height - h) / 2).max(0), w)
            }
        };
        let column = width / columns as Emu;
        let table = SlideTable {
            columns: vec![column; columns],
            rows: (0..rows)
                .map(|_| SlideRow {
                    height: ROW_HEIGHT,
                    cells: vec![SlideCell::new(""); columns],
                })
                .collect(),
            style: Some(MEDIUM_STYLE_2.into()),
            options: vec!["firstRow".into(), "bandRow".into()],
        };
        let id = self.deck.pres.new_shape_id();
        let name = format!("Table {}", id.0);
        let mut shape = Shape::new(id, &name, ShapeKind::Table(table));
        let (w, h) = (column * columns as Emu, ROW_HEIGHT * rows as Emu);
        shape.transform = Some(Transform::new(x, y, w, h));
        let mut index = self.deck.pres.slide(slide).map_or(0, |s| s.shapes.len());
        let mut ops = Vec::new();
        if let Some(old) = empty {
            ops.push(SlideOp::DeleteShape { slide, shape: old });
            index -= 1;
        }
        ops.push(SlideOp::InsertShape {
            slide,
            index,
            shape: Box::new(shape),
        });
        self.history.end_merge();
        let at = TextLoc::cell(slide, id, 0, 0).at(0, 0);
        self.edit("Insert table", None, ops, move |_, v| View {
            shapes: vec![id],
            text: Some((at, at)),
            ..v.clone()
        })?;
        self.reset_typing();
        Ok(id)
    }

    /// The slide's empty content placeholder: the selected one, else the
    /// first.
    pub(crate) fn empty_body(&self) -> Option<ShapeId> {
        use ed_model::slides::PlaceholderKind as K;
        let slide = self.deck.pres.slide(self.deck.view.slide?)?;
        let free = |s: &&Shape| {
            let kind = s.placeholder.as_ref().map(|p| &p.kind);
            matches!(
                kind,
                Some(K::Object | K::Body | K::Table | K::Chart | K::Picture)
            ) && s.text().is_none_or(|t| t.to_plain().is_empty())
        };
        let selected = self.deck.view.shapes.iter();
        selected
            .filter_map(|id| slide.shape(*id))
            .chain(&slide.shapes)
            .find(free)
            .map(|s| s.id)
    }

    /// The table being edited or selected, and the cell the caret is in.
    pub fn current_table(&self) -> Option<(ShapeId, Option<(usize, usize)>)> {
        let slide = self.deck.view.slide?;
        let id = match self.deck.view.text {
            Some((a, _)) => a.loc.shape,
            None => *self.deck.view.shapes.first()?,
        };
        self.deck.pres.shape(slide, id)?.table()?;
        Some((id, self.editing_text().and_then(|l| l.cell)))
    }

    /// Changes the current table's rows or columns, at the caret or else at
    /// the table's end. The caret goes to the new row or column.
    pub fn edit_table(&mut self, what: TableEdit) -> Result<(), SlideError> {
        let (Some(slide), Some((id, cell))) = (self.deck.view.slide, self.current_table()) else {
            return Ok(());
        };
        let Some(shape) = self.deck.pres.shape(slide, id) else {
            return Ok(());
        };
        let (Some(mut t), Some(place)) = (
            shape.table().cloned(),
            self.deck.pres.shape_transform(slide, id),
        ) else {
            return Ok(());
        };
        let (rows, columns) = (t.rows.len(), t.columns.len());
        // Several cells selected: as many rows or columns as they cover.
        let several = self.cell_selection().is_some();
        let end = (rows - 1, columns - 1);
        let (first, last) = match self.target_cells() {
            Some(a) if several || cell.is_some() => ((a.top, a.left), (a.bottom, a.right)),
            _ => (end, end),
        };
        let (r, c) = first;
        let down = if several { last.0 - r + 1 } else { 1 };
        let across = if several { last.1 - c + 1 } else { 1 };
        let (label, to) = match what {
            TableEdit::RowAbove => {
                (0..down).for_each(|_| insert_row(&mut t, r, r));
                ("Insert row", (r, c))
            }
            TableEdit::RowBelow => {
                let at = last.0 + 1;
                (0..down).for_each(|_| insert_row(&mut t, at, at - 1));
                ("Insert row", (at, c))
            }
            TableEdit::ColumnLeft => {
                (0..across).for_each(|_| insert_column(&mut t, c, c));
                ("Insert column", (r, c))
            }
            TableEdit::ColumnRight => {
                let at = last.1 + 1;
                (0..across).for_each(|_| insert_column(&mut t, at, at - 1));
                ("Insert column", (r, at))
            }
            TableEdit::DeleteRow if rows > down => {
                (0..down).for_each(|_| delete_row(&mut t, r));
                ("Delete row", (r.min(rows - down - 1), c))
            }
            TableEdit::DeleteColumn if columns > across => {
                (0..across).for_each(|_| delete_column(&mut t, c));
                ("Delete column", (r, c.min(columns - across - 1)))
            }
            TableEdit::DeleteRow | TableEdit::DeleteColumn | TableEdit::DeleteTable => {
                self.select_shapes(vec![id]);
                return self.delete_shapes();
            }
            TableEdit::HeaderRow => {
                toggle(&mut t.options, "firstRow");
                ("Header row", (r, c))
            }
            TableEdit::BandedRows => {
                toggle(&mut t.options, "bandRow");
                ("Banded rows", (r, c))
            }
        };
        let to = owner(&t, to);
        let ops = table_ops(slide, id, place, t);
        self.history.end_merge();
        let at = TextLoc::cell(slide, id, to.0, to.1).at(0, 0);
        self.edit(label, None, ops, move |_, v| View {
            shapes: vec![id],
            text: (several || v.text.is_some()).then_some((at, at)),
            cells: None,
            ..v.clone()
        })?;
        self.reset_typing();
        Ok(())
    }

    /// Tab in a table: the next cell with its text selected, or a new row
    /// after the last. Shift+Tab goes back.
    pub(crate) fn next_cell(&mut self, back: bool) -> Result<(), SlideError> {
        let Some((loc, (r, c))) = self.editing_text().and_then(|l| Some((l, l.cell?))) else {
            return Ok(());
        };
        let Some(t) = self
            .deck
            .pres
            .shape(loc.slide, loc.shape)
            .and_then(Shape::table)
        else {
            return Ok(());
        };
        let n = t.columns.len();
        let free = |i: &usize| {
            t.cell(i / n, i % n)
                .is_some_and(|c| !c.h_merge && !c.v_merge)
        };
        let here = r * n + c;
        let next = if back {
            (0..here).rev().find(free)
        } else {
            (here + 1..t.rows.len() * n).find(free)
        };
        match next {
            Some(i) => {
                self.edit_text_at(TextLoc::cell(loc.slide, loc.shape, i / n, i % n).at(0, 0));
                self.select_all_text();
                Ok(())
            }
            None if back => Ok(()),
            None => {
                self.edit_table(TableEdit::RowBelow)?;
                let last = self.editing_text().and_then(|l| l.cell).map_or(0, |c| c.0);
                self.edit_text_at(TextLoc::cell(loc.slide, loc.shape, last, 0).at(0, 0));
                Ok(())
            }
        }
    }

    /// The cell above or below the caret's, or left or right of it.
    pub(crate) fn neighbour_cell(&self, down: isize, right: isize) -> Option<TextLoc> {
        let loc = self.editing_text()?;
        let (r, c) = loc.cell?;
        let t = self.deck.pres.shape(loc.slide, loc.shape)?.table()?;
        let here = t.cell(r, c)?;
        let step = |at: usize, by: isize, span: u32| match by {
            1 => Some(at + span as usize),
            -1 => at.checked_sub(1),
            _ => Some(at),
        };
        let to = (
            step(r, down, here.row_span)?,
            step(c, right, here.grid_span)?,
        );
        t.cell(to.0, to.1)?;
        let to = owner(t, to);
        Some(TextLoc::cell(loc.slide, loc.shape, to.0, to.1))
    }
}
