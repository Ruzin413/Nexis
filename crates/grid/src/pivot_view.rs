//! What the window does with pivot tables: making one, folding, filtering,
//! grouping and the settings of a value. The pane with the fields is in
//! `pivot_pane`.

use ed_model::sheet::{
    CellRef, CellValue, Pivot, PivotAxis, PivotForm, PivotGroup, PivotSort, ShowAs, Summary,
};
use ed_model::sheet_ops::{PivotArea, PivotItem, PivotSpot};
use gpui::{
    BorderStyle, Bounds, Context, Entity, Focusable, IntoElement, Pixels, Point, SharedString,
    Subscription, Window, anchored, deferred, div, point, prelude::*, px, quad, rgb, size,
    uniform_list,
};

use crate::book::{Book, BookError};
use crate::field::{Field, FieldEvent};
use crate::form::{Control, Dialog, Row, button, check_box, checked, choice, chosen, text};
use crate::format::show;
use crate::menu::{Item, popup};
use crate::nav::Rect;
use crate::paint::{Draw, Layout, color, rect_quad, triangle};
use crate::pivot::{PivotDone, PivotPlace};
use crate::view::{Button, SheetView, short_message, theme};

const ROW: f32 = 24.0;
/// The side of the box that folds a group.
const BOX: f32 = 11.0;
/// How far such a box moves the text beside it.
pub(crate) const BOX_ROOM: f32 = 15.0;

/// The pivot table of the active cell, for the ribbon.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PivotState {
    pub id: u32,
    pub name: String,
    pub style: Option<String>,
    pub form: PivotForm,
    pub row_total: bool,
    pub col_total: bool,
    pub row_headers: bool,
    pub col_headers: bool,
    pub row_stripes: bool,
    pub col_stripes: bool,
    pub subtotals: bool,
    /// The pane with the fields shows.
    pub fields: bool,
    /// Something of it cannot be calculated here.
    pub locked: bool,
    /// The active cell's field can be grouped, and is grouped now.
    pub can_group: bool,
    pub grouped: bool,
    /// It has groups to fold or open.
    pub can_fold: bool,
}

/// Something about a pivot table that is on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotPart {
    RowTotal,
    ColumnTotal,
    RowHeaders,
    ColumnHeaders,
    RowStripes,
    ColumnStripes,
    Subtotals,
}

/// The list of a field's items, with the ones that show checked.
pub(crate) struct ItemMenu {
    /// The fields it can be for, and the one it is for.
    fields: Vec<usize>,
    field: usize,
    pos: Point<Pixels>,
    search: Entity<Field>,
    items: Vec<PivotItem>,
    names: Vec<String>,
    on: Vec<bool>,
    listed: Vec<usize>,
    _watch: Subscription,
}

/// What of pivot tables the window has open.
#[derive(Default)]
pub(crate) struct Pivots {
    /// The user closed the pane with the fields.
    pub closed: bool,
    pub items: Option<ItemMenu>,
    /// The menu of a field in the pane: where the field is, and the menu.
    pub chip: Option<(PivotArea, usize, Point<Pixels>)>,
    pub search: Option<(Entity<Field>, Subscription)>,
}

const SUMMARIES: [(&str, Summary); 11] = [
    ("Sum", Summary::Sum),
    ("Count", Summary::Count),
    ("Average", Summary::Average),
    ("Largest", Summary::Max),
    ("Smallest", Summary::Min),
    ("Product", Summary::Product),
    ("Count of numbers", Summary::CountNumbers),
    ("Standard deviation of a sample", Summary::StdDev),
    ("Standard deviation of all", Summary::StdDevP),
    ("Variance of a sample", Summary::Var),
    ("Variance of all", Summary::VarP),
];

const SHOW_AS: [(&str, ShowAs); 4] = [
    ("The value itself", ShowAs::Value),
    ("% of everything", ShowAs::PercentOfTotal),
    ("% of its row", ShowAs::PercentOfRow),
    ("% of its column", ShowAs::PercentOfColumn),
];

const FORMATS: [(&str, &str); 6] = [
    ("General", ""),
    ("1235", "0"),
    ("1,235", "#,##0"),
    ("1,234.57", "#,##0.00"),
    ("35%", "0%"),
    ("34.57%", "0.00%"),
];

/// The name a value gets by itself, such as `Sum of Amount`.
fn value_name(pivot: &Pivot, i: usize) -> Option<String> {
    let v = pivot.values.get(i)?;
    let field = pivot.fields.get(v.field)?.shown_name();
    Some(format!("{} of {field}", v.summary.label()))
}

/// Gives a value another summary; its name follows while it is not one of
/// the user's own.
pub(crate) fn set_summary(pivot: &mut Pivot, i: usize, summary: Summary) {
    let own = value_name(pivot, i);
    let Some(v) = pivot.values.get_mut(i) else {
        return;
    };
    // `Sum of Amount2` is a name that was made too.
    let made = own.is_some_and(|own| {
        let rest = v.name.strip_prefix(&own);
        rest.is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()))
    });
    v.summary = summary;
    if made {
        let new = value_name(pivot, i).unwrap_or_default();
        let name = free_name(pivot, i, &new);
        pivot.values[i].name = name;
    }
}

fn free_name(pivot: &Pivot, i: usize, name: &str) -> String {
    let taken = |n: &str| {
        let mut others = pivot.values.iter().enumerate().filter(|(j, _)| *j != i);
        others.any(|(_, v)| v.name.eq_ignore_ascii_case(n))
            || pivot.fields.iter().any(|f| f.name.eq_ignore_ascii_case(n))
    };
    if !taken(name) {
        return name.to_owned();
    }
    let mut names = (2..).map(|n| format!("{name}{n}"));
    names.find(|n| !taken(n)).unwrap_or_default()
}

/// Whether the values of a field are dates, or numbers.
fn groupable(pivot: &Pivot, field: usize) -> Option<bool> {
    let base = pivot.fields.get(field)?.base.unwrap_or(field);
    let column = pivot.cache.columns.get(base)?;
    let mut some = false;
    let fits = column.items.iter().all(|v| match v {
        CellValue::Number(_) => {
            some = true;
            true
        }
        CellValue::Empty => true,
        _ => false,
    });
    (fits && some).then(|| column.has_dates())
}

