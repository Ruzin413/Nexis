//! What a user points at in a pivot table, and moving its fields about.

use std::collections::HashMap;

use super::items::{HIDDEN, Items, date, same_item};
use crate::sheet::{
    CellRef, CellValue, LineKind, Pivot, PivotAxis, PivotForm, PivotGroup, PivotLine,
};

/// The four places a field can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PivotArea {
    Filters,
    Columns,
    Rows,
    Values,
}

/// What a cell of a pivot table is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotSpot {
    /// A filter above the table: its name, or its choice.
    Filter {
        field: usize,
        choice: bool,
    },
    /// The name above the labels of the rows; the field, unless several
    /// share the column.
    RowNames(Option<PivotAxis>),
    ColumnNames(Option<PivotAxis>),
    /// The label of a line of `layout.rows`, and the place of its field on
    /// the axis.
    Row {
        line: usize,
        level: usize,
    },
    Column {
        line: usize,
        level: usize,
    },
    /// A result: the lines of the layout.
    Value {
        row: usize,
        column: usize,
    },
    Blank,
}

/// An item of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct PivotItem {
    pub value: CellValue,
    /// What stands for it in the table, and the number format of that.
    pub label: CellValue,
    pub format: String,
}

/// The records a result is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct PivotRecords {
    pub names: Vec<String>,
    /// The number format of each column.
    pub formats: Vec<String>,
    pub rows: Vec<Vec<CellValue>>,
}

/// The fields on an axis, without the place of the values.
fn fields(axis: &[PivotAxis]) -> impl Iterator<Item = usize> + '_ {
    axis.iter().filter_map(|a| match a {
        PivotAxis::Field(f) => Some(*f),
        PivotAxis::Values => None,
    })
}

impl Pivot {
    /// The axis as it is drawn: the values have a place only when there are
    /// several.
    fn shown_axis(&self, rows: bool) -> Vec<PivotAxis> {
        let several = self.values.len() > 1;
        let axis = if rows { &self.rows } else { &self.cols };
        let kept = axis.iter().filter(|a| several || **a != PivotAxis::Values);
        let mut out: Vec<PivotAxis> = kept.copied().collect();
        let has = |a: &[PivotAxis]| a.contains(&PivotAxis::Values);
        if !rows && several && !has(&self.rows) && !has(&out) {
            out.push(PivotAxis::Values);
        }
        out
    }

    /// What stands in a cell.
    pub fn spot(&self, at: CellRef) -> Option<PivotSpot> {
        if let Some(f) = self.filter_range().filter(|f| f.contains(at)) {
            let field = *self.filters.get((at.row - f.top) as usize)?;
            let choice = at.col > f.left;
            return Some(PivotSpot::Filter { field, choice });
        }
        if !self.range.contains(at) {
            return None;
        }
        let (row, col) = (at.row - self.range.top, at.col - self.range.left);
        let (head, side) = (self.layout.header_rows, self.layout.header_cols);
        let compact = self.form == PivotForm::Compact;
        let (rows, cols) = (self.shown_axis(true), self.shown_axis(false));
        let line = |lines: &[PivotLine], i: u32| (i as usize) < lines.len();
        Some(match (row >= head, col >= side) {
            (true, true) if line(&self.layout.rows, row - head) => PivotSpot::Value {
                row: (row - head) as usize,
                column: (col - side) as usize,
            },
            (true, false) if !rows.is_empty() => {
                let line = (row - head) as usize;
                let level = match (compact, self.layout.rows.get(line)) {
                    (_, None) => return Some(PivotSpot::Blank),
                    (true, Some(l)) => l.level as usize,
                    (false, Some(_)) => col as usize,
                };
                PivotSpot::Row { line, level }
            }
            (false, false) if row + 1 == head && !rows.is_empty() => match compact {
                true => PivotSpot::RowNames(rows.first().copied().filter(|_| rows.len() == 1)),
                false => PivotSpot::RowNames(rows.get(col as usize).copied()),
            },
            (false, true) if row == 0 && fields(&cols).next().is_some() => {
                match (compact, cols.get((col - side) as usize)) {
                    (true, _) if col == side => {
                        PivotSpot::ColumnNames(cols.first().copied().filter(|_| cols.len() == 1))
                    }
                    (false, Some(a)) => PivotSpot::ColumnNames(Some(*a)),
                    _ => PivotSpot::Blank,
                }
            }
            (false, true) if line(&self.layout.cols, col - side) => PivotSpot::Column {
                line: (col - side) as usize,
                level: (row.max(1) - 1) as usize,
            },
            _ => PivotSpot::Blank,
        })
    }

