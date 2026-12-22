//! Tables: ranges with named columns that grow with their content.

use std::collections::HashSet;

use super::{CellRange, Filter, name_problem};

/// A range with a name, named columns and a look, which formulas address as
/// `Sales[Amount]`. The cells of the header row hold the names of the
/// columns, and those of the total row its formulas.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    /// Tells the tables of a workbook apart; stays when one is renamed.
    pub id: u32,
    pub name: String,
    /// The header row and the total row included.
    pub range: CellRange,
    pub header: bool,
    pub totals: bool,
    /// One for each column of `range`.
    pub columns: Vec<TableColumn>,
    /// A style such as `TableStyleMedium2`; `None` for no formatting.
    pub style: Option<String>,
    /// Emphasizes the first column, and the last.
    pub first_col: bool,
    pub last_col: bool,
    /// Shades every other row, or column.
    pub row_stripes: bool,
    pub col_stripes: bool,
    /// The filter of the data rows; `None` shows no filter buttons.
    pub filter: Option<Box<Filter>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableColumn {
    /// Tells the columns of a table apart; stays when one is renamed.
    pub id: u32,
    pub name: String,
    /// What the total row shows. It is kept while the row is off.
    pub total: Total,
    /// The formula new rows get, as in the first data row, without `=`.
    pub formula: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Total {
    #[default]
    None,
    Label(String),
    Average,
    /// Cells with any content.
    Count,
    CountNumbers,
    Max,
    Min,
    StdDev,
    Sum,
    Var,
    /// A formula of the user's own, without `=`.
    Custom(String),
}

pub const DEFAULT_TABLE_STYLE: &str = "TableStyleMedium2";

impl Total {
    /// The function number SUBTOTAL has for this total.
    fn code(&self) -> Option<u32> {
        Some(match self {
            Total::Average => 101,
            Total::CountNumbers => 102,
            Total::Count => 103,
            Total::Max => 104,
            Total::Min => 105,
            Total::StdDev => 107,
            Total::Sum => 109,
            Total::Var => 110,
            Total::None | Total::Label(_) | Total::Custom(_) => return None,
        })
    }

    /// The formula of the total row for a column, without `=`.
    pub fn formula(&self, table: &str, column: &str) -> Option<String> {
        if let Total::Custom(f) = self {
            return Some(f.clone());
        }
        let code = self.code()?;
        Some(format!("SUBTOTAL({code},{table}[{}])", escaped(column)))
    }
}

/// A column name as formulas write it between brackets.
pub fn escaped(column: &str) -> String {
    let mut out = String::with_capacity(column.len());
    for c in column.chars() {
        if matches!(c, '[' | ']' | '#' | '\'' | '@') {
            out.push('\'');
        }
        out.push(c);
    }
    out
}

impl Table {
    /// The rows between the header and the totals.
    pub fn data(&self) -> CellRange {
        CellRange {
            top: self.range.top + u32::from(self.header),
            bottom: self.range.bottom - u32::from(self.totals),
            ..self.range
        }
    }

    /// What its filter works on: header and data.
    pub fn filter_range(&self) -> CellRange {
        CellRange {
            bottom: self.data().bottom,
            ..self.range
        }
    }

    pub fn header_row(&self) -> Option<u32> {
        self.header.then_some(self.range.top)
    }

    pub fn total_row(&self) -> Option<u32> {
        self.totals.then_some(self.range.bottom)
    }

    /// The column at sheet column `col`.
    pub fn column_at(&self, col: u32) -> Option<&TableColumn> {
        let i = col.checked_sub(self.range.left)?;
        self.columns.get(i as usize)
    }

    /// A free name like `base`: itself, or with the first number that makes
    /// it one of its own. Without a base the names are Column1, Column2.
    pub fn free_name(&self, base: &str) -> String {
        free_name(base, |n| self.columns.iter().any(|c| same_name(&c.name, n)))
    }

    /// Adds a column at index `at` with a name like `base`.
    pub fn add_column(&mut self, at: usize, base: &str) {
        let name = self.free_name(base);
        let id = self.columns.iter().map(|c| c.id).max().unwrap_or(0);
        let column = TableColumn {
            id: id.saturating_add(1),
            name,
            ..TableColumn::default()
        };
        self.columns.insert(at, column);
    }

    /// Whether everything fits together.
    pub fn is_valid(&self) -> bool {
        let r = self.range;
        let lines = u32::from(self.header) + u32::from(self.totals);
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        r.is_valid()
            && r.bottom - r.top >= lines
            && !self.name.is_empty()
            && self.columns.len() == (r.right - r.left + 1) as usize
            && self.columns.iter().all(|c| {
                !c.name.is_empty() && names.insert(c.name.to_lowercase()) && ids.insert(c.id)
            })
            && self.filter.as_ref().is_none_or(|f| {
                let width = r.right - r.left;
                f.range == self.filter_range() && f.columns.keys().all(|c| *c <= width)
            })
    }

    pub(crate) fn formulas_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.columns.iter_mut().flat_map(|c| {
            let total = match &mut c.total {
                Total::Custom(f) => Some(f),
                _ => None,
            };
            c.formula.iter_mut().chain(total)
        })
    }
}

/// Whether tables, columns or defined names with these names are the same.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

pub(crate) fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !base.is_empty() && !taken(base) {
        return base.to_owned();
    }
    let (base, from) = match base {
        "" => ("Column", 1),
        base => (base, 2),
    };
    let mut names = (from..).map(|i: u32| format!("{base}{i}"));
    names.find(|n| !taken(n)).unwrap_or_default()
}

impl super::Workbook {
    /// The table with this name, and the index of its sheet.
    pub fn table(&self, name: &str) -> Option<(usize, &Table)> {
        let mut all = self.tables();
        all.find(|(_, t)| same_name(&t.name, name))
    }

    pub fn tables(&self) -> impl Iterator<Item = (usize, &Table)> {
        let sheets = self.sheets.iter().enumerate();
        sheets.flat_map(|(i, s)| s.tables.iter().map(move |t| (i, t)))
    }

    /// Why a table cannot get this name, or `None`. `id` is the table that is
    /// to be renamed.
    pub fn table_name_problem(&self, name: &str, id: Option<u32>) -> Option<&'static str> {
        name_problem(name).or_else(|| {
            let table = self
                .tables()
                .any(|(_, t)| Some(t.id) != id && same_name(&t.name, name));
            let taken = table || self.names.iter().any(|n| same_name(&n.name, name));
            taken.then_some("This name is already taken.")
        })
    }
}

impl super::Sheet {
    /// The table `at` is in.
    pub fn table_at(&self, at: super::CellRef) -> Option<&Table> {
        self.tables.iter().find(|t| t.range.contains(at))
    }
}