/// Groups a field with dates by some of days, months, quarters and years, or
/// one with numbers by steps, where it stands now.
fn regroup(pivot: &mut Pivot, field: usize, units: &[PivotGroup], date1904: bool) {
    let base = pivot.fields[field].base.unwrap_or(field);
    let family = |p: &Pivot, f: usize| f == base || p.fields[f].base == Some(base);
    // The first place of any of them.
    let place = |axis: &[PivotAxis], p: &Pivot| {
        let mine = |a: &PivotAxis| matches!(a, PivotAxis::Field(f) if family(p, *f));
        axis.iter().position(mine)
    };
    let (area, index) = match (place(&pivot.rows, pivot), place(&pivot.cols, pivot)) {
        (Some(i), _) => (PivotArea::Rows, i),
        (None, Some(i)) => (PivotArea::Columns, i),
        _ => (PivotArea::Rows, pivot.rows.len()),
    };
    let steps = units.iter().find(|u| matches!(u, PivotGroup::Steps { .. }));
    let dates: Vec<PivotGroup> = [PivotGroup::Years, PivotGroup::Quarters, PivotGroup::Months]
        .into_iter()
        .filter(|u| units.contains(u))
        .collect();
    let mut fields = pivot.group_dates(base, &dates);
    pivot.fields[base].group = steps.copied().unwrap_or_default();
    pivot.fields[base].hidden.clear();
    pivot.fields[base].collapsed.clear();
    pivot.fields[base].order.clear();
    // Without a unit the single days or numbers are left.
    if units.contains(&PivotGroup::Days) || dates.is_empty() {
        fields.push(base);
    }
    let on = |a: &PivotAxis| !matches!(a, PivotAxis::Field(f) if fields.contains(f) || *f == base);
    pivot.rows.retain(on);
    pivot.cols.retain(on);
    for (i, f) in fields.into_iter().enumerate() {
        pivot.put_field(f, area, index + i, date1904);
    }
}

impl SheetView {
    pub(crate) fn active_pivot(&self) -> Option<&Pivot> {
        self.book.pivot_of(self.sheet, self.sel.active)
    }

    /// What the active cell is in its pivot table.
    fn active_spot(&self) -> Option<(&Pivot, PivotSpot)> {
        let p = self.active_pivot()?;
        Some((p, p.spot(self.sel.active)?))
    }

    /// The field the active cell belongs to.
    fn active_field(&self) -> Option<usize> {
        let (p, spot) = self.active_spot()?;
        match spot {
            PivotSpot::Filter { field, .. } => Some(field),
            PivotSpot::RowNames(Some(PivotAxis::Field(f)))
            | PivotSpot::ColumnNames(Some(PivotAxis::Field(f))) => Some(f),
            spot => p.labelled(spot).map(|(f, _)| f),
        }
    }

    pub fn pivot_state(&self) -> Option<PivotState> {
        let p = self.active_pivot()?;
        let field = self.active_field();
        let outer = |axis: &[PivotAxis]| {
            let fields = axis.iter().filter(|a| **a != PivotAxis::Values);
            fields.count() > 1
        };
        let axes = p.rows.iter().chain(&p.cols);
        let subtotals = axes.clone().any(|a| match a {
            PivotAxis::Field(f) => p.fields[*f].subtotal,
            PivotAxis::Values => false,
        });
        Some(PivotState {
            id: p.id,
            name: p.name.clone(),
            style: p.style.clone(),
            form: p.form,
            row_total: p.row_total,
            col_total: p.col_total,
            row_headers: p.row_headers,
            col_headers: p.col_headers,
            row_stripes: p.row_stripes,
            col_stripes: p.col_stripes,
            subtotals,
            fields: !self.pivots.closed,
            locked: p.locked.is_some(),
            can_group: field.is_some_and(|f| groupable(p, f).is_some()),
            grouped: field.is_some_and(|f| p.fields[f].group != PivotGroup::None),
            can_fold: outer(&p.rows) || outer(&p.cols),
        })
    }

    // Making and changing one

    /// Asks where a pivot table of the selection goes.
    pub fn open_new_pivot(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let source = self.book.pivot_source(self.sheet, self.rect());
        let list = self.book.cells_named(self.sheet, &source);
        let list = list.map_or(self.rect(), |(_, r)| r);
        let place = self.book.place_beside(self.sheet, list);
        let controls = vec![
            self.new_field(&source, "Such as A1:D20, or the name of a table", cx),
            choice(&["On a new sheet", "On this sheet, at"], 0),
            self.new_field(&Rect::cell(place).name(), "Such as H3", cx),
        ];
        self.open_form(NewPivot, controls, cx);
    }

    fn show_new_pivot(&mut self, sheet: usize, id: u32, cx: &mut Context<Self>) {
        self.after_book_change(cx);
        self.set_sheet(sheet, cx);
        let at = self.book.pivot(sheet, id).map(|p| CellRef {
            row: p.range.top,
            col: p.range.left,
        });
        self.pivots.closed = false;
        if let Some(at) = at {
            self.show_cell(at, cx);
        }
    }

    /// Changes the pivot table of the active cell and works it out anew.
    /// Asks first when that would cover other cells.
    pub(crate) fn edit_pivot(
        &mut self,
        label: &'static str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Pivot, bool),
    ) {
        let Some(mut pivot) = self.active_pivot().cloned() else {
            return;
        };
        if !self.finish_edit(cx) {
            return;
        }
        f(&mut pivot, self.book.workbook().date1904);
        self.write_pivot(label, pivot, cx);
    }

    fn write_pivot(&mut self, label: &'static str, pivot: Pivot, cx: &mut Context<Self>) {
        let id = pivot.id;
        let kept = pivot.clone();
        let done = self.book.change_pivot(label, self.sheet, pivot, false);
        self.pivot_changed(id, done, cx, move |v, cx| {
            let done = v.book.change_pivot(label, v.sheet, kept, true);
            v.pivot_changed(id, done, cx, |_, _| {});
        });
    }

