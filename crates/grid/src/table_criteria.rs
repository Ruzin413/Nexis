//! Advanced Filter: rows are chosen by conditions written in cells, in place
//! or as a copy somewhere else, and rows that repeat can be left out.
//!
//! A list filtered in place is remembered the way files do it, by hidden
//! names of its sheet. The names move with the cells.

use std::collections::HashSet;

use ed_formula::{Area, CellSource, Expr, column_name, parse, rows_that_meet};
use ed_model::sheet::{Cell, CellRef, CellValue, DefinedName, Lines, SheetPart, Workbook};
use ed_model::sheet_ops::{Axis, Formulas, SheetOp};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError, empty_cell};
use crate::charts::sheet_area;
use crate::filter::Records;
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::name_box::area_of;
use crate::nav::{Rect, has_content};
use crate::rules::Seen;
use crate::table_repeats::{Alike, mark};
use crate::view::{SheetView, short_message};

pub(crate) const LIST: &str = "_xlnm._FilterDatabase";
const CONDITIONS: &str = "_xlnm.Criteria";
/// Rows that repeat are left out as well.
const ONCE: &str = "_Nexis.FilterOnce";

/// Which rows of a list are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advanced {
    /// The list, its headings included.
    pub list: Rect,
    /// The sheet and the cells with the conditions, their headings included.
    pub conditions: Option<(usize, Rect)>,
    /// A row that repeats an earlier one is left out.
    pub once: bool,
}

fn rows_of(e: &Expr, sheet: usize) -> Option<Rect> {
    let Expr::Ref(r) = e else { return None };
    let area = r.area(sheet as u32, &|_| Some(sheet as u32))?;
    Some(area_of(area).1)
}

/// The list of a sheet that conditions in cells filter now.
pub(crate) fn list_in(wb: &Workbook, sheet: usize) -> Option<Rect> {
    let mut names = wb.names.iter();
    let name = names.find(|n| n.sheet == Some(sheet) && n.name == LIST)?;
    rows_of(&parse(&name.formula).ok()?, sheet)
}

/// Whether conditions in cells left `row` out. Asked of one row after the
/// other, so with the name as it was read before.
pub(crate) fn left_out(names: &dyn CellSource, wb: &Workbook, sheet: usize, row: u32) -> bool {
    let hidden = |s: &ed_model::sheet::Sheet| s.hidden_rows.contains(row);
    wb.sheets.get(sheet).is_some_and(hidden)
        && names
            .defined_name(Some(sheet as u32), LIST)
            .and_then(|e| rows_of(e, sheet))
            .is_some_and(|r| row > r.top && row <= r.bottom)
}

/// The names without those of an advanced filter on `sheet`.
/// The conditions are remembered for the next time.
pub(crate) fn without_list(names: &[DefinedName], sheet: usize) -> Vec<DefinedName> {
    let ours = |n: &&DefinedName| n.sheet == Some(sheet) && [LIST, ONCE].contains(&n.name.as_str());
    names.iter().filter(|n| !ours(n)).cloned().collect()
}

/// `hidden` with every row from `first` to `last` showing but for `out`.
fn with_rows(hidden: &Lines, first: u32, last: u32, out: impl Iterator<Item = u32>) -> Lines {
    let mut new = Lines::default();
    for r in hidden.runs().iter().take_while(|r| r.first < first) {
        new.push(r.first, r.last.min(first - 1), ());
    }
    out.for_each(|row| new.push(row, row, ()));
    for r in hidden.runs().iter().filter(|r| r.last > last) {
        new.push(r.first.max(last + 1), r.last, ());
    }
    new
}

impl Book {
    pub(crate) fn advanced_list(&self, sheet: usize) -> Option<Rect> {
        list_in(self.workbook(), sheet)
    }

