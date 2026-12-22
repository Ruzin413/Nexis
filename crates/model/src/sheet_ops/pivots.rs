//! Pivot tables: what a user does to them, as operations.
//!
//! The results are ordinary cells. [`update_pivot`] works them out from the
//! records and gives the operations that write them.

use std::collections::HashMap;
use std::sync::Arc;

use super::tables::Refusal;
use super::{MAX_COLS, MAX_ROWS, SheetOp};
use crate::sheet::{
    Cell, CellRange, CellRef, CellValue, HAlign, LineKind, Pivot, PivotAxis, PivotCache,
    PivotField, PivotGroup, PivotLayout, PivotLine, PivotValue, SheetPart, ShowAs, Style, StyleId,
    Summary, Workbook, free_name, same_name,
};

mod calc;
mod edit;
mod items;
mod lines;
mod source;

pub use edit::{PivotArea, PivotItem, PivotRecords, PivotSpot};
use items::Items;

/// Gives the text a number has with a number format, for names such as
/// `2026-01-05 Total`. The last argument tells that dates count from 1904.
pub type ShowFn = fn(&CellValue, &str, bool) -> String;

/// A cell of a pivot table, counted from its top left corner.
struct Out {
    row: u32,
    col: u32,
    value: CellValue,
    format: String,
    /// For the labels of rows in the compact form, how deep they are.
    indent: Option<u32>,
}

/// The operations that write a pivot table.
#[derive(Clone, Debug)]
pub struct PivotUpdate {
    pub ops: Vec<SheetOp>,
    /// Cells with content that are not the pivot table's would be lost. Excel
    /// asks before it does that.
    pub overwrites: bool,
}

const NOT_THERE: Refusal = "The pivot table is not there any more.";

/// The number format of shares of a total.
const PERCENT: &str = "0.00%";

impl PivotField {
    pub fn shown_name(&self) -> &str {
        self.caption.as_deref().unwrap_or(&self.name)
    }
}

impl PivotValue {
    fn format(&self) -> &str {
        match (&self.number_format, self.show) {
            (Some(f), _) => f,
            (None, ShowAs::Value) => "",
            (None, _) => PERCENT,
        }
    }
}

impl Summary {
    /// How Excel names a value: `Sum of Amount`.
    pub fn label(self) -> &'static str {
        match self {
            Summary::Sum => "Sum",
            Summary::Count | Summary::CountNumbers => "Count",
            Summary::Average => "Average",
            Summary::Max => "Max",
            Summary::Min => "Min",
            Summary::Product => "Product",
            Summary::StdDev => "StdDev",
            Summary::StdDevP => "StdDevp",
            Summary::Var => "Var",
            Summary::VarP => "Varp",
        }
    }
}

impl Pivot {
    /// Adds a field to the values: a sum, or a count when it has no numbers
    /// or something else among them.
    pub fn add_value(&mut self, field: usize) {
        let Some(f) = self.fields.get(field) else {
            return;
        };
        let items = self
            .cache
            .columns
            .get(f.base.unwrap_or(field))
            .map(|c| &c.items);
        let mut some = false;
        let numbers = items.is_some_and(|items| {
            items.iter().all(|v| match v {
                CellValue::Number(_) => {
                    some = true;
                    true
                }
                v => *v == CellValue::Empty,
            })
        });
        let summary = if numbers && some {
            Summary::Sum
        } else {
            Summary::Count
        };
        let name = format!("{} of {}", summary.label(), f.name);
        let name = free_name(&name, |n| self.values.iter().any(|v| same_name(&v.name, n)));
        self.values.push(PivotValue {
            field,
            name,
            summary,
            show: ShowAs::Value,
            number_format: None,
        });
    }