    fn pivot_changed(
        &mut self,
        id: u32,
        done: Result<PivotDone, BookError>,
        cx: &mut Context<Self>,
        again: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        match done {
            Ok(PivotDone::Done) => self.message = None,
            Ok(PivotDone::Covers) => {
                let again = std::cell::RefCell::new(Some(Box::new(again) as Again));
                return self.open_form(Covers { again }, Vec::new(), cx);
            }
            Err(e) => self.message = Some(short_message(&e)),
        }
        // The active cell stays in it, so that the pane does not go away.
        let p = self.book.pivot(self.sheet, id).map(Pivot::full_range);
        if let Some(r) = p.filter(|r| !r.contains(self.sel.active)) {
            let at = self.sel.active;
            let at = CellRef {
                row: at.row.clamp(r.top, r.bottom),
                col: at.col.clamp(r.left, r.right),
            };
            self.go(at, false);
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    /// Changes only how it looks.
    pub fn set_pivot_style(&mut self, style: Option<&str>, cx: &mut Context<Self>) {
        let style = style.map(str::to_owned);
        self.look_of_pivot(cx, |p| p.style = style);
    }

    /// Shows the pivot table in a style without changing anything. `None`
    /// ends that.
    pub fn try_pivot_style(&mut self, style: Option<&str>, cx: &mut Context<Self>) {
        let trial = style.and_then(|style| {
            let mut p = self.active_pivot()?.clone();
            p.style = Some(style.to_owned());
            Some((self.sheet, p))
        });
        self.book.try_pivot_look(trial);
        cx.notify();
    }

    fn look_of_pivot(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Pivot)) {
        let Some(id) = self.active_pivot().map(|p| p.id) else {
            return;
        };
        self.structural(cx, |book, sheet| book.restyle_pivot(sheet, id, f));
    }

    pub fn toggle_pivot_part(&mut self, part: PivotPart, cx: &mut Context<Self>) {
        let Some(now) = self.pivot_state() else {
            return;
        };
        match part {
            PivotPart::RowHeaders => self.look_of_pivot(cx, |p| p.row_headers = !p.row_headers),
            PivotPart::ColumnHeaders => self.look_of_pivot(cx, |p| p.col_headers = !p.col_headers),
            PivotPart::RowStripes => self.look_of_pivot(cx, |p| p.row_stripes = !p.row_stripes),
            PivotPart::ColumnStripes => {
                self.look_of_pivot(cx, |p| p.col_stripes = !p.col_stripes);
            }
            PivotPart::RowTotal => {
                self.edit_pivot("Grand total", cx, |p, _| p.row_total = !p.row_total);
            }
            PivotPart::ColumnTotal => {
                self.edit_pivot("Grand total", cx, |p, _| p.col_total = !p.col_total);
            }
            PivotPart::Subtotals => self.edit_pivot("Subtotals", cx, |p, _| {
                for f in &mut p.fields {
                    f.subtotal = !now.subtotals;
                }
            }),
        }
    }

    pub fn set_pivot_form(&mut self, form: PivotForm, cx: &mut Context<Self>) {
        self.edit_pivot("Layout", cx, |p, _| p.form = form);
    }

    pub fn refresh_pivot(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_pivot().map(|p| p.id) else {
            return;
        };
        if !self.finish_edit(cx) {
            return;
        }
        let done = self.book.refresh_pivot(self.sheet, id, false);
        self.pivot_changed(id, done, cx, move |v, cx| {
            let done = v.book.refresh_pivot(v.sheet, id, true);
            v.pivot_changed(id, done, cx, |_, _| {});
        });
    }

    pub fn refresh_all_pivots(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        self.message = match self.book.refresh_pivots() {
            Ok(refused) if refused.is_empty() => None,
            Ok(refused) => Some(refused.join("  ")),
            Err(e) => Some(short_message(&e)),
        };
        self.after_book_change(cx);
        self.done(cx);
    }

    /// Asks for other data for the pivot table.
    pub fn open_pivot_source(&mut self, cx: &mut Context<Self>) {
        let Some((id, source)) = self.active_pivot().map(|p| (p.id, p.source.clone())) else {
            return;
        };
        if self.finish_edit(cx) {
            let hint = "Such as Data!A1:D20, or the name of a table";
            let controls = vec![self.new_field(&source, hint, cx)];
            self.open_form(PivotSource { id }, controls, cx);
        }
    }

    pub fn open_pivot_name(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.active_pivot().map(|p| p.name.clone()) else {
            return;
        };
        if self.finish_edit(cx) {
            let controls = vec![self.new_field(&name, "Such as Sales by region", cx)];
            self.open_form(PivotName, controls, cx);
        }
    }

    pub fn delete_pivot(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_pivot().map(|p| p.id) else {
            return;
        };
        self.structural(cx, |book, sheet| book.remove_pivot(sheet, id));
    }

    /// Takes all fields out of it.
    pub fn clear_pivot(&mut self, cx: &mut Context<Self>) {
        self.edit_pivot("Clear the pivot table", cx, |p, _| {
            p.rows.clear();
            p.cols.clear();
            p.filters.clear();
            p.values.clear();
            for f in &mut p.fields {
                f.sort = PivotSort::default();
                f.hidden.clear();
                f.collapsed.clear();
                f.chosen = None;
            }
        });
    }

    pub fn toggle_pivot_fields(&mut self, cx: &mut Context<Self>) {
        self.pivots.closed = !self.pivots.closed;
        cx.notify();
    }

    // Groups

    /// Folds all groups of the active cell's field, or opens them.
    pub fn fold_pivot_field(&mut self, folded: bool, cx: &mut Context<Self>) {
        let field = self.active_field();
        self.edit_pivot("Fold", cx, |p, date1904| {
            let last = |axis: &[PivotAxis]| {
                let mut fields = axis.iter().rev().filter_map(|a| match a {
                    PivotAxis::Field(f) => Some(*f),
                    PivotAxis::Values => None,
                });
                fields.next()
            };
            let inner = [last(&p.rows), last(&p.cols)];
            let outer = p.rows.iter().chain(&p.cols).find_map(|a| match a {
                PivotAxis::Field(f) if !inner.contains(&Some(*f)) => Some(*f),
                _ => None,
            });
            let field = field.filter(|f| !inner.contains(&Some(*f))).or(outer);
            if let Some(f) = field {
                p.fields[f].collapsed = match folded {
                    true => p.items(f, date1904),
                    false => Vec::new(),
                };
            }
        });
    }

    /// Asks how to group the field of the active cell.
    pub fn open_pivot_group(&mut self, cx: &mut Context<Self>) {
        match self.active_field() {
            Some(f) => self.open_group(f, cx),
            None => {
                self.message =
                    Some("Select a date or a number in the rows or columns first".into());
                self.done(cx);
            }
        }
    }

    pub(crate) fn open_group(&mut self, field: usize, cx: &mut Context<Self>) {
        let Some(p) = self.active_pivot() else { return };
        let Some(dates) = groupable(p, field) else {
            self.message = Some("Only dates and numbers can be grouped by steps".into());
            return self.done(cx);
        };
        let base = p.fields[field].base.unwrap_or(field);
        let step = p.fields[base].group;
        let used = |unit| {
            let mut fields = p.fields.iter().enumerate();
            fields.any(|(i, f)| f.base == Some(base) && f.group == unit && p.uses(i))
        };
        let units = [PivotGroup::Months, PivotGroup::Quarters, PivotGroup::Years].map(used);
        let days = p.uses(base);
        let numbers = p.cache.columns[base].items.iter().filter_map(|v| match v {
            CellValue::Number(n) => Some(*n),
            _ => None,
        });
        let (min, max) = numbers.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), n| {
            (a.min(n), b.max(n))
        });
        if !self.finish_edit(cx) {
            return;
        }
        if dates {
            let none = !units.contains(&true);
            let controls = vec![
                Control::Check(days && !none),
                Control::Check(units[0] || none),
                Control::Check(units[1]),
                Control::Check(units[2] || none),
            ];
            return self.open_form(GroupDates { field }, controls, cx);
        }
        let (start, end, by) = match step {
            PivotGroup::Steps { start, end, step } => (start, end, step),
            _ => (None, None, nice_step(min, max)),
        };
        let number = |n: Option<f64>| n.map_or(String::new(), |n| n.to_string());
        let hint = |n: f64| {
            format!(
                "{n}, the {} number",
                if n == min { "smallest" } else { "largest" }
            )
        };
        let controls = vec![
            self.new_field(&by.to_string(), "Such as 10", cx),
            self.new_field(&number(start), &hint(min), cx),
            self.new_field(&number(end), &hint(max), cx),
        ];
        self.open_form(GroupNumbers { field }, controls, cx);
    }

    pub fn ungroup_pivot(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.active_field() {
            self.edit_pivot("Ungroup", cx, |p, date1904| regroup(p, f, &[], date1904));
        }
    }

    // Values

    pub(crate) fn open_value_settings(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(v) = self.active_pivot().and_then(|p| p.values.get(i)).cloned() else {
            return;
        };
        if !self.finish_edit(cx) {
            return;
        }
        let place = |found: Option<usize>| found.unwrap_or(0);
        let summary = SUMMARIES.iter().position(|(_, s)| *s == v.summary);
        let shown = SHOW_AS.iter().position(|(_, s)| *s == v.show);
        let format = v.number_format.as_deref().unwrap_or_default();
        let mut formats: Vec<&str> = FORMATS.iter().map(|f| f.0).collect();
        let known = FORMATS.iter().position(|(_, f)| *f == format);
        if known.is_none() {
            formats.push(format);
        }
        let controls = vec![
            self.new_field(&v.name, "Such as Total sales", cx),
            choice(&SUMMARIES.map(|s| s.0), place(summary)),
            choice(&SHOW_AS.map(|s| s.0), place(shown)),
            choice(&formats, known.unwrap_or(FORMATS.len())),
        ];
        self.open_form(ValueSettings { value: i }, controls, cx);
    }

    /// The value the active cell shows.
    fn active_value(&self) -> Option<usize> {
        let (p, spot) = self.active_spot()?;
        if p.values.len() == 1 {
            return Some(0);
        }
        let on_rows = p.rows.contains(&PivotAxis::Values);
        let (rows, cols) = (&p.layout.rows, &p.layout.cols);
        let line = match spot {
            PivotSpot::Value { row, .. } if on_rows => rows.get(row),
            PivotSpot::Row { line, .. } if on_rows => rows.get(line),
            PivotSpot::Value { column, .. } => cols.get(column),
            PivotSpot::Column { line, .. } => cols.get(line),
            _ => None,
        };
        line.map(|l| l.value as usize)
    }

    // The mouse

    /// A double click: the records behind a number, or a group folded or
    /// opened. `false` when it was on something else.
    pub(crate) fn pivot_opened(&mut self, at: CellRef, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.book.pivot_of(self.sheet, at) else {
            return false;
        };
        let (id, spot) = (p.id, p.spot(at));
        match spot {
            Some(PivotSpot::Value { row, column }) => {
                self.go(at, false);
                self.show_details(id, row, column, cx);
            }
            Some(PivotSpot::Row { .. } | PivotSpot::Column { .. }) => {
                self.go(at, false);
                self.fold_at(at, cx);
            }
            _ => return false,
        }
        true
    }

    fn show_details(&mut self, id: u32, row: usize, column: usize, cx: &mut Context<Self>) {
        match self.book.pivot_details(self.sheet, id, row, column) {
            Ok(sheet) => {
                self.message = None;
                self.after_book_change(cx);
                // It stands before this one, which has the same place now.
                self.sel = Default::default();
                self.sheet = sheet;
                self.show_cell(CellRef { row: 0, col: 0 }, cx);
            }
            Err(e) => {
                self.message = Some(short_message(&e));
                self.done(cx);
            }
        }
    }

    fn fold_at(&mut self, at: CellRef, cx: &mut Context<Self>) {
        let found = self.book.pivot_of(self.sheet, at).and_then(|p| {
            let spot = p.spot(at)?;
            Some((p.folds(spot)?, p.labelled(spot)?))
        });
        if let Some((folded, (field, item))) = found {
            self.edit_pivot("Fold", cx, |p, _| p.fold(field, &item, !folded));
        }
    }

    /// The buttons of the pivot tables in sight: the boxes that fold groups
    /// and the arrows that choose items.
    pub(crate) fn pivot_buttons(&self, l: &Layout, out: &mut Vec<(Button, Bounds<Pixels>)>) {
        let Some(s) = self.book.sheet(self.sheet) else {
            return;
        };
        let zoom = self.zoom();
        for p in s.pivots.iter().filter(|p| p.locked.is_none()) {
            let r = p.full_range();
            let rows = l.rows.iter().map(|r| r.0);
            for row in rows.filter(|row| (r.top..=r.bottom).contains(row)) {
                for col in l.cols.iter().map(|c| c.0) {
                    let at = CellRef { row, col };
                    let head = row < p.range.top + p.layout.header_rows;
                    if col >= p.range.left + p.layout.header_cols && !head || !r.contains(at) {
                        continue;
                    }
                    let Some(spot) = p.spot(at) else { continue };
                    let Some(b) = l.cell_bounds(at) else { continue };
                    let arrow = match spot {
                        PivotSpot::Filter { choice, .. } => choice,
                        PivotSpot::RowNames(Some(a)) | PivotSpot::ColumnNames(Some(a)) => {
                            a != PivotAxis::Values
                        }
                        PivotSpot::RowNames(None) => p.rows.iter().any(|a| *a != PivotAxis::Values),
                        PivotSpot::ColumnNames(None) => {
                            p.cols.iter().any(|a| *a != PivotAxis::Values)
                        }
                        _ => false,
                    };
                    let bounds = if arrow {
                        let side = (16.0 * zoom).clamp(8.0, 20.0);
                        let corner = b.bottom_right() - point(px(side + 2.), px(side + 2.));
                        Bounds::new(corner, size(px(side), px(side)))
                    } else if p.folds(spot).is_some() {
                        let side = px(BOX * zoom);
                        let indent = self.pivot_indent(p, spot) - BOX_ROOM;
                        let x = b.left() + px((3.0 + indent) * zoom);
                        let y = b.bottom() - side - px(4.0 * zoom);
                        Bounds::new(point(x, y), size(side, side))
                    } else {
                        continue;
                    };
                    out.push((Button::Pivot(at), bounds));
                }
            }
        }
    }

    /// The room before a label: that of its level, and of the box.
    fn pivot_indent(&self, p: &Pivot, spot: PivotSpot) -> f32 {
        match (spot, p.form) {
            (PivotSpot::Row { level, .. }, PivotForm::Compact) => level as f32 * 9.0 + BOX_ROOM,
            _ => BOX_ROOM,
        }
    }

    /// How far a label makes room for the boxes that fold groups.
    pub(crate) fn box_room(&self, at: CellRef) -> f32 {
        let Some(p) = self.book.pivot_of(self.sheet, at) else {
            return 0.0;
        };
        let axis = match p.spot(at) {
            Some(PivotSpot::Row { level, .. }) => (&p.rows, level),
            Some(PivotSpot::Column { level, .. }) => (&p.cols, level),
            _ => return 0.0,
        };
        let inner = axis.0.iter().skip(axis.1 + 1);
        let inner = inner.filter(|a| **a != PivotAxis::Values).count();
        let outer = p.form == PivotForm::Compact && axis.1 > 0 && axis.0.len() > 1;
        let labelled = || p.spot(at).is_some_and(|s| p.labelled(s).is_some());
        match (inner > 0 || outer) && labelled() {
            true => BOX_ROOM,
            false => 0.0,
        }
    }

    pub(crate) fn draw_pivot_button(
        &self,
        at: CellRef,
        b: Bounds<Pixels>,
        d: &mut Vec<Draw>,
        clip: Bounds<Pixels>,
    ) {
        let framed = |back: u32, border: u32, round: f32| {
            let style = BorderStyle::Solid;
            let frame = quad(b, px(round), color(back), px(1.), color(border), style);
            Draw::Quad(frame, clip)
        };
        match self.pivot_mark(at) {
            PivotMark::Arrow(on) => {
                let (back, mark) = match on {
                    true => (theme::EXCEL, theme::SURFACE),
                    false => (theme::SURFACE, theme::HEADER_TEXT),
                };
                d.push(framed(back, theme::BORDER, 2.0));
                triangle(d, b, color(mark), clip);
            }
            PivotMark::Box { folded } => {
                d.push(framed(theme::SURFACE, theme::HEADER_TEXT, 1.0));
                let c = b.center();
                let long = b.size.width * 0.5;
                let mut line = |w: Pixels, h: Pixels| {
                    let at = c - point(w / 2.0, h / 2.0);
                    rect_quad(d, Bounds::new(at, size(w, h)), color(theme::TEXT), clip);
                };
                line(long, px(1.));
                if folded {
                    line(px(1.), long);
                }
            }
        }
    }

    /// Whether the box in a cell opens a folded group, or its arrow stands
    /// for a filter that is on.
    pub(crate) fn pivot_mark(&self, at: CellRef) -> PivotMark {
        let Some(p) = self.book.pivot_of(self.sheet, at) else {
            return PivotMark::Arrow(false);
        };
        let spot = p.spot(at);
        if let Some(folded) = spot.and_then(|s| p.folds(s)) {
            return PivotMark::Box { folded };
        }
        let fields = self.fields_at(p, spot);
        let on = |f: &usize| {
            let field = &p.fields[*f];
            !field.hidden.is_empty() || (p.filters.contains(f) && field.chosen.is_some())
        };
        PivotMark::Arrow(fields.iter().any(on))
    }

    fn fields_at(&self, p: &Pivot, spot: Option<PivotSpot>) -> Vec<usize> {
        let fields = |axis: &[PivotAxis]| -> Vec<usize> {
            axis.iter()
                .filter_map(|a| match a {
                    PivotAxis::Field(f) => Some(*f),
                    PivotAxis::Values => None,
                })
                .collect()
        };
        match spot {
            Some(PivotSpot::Filter { field, .. }) => vec![field],
            Some(PivotSpot::RowNames(a) | PivotSpot::ColumnNames(a)) => match (a, spot) {
                (Some(a), _) => fields(&[a]),
                (None, Some(PivotSpot::RowNames(_))) => fields(&p.rows),
                _ => fields(&p.cols),
            },
            _ => Vec::new(),
        }
    }

    /// A button of a pivot table was pressed.
    pub(crate) fn press_pivot(&mut self, at: CellRef, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.go(at, false);
        if let PivotMark::Box { .. } = self.pivot_mark(at) {
            return self.fold_at(at, cx);
        }
        let Some(p) = self.book.pivot_of(self.sheet, at) else {
            return;
        };
        let fields = self.fields_at(p, p.spot(at));
        self.open_items(fields, pos, cx);
    }

    /// The menu entries for a cell of a pivot table.
    pub(crate) fn pivot_items(&self) -> Vec<Item> {
        let Some((p, spot)) = self.active_spot() else {
            return Vec::new();
        };
        let mut out: Vec<Item> = vec![None];
        if p.locked.is_some() {
            return Vec::new();
        }
        out.push(Some(("Refresh", |v, cx| v.refresh_pivot(cx))));
        if let PivotSpot::Value { .. } = spot {
            out.push(Some(("Show the records behind this", |v, cx| {
                v.pivot_opened(v.sel.active, cx);
            })));
        }
        if self.active_value().is_some() {
            out.push(Some(("How this value is worked out…", |v, cx| {
                if let Some(i) = v.active_value() {
                    v.open_value_settings(i, cx);
                }
            })));
        }
        if p.labelled(spot).is_some() {
            out.push(Some(("Hide this item", |v, cx| v.hide_pivot_item(cx))));
        }
        if let Some(f) = self.active_field().filter(|f| groupable(p, *f).is_some()) {
            out.push(Some(("Group…", |v, cx| v.open_pivot_group(cx))));
            if p.fields[f].group != PivotGroup::None {
                out.push(Some(("Ungroup", |v, cx| v.ungroup_pivot(cx))));
            }
        }
        out.push(None);
        out.push(Some(match self.pivots.closed {
            true => (
                "Show the fields",
                |v: &mut SheetView, cx: &mut Context<SheetView>| {
                    v.toggle_pivot_fields(cx);
                },
            ),
            false => ("Hide the fields", |v, cx| v.toggle_pivot_fields(cx)),
        }));
        out.push(Some(("Delete the pivot table", |v, cx| v.delete_pivot(cx))));
        out
    }

    /// Sorts the field of the active cell: by its items, or on a value by
    /// that value.
    pub(crate) fn sort_pivot(&mut self, descending: bool, cx: &mut Context<Self>) {
        let found = self.active_spot().and_then(|(p, s)| p.labelled(s));
        let field = found.map(|(field, _)| field).or(self.active_field());
        match field {
            Some(field) => self.edit_pivot("Sort", cx, |p, _| {
                p.fields[field].sort = PivotSort {
                    descending,
                    by_value: None,
                };
                p.fields[field].order.clear();
            }),
            None => self.sort_pivot_by_value(descending, cx),
        }
    }

    /// Sorts the innermost field of the rows by the value of this cell.
    fn sort_pivot_by_value(&mut self, descending: bool, cx: &mut Context<Self>) {
        let Some(value) = self.active_value() else {
            return;
        };
        let line = match self.active_spot() {
            Some((p, PivotSpot::Value { row, .. })) => {
                p.layout.rows.get(row).map_or(0, |l| l.items.len())
            }
            _ => 0,
        };
        self.edit_pivot("Sort", cx, |p, _| {
            let fields = p.rows.iter().filter_map(|a| match a {
                PivotAxis::Field(f) => Some(*f),
                PivotAxis::Values => None,
            });
            let fields: Vec<usize> = fields.collect();
            let at = line.max(1).min(fields.len()).checked_sub(1);
            if let Some(f) = at.and_then(|i| fields.get(i)) {
                p.fields[*f].sort = PivotSort {
                    descending,
                    by_value: Some(value),
                };
            }
        });
    }

    fn hide_pivot_item(&mut self, cx: &mut Context<Self>) {
        let found = self.active_spot().and_then(|(p, s)| p.labelled(s));
        if let Some((field, item)) = found {
            self.edit_pivot("Hide an item", cx, |p, _| p.fields[field].hidden.push(item));
        }
    }

    /// Shows only the item of the active cell.
    pub(crate) fn keep_pivot_item(&mut self, cx: &mut Context<Self>) {
        let found = self.active_spot().and_then(|(p, s)| p.labelled(s));
        if let Some((field, item)) = found {
            self.edit_pivot("Show one item", cx, |p, date1904| {
                let mut hidden = p.items(field, date1904);
                hidden.retain(|v| *v != item);
                p.fields[field].hidden = hidden;
            });
        }
    }

    // The list of items

    pub(crate) fn open_items(
        &mut self,
        fields: Vec<usize>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // The field of the active cell first, or the innermost one.
        let Some(field) = fields.first().copied() else {
            return;
        };
        if !self.finish_edit(cx) {
            return;
        }
        self.close_panels();
        let search = cx.new(|cx| Field::new("", "Search", cx));
        let watch = cx.subscribe(&search, |v: &mut SheetView, f, e, cx| match e {
            FieldEvent::Changed => {
                let wanted = f.read(cx).text().trim().to_lowercase();
                if let Some(m) = &mut v.pivots.items {
                    let fits = |i: &usize| m.names[*i].to_lowercase().contains(&wanted);
                    m.listed = (0..m.names.len()).filter(fits).collect();
                }
                cx.notify();
            }
            FieldEvent::Enter { .. } => v.apply_items(cx),
            FieldEvent::Escape => v.close_items(cx),
            _ => {}
        });
        self.focus_next = Some(search.focus_handle(cx));
        self.pivots.items = Some(ItemMenu {
            fields,
            field,
            pos,
            search,
            items: Vec::new(),
            names: Vec::new(),
            on: Vec::new(),
            listed: Vec::new(),
            _watch: watch,
        });
        self.list_items(field);
        self.done(cx);
    }

    /// Fills the open list with the items of a field.
    fn list_items(&mut self, field: usize) {
        let date1904 = self.book.workbook().date1904;
        let Some(p) = self.book.pivot_of(self.sheet, self.sel.active) else {
            return;
        };
        let items = p.labels(field, date1904);
        let on = items.iter().map(|i| p.shows(field, &i.value)).collect();
        if let Some(m) = &mut self.pivots.items {
            m.names = items.iter().map(|i| label(i, date1904)).collect();
            m.listed = (0..items.len()).collect();
            m.field = field;
            m.items = items;
            m.on = on;
        }
    }

    fn close_items(&mut self, cx: &mut Context<Self>) {
        self.pivots.items = None;
        self.focus_next = Some(self.focus.clone());
        self.done(cx);
    }

    fn apply_items(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.pivots.items.take() else {
            return;
        };
        // What the search found is what is wanted.
        let search = m.listed.len() < m.items.len();
        let kept: std::collections::HashSet<usize> =
            m.listed.iter().copied().filter(|&i| m.on[i]).collect();
        let shows = |i: usize| kept.contains(&i) || (!search && m.on[i]);
        if !(0..m.items.len()).any(shows) {
            self.message = Some("At least one item must show".into());
            self.pivots.items = Some(m);
            return cx.notify();
        }
        let hidden = (0..m.items.len()).filter(|i| !shows(*i));
        let hidden: Vec<CellValue> = hidden.map(|i| m.items[i].value.clone()).collect();
        let (field, count) = (m.field, m.items.len());
        self.focus_next = Some(self.focus.clone());
        self.edit_pivot("Choose items", cx, |p, date1904| {
            p.show_only(field, hidden, count, date1904);
        });
    }

    fn sort_items(&mut self, sort: PivotSort, cx: &mut Context<Self>) {
        let Some(m) = self.pivots.items.take() else {
            return;
        };
        self.focus_next = Some(self.focus.clone());
        self.edit_pivot("Sort", cx, |p, _| {
            p.fields[m.field].sort = sort;
            p.fields[m.field].order.clear();
        });
    }

    fn check_items(&mut self, places: &[usize], cx: &mut Context<Self>) {
        if let Some(m) = &mut self.pivots.items {
            let all = places.iter().all(|&i| m.on[i]);
            for &i in places {
                m.on[i] = !all;
            }
        }
        cx.notify();
    }

    pub(crate) fn render_items(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let m = self.pivots.items.as_ref()?;
        let p = self.active_pivot()?;
        let item = |id: SharedString, label: SharedString, on: bool| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .when(on, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                .child(label)
        };
        // Several fields share the button.
        let fields = m.fields.iter().filter(|_| m.fields.len() > 1).map(|&f| {
            let name = p.fields[f].shown_name().to_owned();
            div()
                .id(("pivot-field", f))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .cursor_pointer()
                .when(f == m.field, |d| d.bg(rgb(theme::HEADER_ACTIVE)))
                .child(SharedString::from(name))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.list_items(f);
                    cx.notify();
                }))
        });
        let fields: Vec<_> = fields.collect();
        let on_axis = !p.filters.contains(&m.field);
        let now = p.fields[m.field].sort;
        let mut sorts: Vec<(String, PivotSort)> = Vec::new();
        if on_axis {
            let by = |descending, by_value| PivotSort {
                descending,
                by_value,
            };
            sorts.push(("Sort A to Z, smallest first".into(), by(false, None)));
            sorts.push(("Sort Z to A, largest first".into(), by(true, None)));
            for (i, v) in p.values.iter().enumerate().take(4) {
                sorts.push((format!("Largest {} first", v.name), by(true, Some(i))));
            }
        }
        let sorts = sorts.into_iter().enumerate().map(|(i, (name, sort))| {
            item(format!("pivot-sort-{i}").into(), name.into(), sort == now)
                .on_click(cx.listener(move |v, _, _, cx| v.sort_items(sort, cx)))
        });
        let sorts: Vec<_> = sorts.collect();
        let all = m.listed.iter().all(|&i| m.on[i]);
        let view = cx.entity();
        let list = uniform_list("pivot-items", m.listed.len(), move |range, _, cx| {
            let Some(m) = &view.read(cx).pivots.items else {
                return Vec::new();
            };
            let lines = range.filter_map(|n| {
                let i = *m.listed.get(n)?;
                let view = view.clone();
                let line = div()
                    .id(("pivot-item", n))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(ROW))
                    .px_2()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::RIBBON)))
                    .child(check_box(m.on[i]))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(SharedString::from(m.names[i].clone())),
                    )
                    .on_click(move |_, _, cx| view.update(cx, |v, cx| v.check_items(&[i], cx)));
                Some(line)
            });
            lines.collect()
        })
        .h(px((m.listed.len() as f32 * ROW).clamp(ROW, 240.0)));
        let listed = m.listed.clone();
        let found = m.listed.len() < m.items.len();
        let body = popup()
            .w(px(270.))
            .when(!fields.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap_1().p_1().children(fields))
            })
            .children(sorts)
            .child(div().p_1().child(m.search.clone()))
            .child(
                div()
                    .id("pivot-items-all")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(ROW))
                    .px_2()
                    .cursor_pointer()
                    .child(check_box(all))
                    .child(match found {
                        true => "All that match the search",
                        false => "All",
                    })
                    .on_click(cx.listener(move |v, _, _, cx| v.check_items(&listed, cx))),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .p_1()
                    .child(
                        button("pivot-items-cancel", "Cancel", false)
                            .on_click(cx.listener(|v, _, _, cx| v.close_items(cx))),
                    )
                    .child(
                        button("pivot-items-ok", "OK", true)
                            .on_click(cx.listener(|v, _, _, cx| v.apply_items(cx))),
                    ),
            )
            .on_mouse_down_out(cx.listener(|v, _, _: &mut Window, cx| {
                v.pivots.items = None;
                cx.notify();
            }));
        Some(deferred(anchored().position(m.pos).snap_to_window().child(body)).with_priority(1))
    }
}