    fn conditions_named(&self, sheet: usize) -> Option<(usize, Rect)> {
        let mut names = self.names().iter();
        let name = names.find(|n| n.sheet == Some(sheet) && n.name == CONDITIONS)?;
        self.cells_named(sheet, &name.formula)
    }

    /// The advanced filter a sheet has now.
    pub fn advanced(&self, sheet: usize) -> Option<Advanced> {
        let once = |n: &DefinedName| n.sheet == Some(sheet) && n.name == ONCE;
        Some(Advanced {
            list: self.advanced_list(sheet)?,
            conditions: self.conditions_named(sheet),
            once: self.names().iter().any(once),
        })
    }

    /// Whether the first row of `r` is blank.
    fn is_blank_row(&self, sheet: usize, r: Rect) -> bool {
        let first = Rect { bottom: r.top, ..r };
        self.is_blank(sheet, first)
    }

    /// `r` without the blank rows at its end.
    fn filled_part(&self, sheet: usize, r: Rect) -> Rect {
        let (rows, _) = self.extent(sheet);
        let mut bottom = r.bottom.min(rows.max(1) - 1).max(r.top);
        while bottom > r.top
            && self.is_blank(
                sheet,
                Rect {
                    top: bottom,
                    bottom,
                    ..r
                },
            )
        {
            bottom -= 1;
        }
        Rect { bottom, ..r }
    }

    /// The conditions that say something: the cells down to the last one with
    /// content. A blank row would let every row through.
    fn said(&self, conditions: Option<(usize, Rect)>) -> Option<(usize, Rect)> {
        let (sheet, r) = conditions?;
        let r = self.filled_part(sheet, r);
        (r.rows() > 1).then_some((sheet, r))
    }

    /// The rows of the list that are wanted, without the headings.
    pub fn rows_wanted(&self, sheet: usize, a: &Advanced) -> Result<Vec<u32>, BookError> {
        let list = self.filled_part(sheet, a.list);
        let area = |sheet: usize, r: Rect| Area {
            sheet: sheet as u32,
            first_row: r.top,
            first_col: r.left,
            last_row: r.bottom,
            last_col: r.right,
        };
        let mut rows: Vec<u32> = match self.said(a.conditions) {
            None => (list.top + 1..=list.bottom).collect(),
            Some((on, r)) => {
                let ctx = self.context(on, r.top_left());
                let found = rows_that_meet(area(sheet, list), area(on, r), &Seen::of(self), &ctx);
                let found = found.map_err(|_| {
                    BookError::Refused("These conditions cannot be read. Give headings and, below them, what to look for")
                })?;
                found.into_iter().map(|row| list.top + row).collect()
            }
        };
        if a.once {
            let alike = Alike {
                cols: (list.left..=list.right).collect(),
                spaces_too: false,
            };
            let mut seen = HashSet::new();
            rows.retain(|&row| mark(self, sheet, row, &alike).is_none_or(|m| seen.insert(m)));
        }
        Ok(rows)
    }

    /// A heading over a plain condition that the list does not have: no row
    /// can meet it, which is most often a slip.
    fn strange_heading(&self, sheet: usize, a: &Advanced) -> Option<String> {
        let (on, r) = self.said(a.conditions)?;
        let name = |sheet, row, col| crate::clip::cell_text(self, sheet, CellRef { row, col });
        let known: HashSet<String> = (a.list.left..=a.list.right)
            .map(|col| name(sheet, a.list.top, col).to_lowercase())
            .collect();
        let plain = |col| {
            let below = Rect {
                top: r.top + 1,
                left: col,
                right: col,
                ..r
            };
            let mut below = self.cells_in(on, below).filter(|(_, c)| has_content(c));
            below.any(|(_, c)| c.formula.is_none())
        };
        (r.left..=r.right)
            .filter(|col| plain(*col))
            .map(|col| name(on, r.top, col))
            .find(|t| !known.contains(&t.to_lowercase()))
    }