    /// Whether the grouping of a field fits its values: dates or numbers, and
    /// blank cells.
    pub fn can_group(&self, field: usize, date1904: bool) -> bool {
        let Some(f) = self.fields.get(field) else {
            return false;
        };
        let column = self.cache.columns.get(f.base.unwrap_or(field));
        let fits = |v: &CellValue| match (v, f.group) {
            (CellValue::Empty, _) => true,
            (CellValue::Number(_), PivotGroup::Steps { .. }) => true,
            (CellValue::Number(n), _) => items::date(*n, date1904).is_some(),
            _ => false,
        };
        f.group == PivotGroup::None || column.is_none_or(|c| c.items.iter().all(fits))
    }

    /// All groups a grouped field can have, in order, with their names, as
    /// files list them: before the first, the groups, and after the last.
    pub fn groups(&self, field: usize, date1904: bool) -> Vec<(CellValue, String)> {
        items::groups(self, field, date1904)
    }

    /// All items of a field in the order they are shown in, without regard
    /// to a descending order or one by values.
    pub fn items(&self, field: usize, date1904: bool) -> Vec<CellValue> {
        match field < self.fields.len() {
            true => Items::of(self, field, date1904).values,
            false => Vec::new(),
        }
    }

    /// The fields that group the dates of `field`, one for each of `units`,
    /// such as `Years (Date)`. Fields that are there already are kept, others
    /// of this field are taken out. Returns their places, in the order given.
    pub fn group_dates(&mut self, field: usize, units: &[PivotGroup]) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for i in (0..self.fields.len()).rev() {
            let f = &self.fields[i];
            if f.base == Some(field) && !units.contains(&f.group) {
                self.remove_field(i);
            }
        }
        for unit in units {
            let word = match unit {
                PivotGroup::Days => "Days",
                PivotGroup::Months => "Months",
                PivotGroup::Quarters => "Quarters",
                PivotGroup::Years => "Years",
                PivotGroup::None | PivotGroup::Steps { .. } => continue,
            };
            let there = |f: &PivotField| f.base == Some(field) && f.group == *unit;
            if let Some(i) = self.fields.iter().position(there) {
                out.push(i);
                continue;
            }
            let Some(base) = self.fields.get(field) else {
                break;
            };
            let name = format!("{word} ({})", base.name);
            let taken = |n: &str| self.fields.iter().any(|f| same_name(&f.name, n));
            let new = PivotField {
                name: free_name(&name, taken),
                group: *unit,
                base: Some(field),
                ..PivotField::default()
            };
            out.push(self.fields.len());
            self.fields.push(new);
        }
        out
    }

    /// Takes a field out of everything.
    fn remove_field(&mut self, field: usize) {
        self.fields.remove(field);
        let to = |f: usize| match f {
            f if f == field => None,
            f => Some(f - usize::from(f > field)),
        };
        self.move_fields(to);
        for f in &mut self.fields {
            f.base = f.base.and_then(to);
        }
    }

    /// Follows fields that have another place in the list, or none.
    fn move_fields(&mut self, to: impl Fn(usize) -> Option<usize>) {
        for axis in [&mut self.rows, &mut self.cols] {
            axis.retain_mut(|a| match a {
                PivotAxis::Values => true,
                PivotAxis::Field(f) => match to(*f) {
                    Some(new) => {
                        *f = new;
                        true
                    }
                    None => false,
                },
            });
        }
        self.filters = self.filters.iter().filter_map(|f| to(*f)).collect();
        let before = self.values.len();
        self.values.retain_mut(|v| match to(v.field) {
            Some(new) => {
                v.field = new;
                true
            }
            None => false,
        });
        if self.values.len() != before {
            for f in &mut self.fields {
                f.sort.by_value = None;
            }
        }
    }

    /// Takes the records as they are now. Fields follow their columns by
    /// name; those of columns that are gone go too.
    fn take(&mut self, names: &[String], cache: Arc<PivotCache>) {
        self.cache = cache;
        let old = std::mem::take(&mut self.fields);
        let place = |n: &str| names.iter().position(|m| same_name(m, n));
        let mut fields: Vec<PivotField> = names
            .iter()
            .map(|name| PivotField {
                name: name.clone(),
                ..PivotField::default()
            })
            .collect();
        let mut to = vec![None; old.len()];
        for (i, mut f) in old.iter().cloned().enumerate() {
            match f.base {
                None => {
                    if let Some(new) = place(&f.name) {
                        f.name.clone_from(&names[new]);
                        fields[new] = f;
                        to[i] = Some(new);
                    }
                }
                Some(base) => {
                    f.base = old.get(base).and_then(|b| place(&b.name));
                    if f.base.is_some() {
                        to[i] = Some(fields.len());
                        fields.push(f);
                    }
                }
            }
        }
        self.fields = fields;
        self.move_fields(|f| to.get(f).copied().flatten());
    }

    /// What a cell above the table says about a filter.
    fn choice(&self, field: usize, items: &Items) -> (CellValue, String) {
        let f = &self.fields[field];
        let text = |s: &str| (CellValue::Text(s.to_owned()), String::new());
        if let Some(c) = &f.chosen {
            let i = items.values.iter().position(|v| items::same_item(v, c));
            let label = i.map(|i| items.labels[i].clone());
            return (label.unwrap_or_else(|| c.clone()), items.format.clone());
        }
        match f.hidden.is_empty() {
            true => text("(All)"),
            false => text("(Multiple Items)"),
        }
    }
}

