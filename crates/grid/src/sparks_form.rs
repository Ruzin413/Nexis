//! The dialogs of sparklines, and what the ribbon asks of the view.

use ed_model::sheet::{CellRef, SparkBlanks, SparkEnd, SparkGroup, SparkKind};
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::form::{Control, Dialog, Row, checked, choice, chosen, text};
use crate::nav::{Rect, has_content};
use crate::sparks::spark_area;
use crate::view::{SheetView, short_message};

/// The cells typed for the values, and for the sparklines.
fn cells(view: &SheetView, typed: &str, what: &str) -> Result<(usize, Rect), String> {
    let found = view.book().cells_named(view.sheet_index(), typed);
    found.ok_or_else(|| format!("Type the cells {what}, such as B2:G9, or select them."))
}

struct NewSparks(SparkKind);

const VALUES: &str = "with the values";
const PLACES: &str = "for the sparklines";

impl Dialog for NewSparks {
    fn title(&self) -> SharedString {
        match self.0 {
            SparkKind::Line => "Line sparklines",
            SparkKind::Column => "Column sparklines",
            SparkKind::WinLoss => "Win and loss sparklines",
        }
        .into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Cells with the values", [0]),
            Row::new("Cells for the sparklines", [1]),
        ]
    }

    fn ranges(&self) -> &'static [usize] {
        &[0, 1]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let source = cells(view, &text(controls, 0, cx), VALUES)?;
        let (sheet, to) = cells(view, &text(controls, 1, cx), PLACES)?;
        if sheet != view.sheet_index() {
            return Err("The sparklines go on this sheet; the values can be on another.".into());
        }
        let kind = self.0;
        let done = view.update_book(cx, |book| book.add_sparks(sheet, kind, source, to));
        done.map_err(|e| short_message(&e))?;
        view.go_to(sheet, to, cx);
        Ok(())
    }
}

struct SparkData {
    at: CellRef,
    group: usize,
    /// The cells of the whole group can be told.
    whole: bool,
}

impl Dialog for SparkData {
    fn title(&self) -> SharedString {
        "Edit sparklines".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.whole {
            rows.push(Row::new("Change", [0]));
        }
        match chosen(controls, 0) {
            0 if self.whole => {
                rows.push(Row::new("Cells with the values", [1]));
                rows.push(Row::new("Cells for the sparklines", [2]));
            }
            _ => rows.push(Row::new("Cells with the values", [3])),
        }
        rows
    }

    fn ranges(&self) -> &'static [usize] {
        &[1, 2, 3]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let sheet = view.sheet_index();
        let done = if self.whole && chosen(controls, 0) == 0 {
            let source = cells(view, &text(controls, 1, cx), VALUES)?;
            let (on, to) = cells(view, &text(controls, 2, cx), PLACES)?;
            if on != sheet {
                return Err("The sparklines stay on this sheet.".into());
            }
            view.update_book(cx, |book| {
                book.move_spark_group(sheet, self.group, source, to)
            })
        } else {
            let source = cells(view, &text(controls, 3, cx), VALUES)?;
            view.update_book(cx, |book| book.set_spark_source(sheet, self.at, source))
        };
        done.map_err(|e| short_message(&e))
    }
}

/// The axis and what is left out.
struct SparkAxis;

mod at {
    pub const MIN: usize = 0;
    pub const MIN_AT: usize = 1;
    pub const MAX: usize = 2;
    pub const MAX_AT: usize = 3;
    pub const LINE: usize = 4;
    pub const RIGHT: usize = 5;
    pub const DATES: usize = 6;
    pub const BLANKS: usize = 7;
    pub const HIDDEN: usize = 8;
}

const ENDS: [&str; 3] = [
    "Its own for each sparkline",
    "The same for all of the group",
    "This number",
];