    fn names_for(&self, sheet: usize, a: &Advanced, in_place: bool) -> Vec<DefinedName> {
        let mut names = without_list(self.names(), sheet);
        names.retain(|n| n.sheet != Some(sheet) || n.name != CONDITIONS);
        let mut add = |name: &str, formula: String| {
            names.push(DefinedName {
                name: name.to_owned(),
                sheet: Some(sheet),
                formula,
                hidden: true,
            });
        };
        let area = |on: usize, r| self.sheet(on).map(|s| sheet_area(&s.name, r));
        if let Some(f) = area(sheet, a.list).filter(|_| in_place) {
            add(LIST, f);
        }
        if let Some(f) = self.said(a.conditions).and_then(|(on, r)| area(on, r)) {
            add(CONDITIONS, f);
        }
        if a.once && in_place {
            add(ONCE, "TRUE".into());
        }
        names
    }

    /// Hides the rows of the list that are not wanted, as one undo step.
    /// Filter buttons on the same rows go.
    pub fn filter_by_cells(
        &mut self,
        sheet: usize,
        a: &Advanced,
        label: &str,
    ) -> Result<(), BookError> {
        let a = Advanced {
            list: self.filled_part(sheet, a.list),
            ..*a
        };
        let list = a.list;
        if list.rows() < 2 {
            return Err(BookError::Refused("The list needs headings and rows below"));
        }
        let wanted = self.rows_wanted(sheet, &a)?;
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut hidden = s.hidden_rows.clone();
        // What was filtered before shows again.
        let old = self.advanced_list(sheet);
        let own = s.filter.as_ref().map(|f| Rect::from(f.range));
        let mut tables = s.tables.clone();
        let mut shown: Vec<Rect> = old.into_iter().chain(own).collect();
        for t in &mut tables {
            let r = Rect::from(t.range);
            if t.filter.is_some() && r.top <= list.bottom && list.top <= r.bottom {
                t.filter = None;
                shown.push(r);
            }
        }
        for r in shown {
            hidden.set(r.top, r.bottom, None);
        }
        let mut wanted = wanted.into_iter().peekable();
        let out = (list.top + 1..=list.bottom).filter(|row| wanted.next_if_eq(row).is_none());
        let hidden = with_rows(&hidden, list.top, list.bottom, out);
        let mut ops = Vec::new();
        if tables != s.tables {
            ops.push(SheetOp::ChangeTables {
                sheet,
                tables,
                formulas: Formulas::default(),
            });
        }
        for part in [SheetPart::Filter(None), SheetPart::HiddenRows(hidden)] {
            if s.part(part.kind()) != part {
                ops.push(SheetOp::SetPart { sheet, part });
            }
        }
        ops.push(SheetOp::SetNames(self.names_for(sheet, &a, true)));
        Ok(self.apply(label, &ops)?)
    }

    /// The headings a copy gets: those that stand at the target already, or
    /// all. With each goes its column in the list.
    fn columns_wanted(
        &self,
        sheet: usize,
        list: Rect,
        to: (usize, Rect),
    ) -> Result<Vec<u32>, String> {
        let (on, to) = to;
        let name = |sheet, row, col| crate::clip::cell_text(self, sheet, CellRef { row, col });
        let mut asked: Vec<String> = (to.left..=to.right.min(to.left + list.cols().max(1000)))
            .map(|col| name(on, to.top, col))
            .collect();
        while asked.last().is_some_and(String::is_empty) {
            asked.pop();
        }
        if asked.is_empty() {
            return Ok((list.left..=list.right).collect());
        }
        if to.is_cell() {
            // One cell with a heading: those beside it count as well.
            let more = (to.left + 1..).map(|col| name(on, to.top, col));
            asked.extend(more.take_while(|t| !t.is_empty()).take(1000));
        }
        let place = |t: String| {
            let mut cols = list.left..=list.right;
            let same = |col: &u32| name(sheet, list.top, *col).to_lowercase() == t.to_lowercase();
            cols.find(same)
                .ok_or_else(|| format!("The list has no column “{t}”"))
        };
        asked.into_iter().map(place).collect()
    }