/// What a button of a pivot table shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PivotMark {
    Box {
        folded: bool,
    },
    /// Opens the list of items; `true` when some are left out.
    Arrow(bool),
}

fn label(item: &PivotItem, date1904: bool) -> String {
    let text = show(&item.label, &item.format, date1904).text;
    text.unwrap_or_default().replace(['\r', '\n'], " ")
}

/// About ten groups, of 1, 2 or 5 times a power of ten.
fn nice_step(min: f64, max: f64) -> f64 {
    let wide = (max - min) / 10.0;
    if !(wide.is_finite() && wide > 0.0) {
        return 1.0;
    }
    let power = 10f64.powf(wide.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0].map(|n| n * power);
    steps.into_iter().find(|s| *s >= wide).unwrap_or(power)
}

/// Where the pivot table reads: the name of a table, or cells with their
/// sheet.
fn source_of(book: &Book, sheet: usize, typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_start_matches('=');
    let mut tables = book.workbook().sheets.iter().flat_map(|s| &s.tables);
    if let Some(t) = tables.find(|t| ed_model::sheet::same_name(&t.name, typed)) {
        return Ok(t.name.clone());
    }
    match book.cells_named(sheet, typed) {
        Some((sheet, r)) => Ok(book.source_address(sheet, r)),
        None => Err("Enter the cells with the data, such as A1:D20, or the name of a table".into()),
    }
}