/// A pivot table of `source` without any fields, for a user to fill. It is
/// not in the workbook until it goes through [`update_pivot`].
pub fn new_pivot(wb: &Workbook, source: &str, at: CellRef) -> Result<Pivot, Refusal> {
    let (names, cache) = source::read(wb, source)?;
    let all = || wb.sheets.iter().flat_map(|s| &s.pivots);
    let name = (1..).map(|i: u32| format!("PivotTable{i}"));
    let mut name = name.skip_while(|n| all().any(|p| same_name(&p.name, n)));
    let mut pivot = Pivot {
        id: all().map(|p| p.id).max().unwrap_or(0).saturating_add(1),
        name: name.next().unwrap_or_default(),
        range: CellRange {
            top: at.row,
            left: at.col,
            bottom: at.row,
            right: at.col,
        },
        source: source.to_owned(),
        row_total: true,
        col_total: true,
        style: Some("PivotStyleLight16".to_owned()),
        row_headers: true,
        col_headers: true,
        ..Pivot::default()
    };
    pivot.take(&names, Arc::new(cache));
    Ok(pivot)
}

/// Reads the records again and works out the pivot table anew. Pivot tables
/// of the same data share the records Excel keeps for them, so refresh all
/// of them together: [`refresh_all`].
pub fn refresh_pivot(
    wb: &Workbook,
    sheet: usize,
    id: u32,
    show: ShowFn,
) -> Result<PivotUpdate, Refusal> {
    let mut pivot = found(wb, sheet, id)?.clone();
    let (names, cache) = source::read(wb, &pivot.source)?;
    pivot.take(&names, Arc::new(cache));
    update_pivot(wb, sheet, pivot, show)
}

/// Refreshes every pivot table that can be, sheet by sheet. What was refused
/// is told by the name of the pivot table.
pub fn refresh_all(wb: &Workbook, show: ShowFn) -> (PivotUpdate, Vec<(String, Refusal)>) {
    use crate::history::Document;
    let mut refused = Vec::new();
    let mut all = PivotUpdate {
        ops: Vec::new(),
        overwrites: false,
    };
    let mut wb = wb.clone();
    let mut caches: HashMap<String, (Vec<String>, Arc<PivotCache>)> = HashMap::new();
    for sheet in 0..wb.sheets.len() {
        for i in 0..wb.sheets[sheet].pivots.len() {
            let mut pivot = wb.sheets[sheet].pivots[i].clone();
            let name = pivot.name.clone();
            let mut refresh = || {
                if !caches.contains_key(&pivot.source) {
                    let (names, cache) = source::read(&wb, &pivot.source)?;
                    caches.insert(pivot.source.clone(), (names, Arc::new(cache)));
                }
                let (names, cache) = &caches[&pivot.source];
                pivot.take(names, cache.clone());
                update_pivot(&wb, sheet, pivot, show)
            };
            match refresh() {
                Ok(update) => {
                    // The next one needs to see what this one wrote.
                    if update.ops.iter().all(|op| wb.apply(op).is_ok()) {
                        all.overwrites |= update.overwrites;
                        all.ops.extend(update.ops);
                    }
                }
                Err(why) => refused.push((name, why)),
            }
        }
    }
    (all, refused)
}