    /// The cells below the headings of an earlier copy, down to a blank row.
    /// Without headings there is none, and what stands there stays.
    fn old_copy(&self, sheet: usize, heads: Rect) -> Rect {
        let last = self.extent(sheet).0;
        let mut r = heads;
        if self.is_blank(sheet, heads) {
            return r;
        }
        while r.bottom + 1 < last {
            let row = r.bottom + 1;
            let line = Rect {
                top: row,
                bottom: row,
                ..heads
            };
            if self.is_blank(sheet, line) {
                break;
            }
            r.bottom = row;
        }
        r
    }

    /// Copies the wanted rows, values and formats, to `to`: a cell, or
    /// headings that say which columns. Returns the cells of the copy.
    pub fn copy_by_cells(
        &mut self,
        sheet: usize,
        a: &Advanced,
        to: (usize, Rect),
    ) -> Result<(usize, Rect), String> {
        let short = |e: BookError| short_message(&e);
        let list = self.filled_part(sheet, a.list);
        let cols = self.columns_wanted(sheet, list, to)?;
        // The columns that are copied say whether rows repeat.
        let mut rows = self
            .rows_wanted(sheet, &Advanced { once: false, ..*a })
            .map_err(short)?;
        if a.once {
            let alike = Alike {
                cols: cols.clone(),
                spaces_too: false,
            };
            let mut seen = HashSet::new();
            rows.retain(|&row| mark(self, sheet, row, &alike).is_none_or(|m| seen.insert(m)));
        }
        let (on, at) = (to.0, to.1.top_left());
        let end = CellRef {
            row: at.row + rows.len() as u32,
            col: at.col + cols.len() as u32 - 1,
        };
        if end.row >= Axis::Rows.limit() || end.col >= Axis::Cols.limit() {
            return Err("The copy does not fit there. Choose a cell further up or left".into());
        }
        let area = Rect::spanning(at, end);
        let heads = Rect {
            bottom: area.top,
            ..area
        };
        let old = self.old_copy(on, heads);
        let covered = Rect {
            bottom: area.bottom.max(old.bottom),
            ..area
        };
        let over =
            |r: Option<(usize, Rect)>| r.is_some_and(|(s, r)| s == on && r.intersects(&covered));
        if over(Some((sheet, list))) {
            return Err("The copy would cover the list. Choose another place".into());
        }
        if over(self.said(a.conditions)) {
            return Err("The copy would cover the conditions. Choose another place".into());
        }
        let wb = self.workbook();
        let mut cells: Vec<(CellRef, Option<Cell>)> = Vec::new();
        for (p, c) in self.cells_in(on, covered) {
            if p.row > area.bottom && has_content(c) {
                cells.push((*p, empty_cell(wb, on, *p, c.style)));
            }
        }
        for (row, from) in (area.top..).zip(std::iter::once(&list.top).chain(&rows)) {
            for (col, source) in (area.left..).zip(&cols) {
                let place = CellRef { row, col };
                let source = CellRef {
                    row: *from,
                    col: *source,
                };
                let shown = self.cell_shown(sheet, source);
                let new = shown.map(|c| Cell {
                    value: c.value.clone(),
                    style: c.style,
                    ..Cell::default()
                });
                let there = self.sheet(on).and_then(|s| s.cells.get(&place));
                if new.is_some() || there.is_some() {
                    cells.push((place, new));
                }
            }
        }
        let names = self.names_kept(sheet, a);
        self.put("Advanced filter", on, cells, vec![SheetOp::SetNames(names)])
            .map_err(short)?;
        Ok((on, area))
    }

