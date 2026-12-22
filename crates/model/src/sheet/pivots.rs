//! Pivot tables: a summary of a list of records, by the values in some of
//! its columns.

use std::sync::Arc;

use super::{CellRange, CellValue};

/// What a pivot table shows and where. Its cells hold the results; they
/// change only when it is refreshed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Pivot {
    /// Tells the pivot tables of a workbook apart.
    pub id: u32,
    pub name: String,
    /// The cells it fills, without the filters above it.
    pub range: CellRange,
    /// The records, as formulas write it: `Data!$A$1:$D$9`, with the names of
    /// the columns in the first row, or the name of a table. Empty when they
    /// are not in this workbook.
    pub source: String,
    /// First one for every column of the source, then those that group the
    /// dates of another one a second time, such as Years.
    pub fields: Vec<PivotField>,
    /// The fields down the left side, the outermost first.
    pub rows: Vec<PivotAxis>,
    /// The fields across the top.
    pub cols: Vec<PivotAxis>,
    /// The fields with a choice above the table.
    pub filters: Vec<usize>,
    pub values: Vec<PivotValue>,
    pub form: PivotForm,
    /// The user's own words for "Row Labels", "Column Labels" and "Grand
    /// Total".
    pub row_caption: Option<String>,
    pub col_caption: Option<String>,
    pub total_caption: Option<String>,
    /// Totals of the columns, in the last row.
    pub row_total: bool,
    /// Totals of the rows, in the last column.
    pub col_total: bool,
    /// A style such as `PivotStyleLight16`; `None` for no formatting.
    pub style: Option<String>,
    pub row_headers: bool,
    pub col_headers: bool,
    pub row_stripes: bool,
    pub col_stripes: bool,
    /// The records as they were at the last refresh.
    pub cache: Arc<PivotCache>,
    /// What stands in each row and column of `range`, from the last refresh.
    pub layout: Arc<PivotLayout>,
    /// Why it cannot be changed or refreshed here: it uses something this
    /// program does not calculate. The file keeps it as it is.
    pub locked: Option<String>,
}

/// A field on the rows or columns, or the place of the names of the values
/// when there are several.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PivotAxis {
    Field(usize),
    Values,
}

/// How the fields of the rows share columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PivotForm {
    /// All in one column, indented, with subtotals at the top of a group.
    #[default]
    Compact,
    /// A column each, with subtotals at the top.
    Outline,
    /// A column each, with subtotals below.
    Tabular,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PivotField {
    /// The header in the source, or the name of the grouping.
    pub name: String,
    /// Shown in place of `name`.
    pub caption: Option<String>,
    pub group: PivotGroup,
    /// For a second grouping, the field with the dates.
    pub base: Option<usize>,
    pub sort: PivotSort,
    /// Items in an order of the user's own. Others follow them. Counts only
    /// as long as `sort` is ascending and by item.
    pub order: Vec<CellValue>,
    /// Shows a subtotal for each item when it is not the innermost field.
    pub subtotal: bool,
    /// Items that are left out. Items of a grouping are numbers: the year,
    /// the quarter from 1, the month from 1, or the start of a step.
    pub hidden: Vec<CellValue>,
    /// Items whose details are folded away.
    pub collapsed: Vec<CellValue>,
    /// As a filter above the table: the only item to show.
    pub chosen: Option<CellValue>,
}