impl Dialog for SparkAxis {
    fn title(&self) -> SharedString {
        "Sparkline axis".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("Lowest value", [at::MIN])];
        if chosen(controls, at::MIN) == 2 {
            rows.push(Row::new("", [at::MIN_AT]));
        }
        rows.push(Row::new("Highest value", [at::MAX]));
        if chosen(controls, at::MAX) == 2 {
            rows.push(Row::new("", [at::MAX_AT]));
        }
        rows.extend([
            Row::new("Line at zero", [at::LINE]),
            Row::new("From right to left", [at::RIGHT]),
            Row::new("Cells with dates", [at::DATES]),
            Row::new("Empty cells", [at::BLANKS]),
            Row::new("Also hidden rows and columns", [at::HIDDEN]),
        ]);
        rows
    }

    fn ranges(&self) -> &'static [usize] {
        &[at::DATES]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let end = |which: usize, number: usize| match chosen(controls, which) {
            0 => Ok(SparkEnd::Own),
            1 => Ok(SparkEnd::Shared),
            _ => {
                let typed = text(controls, number, cx);
                let v = typed.trim().replace(',', "").parse::<f64>();
                let v = v.ok().filter(|v| v.is_finite());
                v.map(SparkEnd::At)
                    .ok_or_else(|| "Type a number for the end of the axis.".to_owned())
            }
        };
        let (min, max) = (end(at::MIN, at::MIN_AT)?, end(at::MAX, at::MAX_AT)?);
        if let (SparkEnd::At(a), SparkEnd::At(b)) = (min, max)
            && a >= b
        {
            return Err("The highest value has to be larger than the lowest one.".into());
        }
        let dates = text(controls, at::DATES, cx);
        let dates = match dates.trim() {
            "" => None,
            typed => {
                let (on, r) = cells(view, typed, "with the dates")?;
                let name = view.book().sheet(on).map(|s| s.name.clone());
                Some(spark_area(&name.unwrap_or_default(), r))
            }
        };
        let blanks = [SparkBlanks::Gap, SparkBlanks::Zero, SparkBlanks::Joined];
        let blanks = blanks[chosen(controls, at::BLANKS).min(2)];
        let (axis, right) = (checked(controls, at::LINE), checked(controls, at::RIGHT));
        let hidden = checked(controls, at::HIDDEN);
        view.change_sparks("Sparkline axis", cx, move |g| {
            (g.min, g.max) = (min, max);
            (g.axis, g.right_to_left) = (axis, right);
            (g.blanks, g.show_hidden) = (blanks, hidden);
            g.dates.clone_from(&dates);
        });
        Ok(())
    }
}

/// Where the values and the sparklines probably are, given what is selected.
fn guess(book: &Book, sheet: usize, sel: Rect) -> (Option<Rect>, Option<Rect>) {
    let Some(s) = book.sheet(sheet) else {
        return (None, None);
    };
    let filled = |r: Rect| book.cells_in(sheet, r).any(|(_, c)| has_content(c));
    let number = |at: CellRef| {
        matches!(
            &*book.value_at(sheet, at),
            ed_model::sheet::CellValue::Number(_)
        )
    };
    let (rows, cols) = book.extent(sheet);
    let sel = Rect {
        bottom: sel.bottom.min(rows.max(sel.top + 1) - 1),
        right: sel.right.min(cols.max(sel.left + 1) - 1),
        ..sel
    };
    // The numbers of a table, without its headings.
    let inner = |mut r: Rect| {
        let has = |r: Rect, at: &dyn Fn(u32) -> CellRef, from: u32, to: u32| {
            r.rows() > 0 && (from..=to).any(|i| number(at(i)))
        };
        while r.top < r.bottom && !has(r, &|col| CellRef { row: r.top, col }, r.left, r.right) {
            r.top += 1;
        }
        while r.left < r.right
            && !has(
                r,
                &|row| CellRef { row, col: r.left },
                r.top,
                r.bottom.min(r.top + 200),
            )
        {
            r.left += 1;
        }
        r
    };
    if !sel.is_cell() && filled(sel) {
        // The values are selected: the sparklines go beside them.
        let source = inner(sel);
        let right = source.right + 1;
        let beside = Rect {
            left: right,
            right,
            ..source
        };
        let free = right < ed_model::sheet_ops::MAX_COLS && !filled(beside);
        return (Some(source), free.then_some(beside));
    }
    // The cells for them are selected: the values are to the left of them, or
    // above.
    let beside = |at: CellRef| {
        let near = crate::nav::current_region(&s.cells, at);
        filled(near).then(|| inner(near))
    };
    let left = sel.left.checked_sub(1);
    let left = left.and_then(|col| beside(CellRef { row: sel.top, col }));
    let source = left.map(|r| Rect {
        top: sel.top,
        bottom: sel.bottom,
        right: r.right.min(sel.left - 1),
        ..r
    });
    let above = sel.top.checked_sub(1).filter(|_| source.is_none());
    let above = above.and_then(|row| beside(CellRef { row, col: sel.left }));
    let above = above.map(|r| Rect {
        left: sel.left,
        right: sel.right,
        bottom: r.bottom.min(sel.top - 1),
        ..r
    });
    (source.or(above), Some(sel))
}

impl SheetView {
    /// Asks for the values and the place of new sparklines.
    pub fn insert_sparks(&mut self, kind: SparkKind, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let (source, to) = guess(self.book(), self.sheet_index(), self.rect());
        let name = |r: Option<Rect>| r.map_or_else(String::new, |r| r.name());
        let controls = vec![
            self.new_field(&name(source), "B2:G9", cx),
            self.new_field(&name(to), "H2:H9", cx),
        ];
        self.open_form(NewSparks(kind), controls, cx);
    }