    /// The names after a copy: a filter in place stays as it is, and the
    /// conditions are remembered for the next time.
    fn names_kept(&self, sheet: usize, a: &Advanced) -> Vec<DefinedName> {
        match self.advanced_list(sheet) {
            Some(_) => self.names().to_vec(),
            None => self.names_for(sheet, a, false),
        }
    }

    /// How many rows an advanced filter shows, of how many there are.
    pub(crate) fn advanced_records(&self, sheet: usize) -> Option<Records> {
        let list = self.advanced_list(sheet)?;
        self.records_in(sheet, list)
    }
}

const FROM: usize = 0;
const WHERE: usize = 1;
const HOW: usize = 2;
const TO: usize = 3;
const EACH_ONCE: usize = 4;

/// The button that makes cells for conditions.
const PLACE: usize = 0;

struct Form {
    /// What it will do, in words.
    says: Vec<String>,
}

fn read(
    view: &SheetView,
    controls: &[Control],
    cx: &gpui::App,
) -> Result<(usize, Advanced), String> {
    let cells = |i| view.book.cells_named(view.sheet, &text(controls, i, cx));
    let (sheet, list) = cells(FROM).ok_or("Enter the cells of the list, headings included")?;
    let list = view.book.filled_part(sheet, list);
    if list.rows() < 2 {
        return Err("The list needs headings and rows below".into());
    }
    let conditions = match text(controls, WHERE, cx).trim().is_empty() {
        true => None,
        false => Some(cells(WHERE).ok_or("Enter the cells with the conditions")?),
    };
    let a = Advanced {
        list,
        conditions,
        once: checked(controls, EACH_ONCE),
    };
    Ok((sheet, a))
}

impl Form {
    fn look(&mut self, view: &SheetView, controls: &[Control], cx: &gpui::App) {
        let book = &view.book;
        self.says.clear();
        let (sheet, a) = match read(view, controls, cx) {
            Ok(read) => read,
            Err(e) => return self.says.push(e),
        };
        let found = match book.rows_wanted(sheet, &a) {
            Ok(rows) => rows.len(),
            Err(e) => return self.says.push(short_message(&e)),
        };
        let all = a.list.rows() - 1;
        self.says.push(format!("{found} of {all} rows fit."));
        if a.conditions.is_none() && !a.once {
            self.says
                .push("Without conditions every row is taken.".into());
        }
        if chosen(controls, HOW) == 1
            && let Some((on, to)) = book.cells_named(view.sheet, &text(controls, TO, cx))
        {
            let wide = to.cols().max(a.list.cols());
            let area = Rect {
                bottom: to.top.saturating_add(found as u32),
                right: to.left.saturating_add(wide - 1),
                ..to
            };
            if !book.is_blank(on, area) {
                self.says
                    .push("Cells with content will be replaced.".into());
            }
        }
        if let Some(name) = book.strange_heading(sheet, &a) {
            self.says.push(match name.is_empty() {
                true => "A condition has no heading above it.".into(),
                false => format!("The list has no column “{name}”."),
            });
        }
    }
}

impl Dialog for Form {
    fn title(&self) -> SharedString {
        "Advanced filter".into()
    }