type Again = Box<dyn FnOnce(&mut SheetView, &mut Context<SheetView>)>;

/// Asks before other cells are written over.
struct Covers {
    again: std::cell::RefCell<Option<Again>>,
}

impl Dialog for Covers {
    fn title(&self) -> SharedString {
        "Write over other cells?".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new(
            "The pivot table grows into cells that hold something. What is in them would be lost.",
            [],
        )]
    }

    fn confirm(&self) -> &'static str {
        "Write over them"
    }

    fn apply(
        &self,
        view: &mut SheetView,
        _: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        if let Some(again) = self.again.borrow_mut().take() {
            again(view, cx);
        }
        Ok(())
    }
}

struct NewPivot;

impl Dialog for NewPivot {
    fn title(&self) -> SharedString {
        "New pivot table".into()
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let place = match chosen(controls, 1) {
            0 => vec![1],
            _ => vec![1, 2],
        };
        vec![
            Row::new("Data", [0]),
            Row::new("Place", place),
            Row::new(
                "The first row of the data must hold the names of the columns.",
                [],
            ),
        ]
    }

    fn confirm(&self) -> &'static str {
        "Create"
    }

    fn ranges(&self) -> &'static [usize] {
        &[0, 2]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let source = source_of(&view.book, view.sheet, &text(controls, 0, cx))?;
        let place = match chosen(controls, 1) {
            0 => PivotPlace::NewSheet(view.sheet),
            _ => {
                let typed = text(controls, 2, cx);
                let cells = view.book.cells_named(view.sheet, typed.trim());
                let (sheet, r) = cells.ok_or("Enter the cell it begins in, such as H3")?;
                PivotPlace::At(sheet, r.top_left())
            }
        };
        let made = view.book.create_pivot(&source, place);
        let (sheet, id) = made.map_err(|e| short_message(&e))?;
        view.show_new_pivot(sheet, id, cx);
        Ok(())
    }
}