    /// The field and item a label is for.
    pub fn labelled(&self, spot: PivotSpot) -> Option<(usize, CellValue)> {
        let (axis, line, level) = match spot {
            PivotSpot::Row { line, level } => {
                (self.shown_axis(true), self.layout.rows.get(line)?, level)
            }
            PivotSpot::Column { line, level } => {
                (self.shown_axis(false), self.layout.cols.get(line)?, level)
            }
            _ => return None,
        };
        let Some(PivotAxis::Field(field)) = axis.get(level).copied() else {
            return None;
        };
        let place = fields(&axis[..level]).count();
        Some((field, line.items.get(place)?.clone()))
    }

    /// Whether a row or column begins a group that can be folded or opened,
    /// and if it is folded now.
    pub fn folds(&self, spot: PivotSpot) -> Option<bool> {
        let (rows, i, level) = match spot {
            PivotSpot::Row { line, level } => (true, line, level),
            PivotSpot::Column { line, level } => (false, line, level),
            _ => return None,
        };
        let lines = match rows {
            true => &self.layout.rows,
            false => &self.layout.cols,
        };
        let (axis, line) = (self.shown_axis(rows), lines.get(i)?);
        let inner = fields(axis.get(level + 1..)?).next().is_some();
        // Where groups have no line of their own, the first line in them has
        // their label.
        let own = match rows && self.form != PivotForm::Tabular {
            true => line.level as usize == level,
            false => {
                let depth = fields(axis.get(..=level)?).count();
                let before = i.checked_sub(1).and_then(|i| lines.get(i));
                let same = |b: &PivotLine| b.items.get(..depth) == line.items.get(..depth);
                line.items.len() >= depth && !before.is_some_and(same)
            }
        };
        let kind = matches!(line.kind, LineKind::Group | LineKind::Item);
        if !inner || !own || !kind {
            return None;
        }
        let (field, item) = self.labelled(spot)?;
        let folded = &self.fields[field].collapsed;
        Some(folded.iter().any(|c| same_item(c, &item)))
    }

    /// Folds the details of an item away, or shows them.
    pub fn fold(&mut self, field: usize, item: &CellValue, folded: bool) {
        let Some(f) = self.fields.get_mut(field) else {
            return;
        };
        f.collapsed.retain(|c| !same_item(c, item));
        if folded {
            f.collapsed.push(item.clone());
        }
    }

    /// The items of a field with what is shown for them, in ascending order.
    pub fn labels(&self, field: usize, date1904: bool) -> Vec<PivotItem> {
        if field >= self.fields.len() {
            return Vec::new();
        }
        let items = Items::of(self, field, date1904);
        let format = items.format;
        let pairs = items.values.into_iter().zip(items.labels);
        pairs
            .map(|(value, label)| PivotItem {
                value,
                label,
                format: format.clone(),
            })
            .collect()
    }

    /// Whether an item of a field shows.
    pub fn shows(&self, field: usize, item: &CellValue) -> bool {
        let Some(f) = self.fields.get(field) else {
            return false;
        };
        match &f.chosen {
            Some(c) if self.filters.contains(&field) => same_item(c, item),
            _ => !f.hidden.iter().any(|h| same_item(h, item)),
        }
    }

    /// Hides exactly these of the `count` items of a field.
    pub fn show_only(
        &mut self,
        field: usize,
        hidden: Vec<CellValue>,
        count: usize,
        date1904: bool,
    ) {
        let filter = self.filters.contains(&field);
        let shown = count.saturating_sub(hidden.len());
        let all = match filter && shown == 1 {
            true => self.items(field, date1904),
            false => Vec::new(),
        };
        let Some(f) = self.fields.get_mut(field) else {
            return;
        };
        let left = all
            .into_iter()
            .find(|v| !hidden.iter().any(|h| same_item(h, v)));
        match left {
            Some(only) => {
                f.chosen = Some(only);
                f.hidden.clear();
            }
            None => {
                f.chosen = None;
                f.hidden = hidden;
            }
        }
    }