    fn confirm(&self) -> &'static str {
        "Filter"
    }

    fn beside(&self) -> bool {
        true
    }

    fn ranges(&self) -> &'static [usize] {
        &[FROM, WHERE, TO]
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut place = Row::new("Conditions", [WHERE]);
        place.buttons.push(("Make a place", PLACE));
        let mut rows = vec![Row::new("List", [FROM]), place, Row::new("Result", [HOW])];
        if chosen(controls, HOW) == 1 {
            rows.push(Row::new("Copy to", [TO]));
        }
        rows.push(Row::new("Each row only once", [EACH_ONCE]));
        rows.extend(self.says.iter().map(|t| Row::new(t.clone(), [])));
        rows
    }

    fn preview(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        cx: &mut Context<SheetView>,
    ) {
        self.look(view, controls, cx);
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        controls: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let list = view
            .book
            .cells_named(view.sheet, &text(controls, FROM, cx))
            .filter(|(sheet, _)| *sheet == view.sheet);
        let Some((sheet, list)) = list else {
            self.says = vec!["Enter the cells of the list first".into()];
            return false;
        };
        match view.book.place_for_conditions(sheet, list) {
            Ok(place) => {
                view.sel.select_rect(Rect::cell(CellRef {
                    row: place.top + 1,
                    col: place.left,
                }));
                view.after_book_change(cx);
                view.say_done(
                    "Write what to look for below the headings, such as >100, then choose Advanced again",
                );
                true
            }
            Err(e) => {
                self.says = vec![short_message(&e)];
                false
            }
        }
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let (sheet, a) = read(view, controls, cx)?;
        if chosen(controls, HOW) == 0 {
            view.book
                .filter_by_cells(sheet, &a, "Advanced filter")
                .map_err(|e| short_message(&e))?;
        } else {
            let to = view.book.cells_named(view.sheet, &text(controls, TO, cx));
            let to = to.ok_or("Enter the cell where the copy starts")?;
            let (on, area) = view.book.copy_by_cells(sheet, &a, to)?;
            if on == view.sheet {
                view.sel.select_rect(area);
            }
            let count = area.rows() - 1;
            view.say_done(match count {
                1 => "1 row copied".to_owned(),
                n => format!("{n} rows copied"),
            });
        }
        view.after_book_change(cx);
        Ok(())
    }
}

impl Book {
    /// Puts the headings of the list above it once more, with two rows below
    /// for conditions and a blank one, making room where cells are in use.
    fn place_for_conditions(&mut self, sheet: usize, list: Rect) -> Result<Rect, BookError> {
        const ROWS: u32 = 4;
        let above = |top: u32| Rect {
            top,
            bottom: top + ROWS - 1,
            ..list
        };
        let free = list.top.checked_sub(ROWS).map(above);
        // The row before has to be blank too, or both would be one list.
        let free = free.filter(|r| {
            let more = Rect {
                top: r.top.saturating_sub(1),
                ..*r
            };
            self.is_blank(sheet, more)
        });
        let before = self.steps();
        let (place, list) = match free {
            Some(r) => (r, list),
            None => {
                self.insert(sheet, Axis::Rows, list.top, ROWS)?;
                let moved = Rect {
                    top: list.top + ROWS,
                    bottom: list.bottom + ROWS,
                    ..list
                };
                (above(list.top), moved)
            }
        };
        let mut cells = Vec::new();
        for col in list.left..=list.right {
            let source = CellRef { row: list.top, col };
            let head = self.cell_shown(sheet, source).map(|c| Cell {
                value: match &c.value {
                    CellValue::Empty => CellValue::Text(format!("Column {}", column_name(col))),
                    v => v.clone(),
                },
                style: c.style,
                ..Cell::default()
            });
            cells.push((
                CellRef {
                    row: place.top,
                    col,
                },
                head,
            ));
        }
        let place = Rect {
            bottom: place.top + 2,
            ..place
        };
        let mut names = self.names().to_vec();
        names.retain(|n| n.sheet != Some(sheet) || n.name != CONDITIONS);
        if let Some(s) = self.sheet(sheet) {
            names.push(DefinedName {
                name: CONDITIONS.into(),
                sheet: Some(sheet),
                formula: sheet_area(&s.name, place),
                hidden: true,
            });
        }
        let done = self.put(
            "Place for conditions",
            sheet,
            cells,
            vec![SheetOp::SetNames(names)],
        );
        self.join_steps(before, "Place for conditions");
        done?;
        Ok(place)
    }
}