fn found(wb: &Workbook, sheet: usize, id: u32) -> Result<&Pivot, Refusal> {
    let pivots = wb.sheets.get(sheet).map(|s| &s.pivots).ok_or(NOT_THERE)?;
    pivots.iter().find(|p| p.id == id).ok_or(NOT_THERE)
}

/// Writes `pivot` in place of the one with its id, or as a new one, with the
/// records it has. `pivot.range` gives its top left corner.
pub fn update_pivot(
    wb: &Workbook,
    sheet: usize,
    mut pivot: Pivot,
    show: ShowFn,
) -> Result<PivotUpdate, Refusal> {
    if pivot.locked.is_some() {
        return Err("The pivot table uses something that cannot be calculated here.");
    }
    let s = wb.sheets.get(sheet).ok_or(NOT_THERE)?;
    if s.pivots
        .iter()
        .any(|p| p.id != pivot.id && same_name(&p.name, &pivot.name))
    {
        return Err("There is a pivot table with this name on the sheet.");
    }
    let old = s.pivots.iter().position(|p| p.id == pivot.id);
    let before = old.map(|i| s.pivots[i].full_range());
    // Filters need their rows above the table, and a blank one.
    let count = pivot.filters.len() as u32;
    if count > 0 {
        pivot.range.top = pivot.range.top.max(count + 1);
    }
    pivot.range.bottom = pivot.range.top;
    pivot.range.right = pivot.range.left;
    let (layout, mut cells) = work_out(&pivot, wb.date1904, show)?;
    let end = |n: usize, header: u32| header.saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
    let (rows, cols) = (
        end(layout.rows.len(), layout.header_rows).max(1),
        end(layout.cols.len(), layout.header_cols).max(1),
    );
    pivot.range.bottom = pivot.range.top.saturating_add(rows - 1);
    pivot.range.right = pivot.range.left.saturating_add(cols - 1);
    pivot.layout = Arc::new(layout);
    if pivot.range.bottom >= MAX_ROWS || pivot.full_range().right >= MAX_COLS {
        return Err("The pivot table does not fit on the sheet.");
    }
    let full = pivot.full_range();
    let others = s.pivots.iter().filter(|p| p.id != pivot.id);
    if others.map(Pivot::full_range).any(|r| r.intersects(&full)) {
        return Err("A pivot table cannot overlap another pivot table.");
    }
    if s.tables.iter().any(|t| t.range.intersects(&full)) {
        return Err("A pivot table cannot overlap a table.");
    }
    if s.merges.iter().any(|m| m.intersects(&full)) {
        return Err("A pivot table cannot cover merged cells.");
    }
    if let Some(range) = pivot.filter_range() {
        for (i, f) in pivot.filters.iter().enumerate() {
            let item = Items::of(&pivot, *f, wb.date1904);
            let (choice, format) = pivot.choice(*f, &item);
            let name = CellValue::Text(pivot.fields[*f].shown_name().to_owned());
            // Counted from the corner of the table, upwards.
            let row = (range.top + i as u32).wrapping_sub(pivot.range.top);
            for (col, value, format) in [(0, name, String::new()), (1, choice, format)] {
                cells.push(Out {
                    row,
                    col,
                    value,
                    format,
                    indent: None,
                });
            }
        }
    }

    let mut styles = Styles::new(wb);
    let looks = old.map(|i| Followed::new(&s.pivots[i], &pivot));
    let followed = |row, col| {
        let from = looks.as_ref()?.place(row, col)?;
        s.cells.get(&from).map(|c| c.style)
    };
    let mut new: HashMap<CellRef, Cell> = HashMap::with_capacity(cells.len());
    for c in cells {
        let at = CellRef {
            row: pivot.range.top.wrapping_add(c.row),
            col: pivot.range.left + c.col,
        };
        let before = followed(c.row, c.col).filter(|b| *b != StyleId::default());
        let style = before.unwrap_or_else(|| styles.of(c.format, c.indent));
        let cell = Cell {
            value: c.value,
            style,
            ..Cell::default()
        };
        new.insert(at, cell);
    }

    let mut set = Vec::new();
    let mut overwrites = false;
    let rows = before.map_or((full.top, full.bottom), |b| {
        (full.top.min(b.top), full.bottom.max(b.bottom))
    });
    let from = CellRef {
        row: rows.0,
        col: 0,
    };
    let to = CellRef {
        row: rows.1,
        col: MAX_COLS,
    };
    for (at, cell) in s.cells.range(from..=to) {
        let own = before.is_some_and(|b| b.contains(*at));
        if !own && !full.contains(*at) {
            continue;
        }
        let blank = cell.formula.is_none() && cell.value == CellValue::Empty;
        overwrites |= !own && !blank;
        match new.get(at) {
            Some(c) if c == cell => {
                new.remove(at);
            }
            Some(_) => {}
            None if own || !blank => {
                // A blank cell of the pivot table keeps its formatting too.
                let (row, col) = (
                    at.row.wrapping_sub(pivot.range.top),
                    at.col.wrapping_sub(pivot.range.left),
                );
                let style = followed(row, col).filter(|_| own && full.contains(*at));
                let style = style.filter(|s| *s != StyleId::default());
                let cell_now = style.map(|style| Cell {
                    style,
                    ..Cell::default()
                });
                if cell_now.as_ref() != Some(cell) {
                    set.push((*at, cell_now));
                }
            }
            None => {}
        }
    }
    set.extend(new.into_iter().map(|(at, c)| (at, Some(c))));
    set.sort_unstable_by_key(|(at, _)| *at);

    let mut ops: Vec<SheetOp> = styles.new.into_iter().map(SheetOp::AddStyle).collect();
    let set = set.into_iter();
    ops.extend(set.map(|(at, cell)| SheetOp::SetCell { sheet, at, cell }));
    let mut pivots = s.pivots.clone();
    match old {
        Some(i) => pivots[i] = pivot,
        None => pivots.push(pivot),
    }
    let part = SheetPart::Pivots(pivots);
    ops.push(SheetOp::SetPart { sheet, part });
    Ok(PivotUpdate { ops, overwrites })
}