struct PivotSource {
    id: u32,
}

impl Dialog for PivotSource {
    fn title(&self) -> SharedString {
        "Data of the pivot table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("Data", [0])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let source = source_of(&view.book, view.sheet, &text(controls, 0, cx))?;
        let done = view.book.move_pivot_source(view.sheet, self.id, &source);
        done.map_err(|e| short_message(&e))?;
        view.after_book_change(cx);
        Ok(())
    }
}

struct PivotName;

impl Dialog for PivotName {
    fn title(&self) -> SharedString {
        "Name of the pivot table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![Row::new("Name", [0])]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let name = text(controls, 0, cx).trim().to_owned();
        if name.is_empty() {
            return Err("Enter a name".into());
        }
        view.look_of_pivot(cx, |p| p.name = name);
        Ok(())
    }
}

struct GroupDates {
    field: usize,
}

impl Dialog for GroupDates {
    fn title(&self) -> SharedString {
        "Group the dates by".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        ["Days", "Months", "Quarters", "Years"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| Row::new(name, [i]))
            .collect()
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let units = [
            PivotGroup::Days,
            PivotGroup::Months,
            PivotGroup::Quarters,
            PivotGroup::Years,
        ];
        let units = units.into_iter().enumerate();
        let units: Vec<PivotGroup> = units
            .filter(|(i, _)| checked(controls, *i))
            .map(|(_, u)| u)
            .collect();
        let field = self.field;
        view.edit_pivot("Group", cx, |p, date1904| {
            regroup(p, field, &units, date1904)
        });
        Ok(())
    }
}