impl Book {
    /// The part of `list` below its conditions: a cell in the empty row
    /// between them makes one block of both. The gap is at `row`, or below
    /// the row `above` where the conditions end.
    pub fn below_gap(&self, sheet: usize, list: Rect, row: u32, above: Option<u32>) -> Rect {
        let line = |top| Rect { top, ..list };
        let inside = |row: &u32| (list.top..list.bottom).contains(row);
        let ends = above.filter(inside).map(|row| row + 1);
        let gap = ends.or(Some(row).filter(inside));
        let Some(gap) = gap.filter(|&row| self.is_blank_row(sheet, line(row))) else {
            return list;
        };
        let mut rows = gap..list.bottom;
        match rows.find(|&row| !self.is_blank_row(sheet, line(row))) {
            Some(top) => line(top),
            None => list,
        }
    }

    /// Cells above a list that look like conditions for it: an empty row
    /// between them, and every heading is one of the list.
    pub fn conditions_guess(&self, sheet: usize, list: Rect) -> Option<Rect> {
        let last = CellRef {
            row: list.top.checked_sub(2)?,
            col: list.left,
        };
        let gap = Rect {
            top: list.top - 1,
            ..list
        };
        if !self.is_blank_row(sheet, gap) {
            return None;
        }
        let r = self.region(sheet, last);
        let heading = |row, col| match &*self.value_at(sheet, CellRef { row, col }) {
            CellValue::Text(t) => Some(t.trim().to_lowercase()).filter(|t| !t.is_empty()),
            _ => None,
        };
        let names: std::collections::HashSet<String> = (list.left..=list.right)
            .filter_map(|col| heading(list.top, col))
            .collect();
        let mut all = r.left..=r.right;
        let fits = all.all(|col| heading(r.top, col).is_some_and(|t| names.contains(&t)));
        // Another list with the same headings has no gaps, or is long.
        let short = r.rows() < list.rows() || r.rows() <= 3;
        (r.rows() > 1 && r.bottom == last.row && fits && short).then_some(r)
    }
}

impl SheetView {
    /// Opens the dialog that filters by conditions in cells.
    pub fn open_advanced_filter(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let sheet = self.sheet;
        let now = self.book.advanced(sheet);
        let around = || {
            let at = self.sel.active;
            if let Some(t) = self.book.table_of(sheet, at) {
                return Rect::from(t.filter_range());
            }
            let kept = self.book.conditions_named(sheet);
            let kept = kept.filter(|(s, _)| *s == sheet).map(|(_, r)| r);
            let place = kept.filter(|r| r.contains(at));
            // From the conditions themselves the list is what is below.
            let from = match place {
                Some(r) => {
                    let below = CellRef {
                        row: r.bottom + 2,
                        col: r.left,
                    };
                    Rect::cell(below)
                }
                None => self.rect(),
            };
            let list = self.book.table_at(sheet, from).0;
            let above = kept.map(|r| r.bottom);
            self.book.below_gap(sheet, list, at.row, above)
        };
        let list = now.map_or_else(around, |a| a.list);
        if list.rows() < 2 {
            self.message = Some("Select a cell in a list with headings first".into());
            return self.done(cx);
        }
        let known = self.book.conditions_named(sheet);
        let known = known.or_else(|| Some((sheet, self.book.conditions_guess(sheet, list)?)));
        let conditions = known.map(|(on, r)| {
            let name = r.name();
            match self.book.sheet(on).filter(|_| on != sheet) {
                Some(s) => sheet_area(&s.name, r),
                None => name,
            }
        });
        let controls = vec![
            self.new_field(&list.name(), "A1:D20", cx),
            self.new_field(&conditions.unwrap_or_default(), "cells with headings", cx),
            choice(&["Hide the other rows", "Copy to another place"], 0),
            self.new_field("", "F1", cx),
            Control::Check(now.is_some_and(|a| a.once)),
        ];
        let mut form = Form { says: Vec::new() };
        form.look(self, &controls, cx);
        self.open_form(form, controls, cx);
    }
}