    /// The records behind a result.
    pub fn records(&self, row: usize, column: usize, date1904: bool) -> Option<PivotRecords> {
        let lines = (self.layout.rows.get(row)?, self.layout.cols.get(column)?);
        let mut wanted: HashMap<usize, CellValue> = HashMap::new();
        for (axis, line) in [(&self.rows, lines.0), (&self.cols, lines.1)] {
            wanted.extend(fields(axis).zip(line.items.iter().cloned()));
        }
        let used = fields(&self.rows).chain(fields(&self.cols));
        let used = used.chain(self.filters.iter().copied());
        // For every field that decides, the values that may be there.
        let mut tests: Vec<(&[u32], Vec<bool>)> = Vec::new();
        for f in used {
            let items = Items::of(self, f, date1904);
            let only = wanted.get(&f);
            let fits = |rank: &u32| {
                *rank != HIDDEN
                    && only.is_none_or(|w| {
                        let item = items.values.get(*rank as usize);
                        item.is_some_and(|v| same_item(v, w))
                    })
            };
            let column = self.cache.columns.get(self.fields[f].base.unwrap_or(f))?;
            tests.push((&column.index, items.rank.iter().map(fits).collect()));
        }
        let fits = |record: &usize| {
            tests.iter().all(|(index, fits)| {
                let item = index.get(*record).map(|i| *i as usize);
                item.and_then(|i| fits.get(i)).copied().unwrap_or(false)
            })
        };
        let columns = &self.cache.columns;
        let value = |record: usize, c: &crate::sheet::CacheColumn| {
            let item = c.index.get(record).and_then(|i| c.items.get(*i as usize));
            item.cloned().unwrap_or_default()
        };
        let rows = (0..self.cache.records).filter(fits);
        Some(PivotRecords {
            names: self.fields[..columns.len().min(self.fields.len())]
                .iter()
                .map(|f| f.name.clone())
                .collect(),
            formats: columns.iter().map(|c| c.format.clone()).collect(),
            rows: rows
                .map(|r| columns.iter().map(|c| value(r, c)).collect())
                .collect(),
        })
    }

    // Moving fields

    pub fn uses(&self, field: usize) -> bool {
        let on = PivotAxis::Field(field);
        self.rows.contains(&on)
            || self.cols.contains(&on)
            || self.filters.contains(&field)
            || self.values.iter().any(|v| v.field == field)
    }

    /// Gives a field a place in an area, before what is at `index` now. It
    /// leaves the rows, columns or filters it was in; as a value it can be
    /// there again and again.
    pub fn put_field(&mut self, field: usize, area: PivotArea, index: usize, date1904: bool) {
        if field >= self.fields.len() {
            return;
        }
        if area == PivotArea::Values {
            self.add_value(field);
            if let Some(new) = self.values.pop() {
                let index = index.min(self.values.len());
                self.shift_values(|v| Some(v + usize::from(v >= index)));
                self.values.insert(index, new);
            }
            return self.tidy_values();
        }
        let on = PivotAxis::Field(field);
        let index = index - self.take_out(on, area, index);
        match area {
            PivotArea::Rows => self.rows.insert(index.min(self.rows.len()), on),
            PivotArea::Columns => self.cols.insert(index.min(self.cols.len()), on),
            _ => {
                self.filters.insert(index.min(self.filters.len()), field);
                return;
            }
        }
        // The choice of a filter is one item; elsewhere others are hidden.
        if let Some(only) = self.fields[field].chosen.take() {
            let mut hidden = self.items(field, date1904);
            hidden.retain(|v| !same_item(v, &only));
            self.fields[field].hidden = hidden;
        }
    }

    /// Moves the names of the values to the rows or the columns.
    pub fn put_values(&mut self, on_rows: bool, index: usize) {
        let area = match on_rows {
            true => PivotArea::Rows,
            false => PivotArea::Columns,
        };
        let index = index - self.take_out(PivotAxis::Values, area, index);
        let axis = if on_rows {
            &mut self.rows
        } else {
            &mut self.cols
        };
        axis.insert(index.min(axis.len()), PivotAxis::Values);
        self.tidy_values();
    }

    /// Takes a field off the axes and filters. Returns by how much that moves
    /// the place `index` in `area`.
    fn take_out(&mut self, what: PivotAxis, area: PivotArea, index: usize) -> usize {
        let mut moved = 0;
        for (a, axis) in [
            (PivotArea::Rows, &mut self.rows),
            (PivotArea::Columns, &mut self.cols),
        ] {
            if let Some(i) = axis.iter().position(|x| *x == what) {
                axis.remove(i);
                moved += usize::from(a == area && i < index);
            }
        }
        if let PivotAxis::Field(f) = what
            && let Some(i) = self.filters.iter().position(|x| *x == f)
        {
            self.filters.remove(i);
            moved += usize::from(area == PivotArea::Filters && i < index);
        }
        moved
    }