struct GroupNumbers {
    field: usize,
}

impl Dialog for GroupNumbers {
    fn title(&self) -> SharedString {
        "Group the numbers".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("In steps of", [0]),
            Row::new("Beginning at", [1]),
            Row::new("Ending at", [2]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let number = |i: usize| {
            let typed = text(controls, i, cx);
            let typed = crate::dates::western_digits(typed.trim());
            match typed.is_empty() {
                true => Ok(None),
                false => match typed.parse::<f64>() {
                    Ok(n) if n.is_finite() => Ok(Some(n)),
                    _ => Err(format!("{typed} is not a number")),
                },
            }
        };
        let step = number(0)?.filter(|n| *n > 0.0);
        let step = step.ok_or("Enter how large a step is, more than 0")?;
        let (start, end) = (number(1)?, number(2)?);
        if start.zip(end).is_some_and(|(a, b)| a >= b) {
            return Err("The end must be more than the beginning".into());
        }
        let group = PivotGroup::Steps { start, end, step };
        let field = self.field;
        view.edit_pivot("Group", cx, |p, date1904| {
            regroup(p, field, &[group], date1904)
        });
        Ok(())
    }
}

struct ValueSettings {
    value: usize,
}

impl Dialog for ValueSettings {
    fn title(&self) -> SharedString {
        "Value of the pivot table".into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        vec![
            Row::new("Name", [0]),
            Row::new("Work out", [1]),
            Row::new("Show as", [2]),
            Row::new("Look of numbers", [3]),
        ]
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let name = text(controls, 0, cx).trim().to_owned();
        let i = self.value;
        let Some(p) = view.active_pivot() else {
            return Ok(());
        };
        if name.is_empty() {
            return Err("Enter a name".into());
        }
        let now = p.values.get(i).map(|v| v.name.clone()).unwrap_or_default();
        if name != now && free_name(p, i, &name) != name {
            return Err("A column or another value has this name already".into());
        }
        let summary = SUMMARIES[chosen(controls, 1).min(SUMMARIES.len() - 1)].1;
        let shown = SHOW_AS[chosen(controls, 2).min(SHOW_AS.len() - 1)].1;
        let format = FORMATS.get(chosen(controls, 3)).map(|f| f.1.to_owned());
        view.edit_pivot("Value settings", cx, |p, _| {
            set_summary(p, i, summary);
            if let Some(v) = p.values.get_mut(i) {
                v.show = shown;
                if name != now {
                    v.name = name;
                }
                if let Some(format) = format {
                    v.number_format = (!format.is_empty()).then_some(format);
                }
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round_numbers() {
        assert_eq!(nice_step(0.0, 100.0), 10.0);
        assert_eq!(nice_step(3.0, 47.0), 5.0);
        assert_eq!(nice_step(0.0, 1.4), 0.2);
        assert_eq!(nice_step(5.0, 5.0), 1.0);
    }
}