impl Default for PivotField {
    fn default() -> Self {
        PivotField {
            name: String::new(),
            caption: None,
            group: PivotGroup::None,
            base: None,
            sort: PivotSort::default(),
            order: Vec::new(),
            subtotal: true,
            hidden: Vec::new(),
            collapsed: Vec::new(),
            chosen: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum PivotGroup {
    #[default]
    None,
    Days,
    Months,
    Quarters,
    Years,
    /// Steps of `step` from `start` on; what is below `start` or from `end`
    /// on goes into groups of its own. `None` starts at the smallest number
    /// and ends with the largest.
    Steps {
        start: Option<f64>,
        end: Option<f64>,
        step: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PivotSort {
    pub descending: bool,
    /// By the totals of this value instead of by the items.
    pub by_value: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PivotValue {
    pub field: usize,
    /// Such as `Sum of Amount`.
    pub name: String,
    pub summary: Summary,
    pub show: ShowAs,
    pub number_format: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Summary {
    #[default]
    Sum,
    /// Cells with any content.
    Count,
    Average,
    Max,
    Min,
    Product,
    CountNumbers,
    StdDev,
    StdDevP,
    Var,
    VarP,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShowAs {
    #[default]
    Value,
    PercentOfTotal,
    /// Of the total at the end of the row.
    PercentOfRow,
    /// Of the total at the end of the column.
    PercentOfColumn,
}

/// Records by column. Every column lists its different values once.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PivotCache {
    pub records: usize,
    pub columns: Vec<CacheColumn>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CacheColumn {
    pub items: Vec<CellValue>,
    /// For every record, the index of its value in `items`.
    pub index: Vec<u32>,
    /// The number format of the values, such as one for dates.
    pub format: String,
}

/// What the rows and columns of a pivot table stand for.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PivotLayout {
    /// Rows above the first row of results, and columns before the first
    /// column of results.
    pub header_rows: u32,
    pub header_cols: u32,
    pub rows: Vec<PivotLine>,
    pub cols: Vec<PivotLine>,
}

/// One row or column of results.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PivotLine {
    pub kind: LineKind,
    /// The items it is for, by field from the outermost on. A subtotal has
    /// fewer than the axis has fields, a grand total none.
    pub items: Vec<CellValue>,
    /// The place on the axis of what it is named after, from 0; also how far
    /// its label is indented in the compact form.
    pub level: u32,
    /// The value it shows, where the names of the values are on this axis.
    pub value: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LineKind {
    #[default]
    Item,
    /// The first line of a group, with or without its subtotal, or the only
    /// one of a group that is folded away.
    Group,
    Subtotal,
    GrandTotal,
}

impl Pivot {
    /// The cells of the filters above the table, with their choices.
    pub fn filter_range(&self) -> Option<CellRange> {
        let count = u32::try_from(self.filters.len()).ok()?;
        let bottom = self.range.top.checked_sub(2)?;
        (count > 0).then(|| CellRange {
            top: (bottom + 1).saturating_sub(count),
            bottom,
            left: self.range.left,
            right: self.range.left + 1,
        })
    }

    /// All its cells, with the filters.
    pub fn full_range(&self) -> CellRange {
        match self.filter_range() {
            Some(f) => CellRange {
                top: f.top,
                right: self.range.right.max(f.right),
                ..self.range
            },
            None => self.range,
        }
    }

    pub fn is_valid(&self) -> bool {
        let field = |f: &usize| *f < self.fields.len();
        let axis = |list: &[PivotAxis]| {
            list.iter().all(|a| match a {
                PivotAxis::Field(f) => field(f),
                PivotAxis::Values => true,
            })
        };
        let source = |f: &PivotField| f.base.is_none_or(|b| b < self.cache.columns.len());
        self.range.is_valid()
            && self.full_range().is_valid()
            && !self.name.is_empty()
            && axis(&self.rows)
            && axis(&self.cols)
            && self.filters.iter().all(field)
            && self.values.iter().all(|v| field(&v.field))
            && self.fields.iter().all(source)
    }
}

impl CacheColumn {
    /// Whether its numbers are dates, going by their format.
    pub fn has_dates(&self) -> bool {
        let mut chars = self.format.chars();
        let mut inside = None;
        while let Some(c) = chars.next() {
            match (inside, c) {
                (Some(end), c) if c == end => inside = None,
                (Some(_), _) => {}
                (None, '"') => inside = Some('"'),
                (None, '[') => inside = Some(']'),
                (None, '\\' | '_' | '*') => {
                    chars.next();
                }
                (None, 'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S') => return true,
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_of_dates() {
        let dates = |format: &str| {
            let column = CacheColumn {
                format: format.to_owned(),
                ..CacheColumn::default()
            };
            column.has_dates()
        };
        for code in ["yyyy-mm-dd", "m/d/yy h:mm", "[$-409]mmm", "hh:mm"] {
            assert!(dates(code), "{code}");
        }
        for code in [
            "",
            "General",
            "0.00",
            "\"day\" 0",
            "[Red]0",
            "0\\d",
            "#,##0_m",
        ] {
            assert!(!dates(code), "{code}");
        }
    }
}