    /// Takes what is at a place of an area out.
    pub fn remove_at(&mut self, area: PivotArea, index: usize) {
        match area {
            PivotArea::Filters if index < self.filters.len() => {
                self.filters.remove(index);
            }
            PivotArea::Values if index < self.values.len() => {
                self.values.remove(index);
                self.shift_values(|v| match v {
                    v if v == index => None,
                    v => Some(v - usize::from(v > index)),
                });
            }
            PivotArea::Rows | PivotArea::Columns => {
                let axis = match area {
                    PivotArea::Rows => &mut self.rows,
                    _ => &mut self.cols,
                };
                if index < axis.len() && axis.remove(index) == PivotAxis::Values {
                    // Without a place for their names there are no values.
                    self.values.clear();
                    self.shift_values(|_| None);
                }
            }
            _ => {}
        }
        self.tidy_values();
    }

    /// Moves a value to another place among them.
    pub fn move_value(&mut self, from: usize, to: usize) {
        if from >= self.values.len() {
            return;
        }
        let to = (to - usize::from(from < to)).min(self.values.len() - 1);
        let value = self.values.remove(from);
        self.values.insert(to, value);
        self.shift_values(|v| {
            Some(match v {
                v if v == from => to,
                v => {
                    let v = v - usize::from(v > from);
                    v + usize::from(v >= to)
                }
            })
        });
    }

    /// Takes a field out everywhere.
    pub fn drop_field(&mut self, field: usize) {
        self.take_out(PivotAxis::Field(field), PivotArea::Rows, 0);
        while let Some(i) = self.values.iter().position(|v| v.field == field) {
            self.remove_at(PivotArea::Values, i);
        }
        self.tidy_values();
    }

    /// Puts a field where it most likely belongs: numbers are added up,
    /// dates become years and months in the rows, all else goes to the rows.
    pub fn place_field(&mut self, field: usize, date1904: bool) {
        let Some(f) = self.fields.get(field) else {
            return;
        };
        let column = self.cache.columns.get(f.base.unwrap_or(field));
        let Some(column) = column.filter(|_| f.group == PivotGroup::None) else {
            return self.put_field(field, PivotArea::Rows, usize::MAX, date1904);
        };
        let mut numbers = column.items.iter().filter_map(|v| match v {
            CellValue::Number(n) => Some(*n),
            _ => None,
        });
        let first = numbers.next();
        let all = column.items.iter();
        let all = all.fold(true, |all, v| {
            all && matches!(v, CellValue::Number(_) | CellValue::Empty)
        });
        let Some(first) = first.filter(|_| all) else {
            return self.put_field(field, PivotArea::Rows, usize::MAX, date1904);
        };
        if !column.has_dates() {
            return self.put_field(field, PivotArea::Values, usize::MAX, date1904);
        }
        let (min, max) = numbers.fold((first, first), |(a, b), n| (a.min(n), b.max(n)));
        let (from, to) = (date(min, date1904), date(max, date1904));
        let days = match (from, to) {
            (Some(a), Some(b)) if a.0 != b.0 => {
                vec![PivotGroup::Years, PivotGroup::Quarters, PivotGroup::Months]
            }
            (Some(a), Some(b)) if a.1 != b.1 => vec![PivotGroup::Months],
            _ => return self.put_field(field, PivotArea::Rows, usize::MAX, date1904),
        };
        for f in self.group_dates(field, &days) {
            self.put_field(f, PivotArea::Rows, usize::MAX, date1904);
        }
        // The days of the last months stay folded up in them.
        let groups = |f: &crate::sheet::PivotField| f.base == Some(field);
        for i in 0..self.fields.len() {
            let f = &self.fields[i];
            if groups(f) && matches!(f.group, PivotGroup::Years | PivotGroup::Quarters) {
                let items = self.items(i, date1904);
                self.fields[i].collapsed = items;
            }
        }
    }

    /// The place of the names of the values: there when there are several.
    fn tidy_values(&mut self) {
        let has = |a: &[PivotAxis]| a.contains(&PivotAxis::Values);
        match self.values.len() {
            0 | 1 => {
                self.rows.retain(|a| *a != PivotAxis::Values);
                self.cols.retain(|a| *a != PivotAxis::Values);
            }
            _ if !has(&self.rows) && !has(&self.cols) => self.cols.push(PivotAxis::Values),
            _ => {}
        }
    }

    /// Follows values that have another place, or none.
    fn shift_values(&mut self, to: impl Fn(usize) -> Option<usize>) {
        for f in &mut self.fields {
            f.sort.by_value = f.sort.by_value.and_then(&to);
        }
    }
}