/// Takes a pivot table and its results off the sheet.
pub fn remove_pivot(wb: &Workbook, sheet: usize, id: u32) -> Result<Vec<SheetOp>, Refusal> {
    let range = found(wb, sheet, id)?.full_range();
    let s = &wb.sheets[sheet];
    let from = CellRef {
        row: range.top,
        col: 0,
    };
    let to = CellRef {
        row: range.bottom,
        col: MAX_COLS,
    };
    let cells = s
        .cells
        .range(from..=to)
        .filter(|(at, _)| range.contains(**at));
    let clear = |at: CellRef| SheetOp::SetCell {
        sheet,
        at,
        cell: None,
    };
    let mut ops: Vec<SheetOp> = cells.map(|(at, _)| clear(*at)).collect();
    let mut pivots = s.pivots.clone();
    pivots.retain(|p| p.id != id);
    let part = SheetPart::Pivots(pivots);
    ops.push(SheetOp::SetPart { sheet, part });
    Ok(ops)
}

/// Works out the lines and cells of a pivot table from its records.
fn work_out(
    pivot: &Pivot,
    date1904: bool,
    show: ShowFn,
) -> Result<(PivotLayout, Vec<Out>), Refusal> {
    let rows = pivot.cache.records;
    if !pivot.is_valid() || pivot.cache.columns.iter().any(|c| c.index.len() != rows) {
        return Err("The pivot table is damaged.");
    }
    if (0..pivot.fields.len()).any(|f| !pivot.can_group(f, date1904)) {
        return Err("Only a column of dates or of numbers can be grouped.");
    }
    let axis = pivot.rows.iter().chain(&pivot.cols);
    let axis = axis.filter_map(|a| match a {
        PivotAxis::Field(f) => Some(*f),
        PivotAxis::Values => None,
    });
    let mut items = HashMap::new();
    for f in axis.chain(pivot.filters.iter().copied()) {
        if items.contains_key(&f) {
            return Err("A field can only stand in one place besides the values.");
        }
        items.insert(f, Items::of(pivot, f, date1904));
    }
    let results = calc::Results::of(pivot, &items);
    Ok(lines::lay_out(pivot, &items, &results, date1904, show))
}