    /// The group that the active cell's sparkline is in, or the first one in
    /// the selection.
    pub fn spark_group(&self) -> Option<&SparkGroup> {
        let sheet = self.sheet_index();
        let groups = self.book().sparks(sheet);
        if groups.is_empty() || self.has_drawing() {
            return None;
        }
        let active = self.book().spark_at(sheet, self.selection().active);
        if let Some((g, _)) = active {
            return groups.get(g);
        }
        let ranges = self.rects();
        let inside = |g: &&SparkGroup| {
            let mut all = g.sparks.iter();
            all.any(|s| ranges.iter().any(|r| r.contains(s.at)))
        };
        groups.iter().find(inside)
    }

    fn on_sparks(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Book, usize, &[Rect]) -> Result<(), BookError>,
    ) {
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| f(book, sheet, &ranges));
    }

    /// Changes the groups of the selected sparklines.
    pub fn change_sparks(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl Fn(&mut SparkGroup),
    ) {
        let label = label.to_owned();
        self.on_sparks(cx, move |book, sheet, ranges| {
            book.change_sparks(&label, sheet, ranges, f)
        });
    }

    pub fn clear_sparks(&mut self, groups: bool, cx: &mut Context<Self>) {
        self.on_sparks(cx, |book, sheet, ranges| {
            book.clear_sparks(sheet, ranges, groups)
        });
    }

    /// Makes the selected sparklines one group, or each one its own.
    pub fn group_sparks(&mut self, group: bool, cx: &mut Context<Self>) {
        let active = self.selection().active;
        self.on_sparks(cx, |book, sheet, ranges| match group {
            true => book.group_sparks(sheet, ranges, active),
            false => book.ungroup_sparks(sheet, ranges),
        });
    }

    /// Asks which cells the sparklines show.
    pub fn edit_spark_data(&mut self, cx: &mut Context<Self>) {
        let sheet = self.sheet_index();
        let Some(at) = self.chosen_spark() else {
            return;
        };
        let Some((group, i)) = self.book().spark_at(sheet, at) else {
            return;
        };
        let whole = self.book().spark_group_cells(sheet, group);
        let source = self.book().sparks(sheet)[group].sparks[i].source.clone();
        let of_all = whole.and_then(|(on, r, _)| {
            let name = &self.book().sheet(on)?.name;
            Some(spark_area(name, r))
        });
        let to = whole.map(|(.., to)| to.name());
        let controls = vec![
            choice(&["The whole group", "Only this one"], 0),
            self.new_field(&of_all.unwrap_or_default(), "B2:G9", cx),
            self.new_field(&to.unwrap_or_default(), "H2:H9", cx),
            self.new_field(&source, "B2:G2", cx),
        ];
        let whole = whole.is_some();
        self.open_form(SparkData { at, group, whole }, controls, cx);
    }

    /// The cell of the sparkline that a dialog is about.
    fn chosen_spark(&self) -> Option<CellRef> {
        let sheet = self.sheet_index();
        let active = self.selection().active;
        if self.book().spark_at(sheet, active).is_some() {
            return Some(active);
        }
        let ranges = self.rects();
        let group = self.spark_group()?;
        let mut all = group.sparks.iter().map(|s| s.at);
        all.find(|at| ranges.iter().any(|r| r.contains(*at)))
    }

    pub fn edit_spark_axis(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.spark_group().cloned() else {
            return;
        };
        let end = |e: SparkEnd| match e {
            SparkEnd::Own => (0, String::new()),
            SparkEnd::Shared => (1, String::new()),
            SparkEnd::At(v) => (2, ed_formula::number_to_text(v)),
        };
        let ((min, min_at), (max, max_at)) = (end(g.min), end(g.max));
        let blanks = match g.blanks {
            SparkBlanks::Gap => 0,
            SparkBlanks::Zero => 1,
            SparkBlanks::Joined => 2,
        };
        let controls = vec![
            choice(&ENDS, min),
            self.new_field(&min_at, "0", cx),
            choice(&ENDS, max),
            self.new_field(&max_at, "100", cx),
            Control::Check(g.axis),
            Control::Check(g.right_to_left),
            self.new_field(g.dates.as_deref().unwrap_or(""), "Evenly spaced", cx),
            choice(&["Leave a gap", "Count as zero", "Join the line"], blanks),
            Control::Check(g.show_hidden),
        ];
        self.open_form(SparkAxis, controls, cx);
    }
}