/// The styles that the cells need.
struct Styles<'a> {
    wb: &'a Workbook,
    new: Vec<Style>,
    known: HashMap<(String, Option<u32>), StyleId>,
}

impl Styles<'_> {
    fn new(wb: &Workbook) -> Styles<'_> {
        Styles {
            wb,
            new: Vec::new(),
            known: HashMap::new(),
        }
    }

    fn of(&mut self, format: String, indent: Option<u32>) -> StyleId {
        if format.is_empty() && indent.is_none() {
            return StyleId::default();
        }
        let key = (format, indent);
        if let Some(id) = self.known.get(&key) {
            return *id;
        }
        let mut style = self.wb.styles.first().cloned().unwrap_or_default();
        if !key.0.is_empty() {
            style.number_format.clone_from(&key.0);
        }
        if let Some(indent) = indent {
            style.h_align = HAlign::Left;
            style.indent = indent;
        }
        let id = self.wb.styles.iter().position(|s| *s == style);
        let id = id.unwrap_or_else(|| {
            self.new.push(style);
            self.wb.styles.len() + self.new.len() - 1
        });
        let id = StyleId(id as u32);
        self.known.insert(key, id);
        id
    }
}

/// Finds where a row and a column of a pivot table were before, so that
/// what the user formatted keeps its look wherever it goes.
struct Followed {
    top: u32,
    left: u32,
    rows: Vec<Option<u32>>,
    cols: Vec<Option<u32>>,
}

impl Followed {
    fn new(old: &Pivot, new: &Pivot) -> Followed {
        // With other fields the lines mean something else, and other values
        // have other formats.
        let same = old.form == new.form
            && old.rows == new.rows
            && old.cols == new.cols
            && old.values == new.values
            && old.layout.header_rows == new.layout.header_rows
            && old.layout.header_cols == new.layout.header_cols;
        let places = |old: &[PivotLine], new: &[PivotLine], header: u32| {
            if !same {
                return Vec::new();
            }
            let known: HashMap<LineKey, u32> =
                (header..).zip(old).map(|(i, l)| (key(l), i)).collect();
            let head = (0..header).map(Some);
            head.chain(new.iter().map(|l| known.get(&key(l)).copied()))
                .collect()
        };
        Followed {
            top: old.range.top,
            left: old.range.left,
            rows: places(&old.layout.rows, &new.layout.rows, old.layout.header_rows),
            cols: places(&old.layout.cols, &new.layout.cols, old.layout.header_cols),
        }
    }

    fn place(&self, row: u32, col: u32) -> Option<CellRef> {
        Some(CellRef {
            row: self.top + (*self.rows.get(row as usize)?)?,
            col: self.left + (*self.cols.get(col as usize)?)?,
        })
    }
}

type LineKey = (LineKind, u32, u32, Vec<items::Identity>);

fn key(line: &PivotLine) -> LineKey {
    let items = line.items.iter().map(items::Identity::of);
    (line.kind, line.level, line.value, items.collect())
}
