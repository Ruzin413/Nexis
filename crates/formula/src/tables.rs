//! Structured references to Excel tables: `Sales[Amount]`,
//! `Sales[[#Totals],[Amount]]`, `Sales[@Amount]`, and `[@Amount]` inside the
//! table itself.

use std::fmt::Write;

use crate::ast::{CellRef, Expr, RefTarget, Reference};
use crate::coerce::text_eq;
use crate::eval::CellSource;
use crate::value::{Area, CellAddr, ErrorKind};

/// A table as formulas see it, supplied by [`CellSource::table`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableInfo {
    pub name: String,
    /// Header and total rows included.
    pub area: Area,
    pub header: bool,
    pub totals: bool,
    pub columns: Vec<String>,
}

/// The rows of a table a reference names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableRows {
    Data,
    All,
    Headers,
    Totals,
    HeadersAndData,
    DataAndTotals,
    /// The row of the formula's own cell, written `@`.
    ThisRow,
}

/// A reference to a part of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRef {
    /// `None` for the table the formula is in.
    pub table: Option<String>,
    pub rows: TableRows,
    /// `None` for all columns.
    pub columns: Option<TableColumns>,
}

/// One column of a table, or all from the first to the last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumns {
    pub first: String,
    pub last: Option<String>,
}

impl TableInfo {
    /// The rows between the header and the totals.
    pub fn data(&self) -> Area {
        Area {
            first_row: self.area.first_row + u32::from(self.header),
            last_row: self.area.last_row - u32::from(self.totals && self.area.rows() > 1),
            ..self.area
        }
    }

    pub fn column(&self, name: &str) -> Option<u32> {
        let same = |c: &String| c == name;
        let found = self.columns.iter().position(same);
        let found = found.or_else(|| self.columns.iter().position(|c| text_eq(c, name)));
        found.map(|i| i as u32)
    }

    /// The cells a reference means in a formula at `cell`.
    pub fn resolve(&self, r: &TableRef, cell: CellAddr) -> Result<Area, ErrorKind> {
        let data = self.data();
        let (first_row, last_row) = match r.rows {
            TableRows::Data => (data.first_row, data.last_row),
            TableRows::All => (self.area.first_row, self.area.last_row),
            TableRows::Headers if self.header => (self.area.first_row, self.area.first_row),
            TableRows::Totals if self.totals => (self.area.last_row, self.area.last_row),
            TableRows::Headers | TableRows::Totals => return Err(ErrorKind::Ref),
            TableRows::HeadersAndData => (self.area.first_row, data.last_row),
            TableRows::DataAndTotals => (data.first_row, self.area.last_row),
            TableRows::ThisRow => {
                if !(data.first_row..=data.last_row).contains(&cell.row) {
                    return Err(ErrorKind::Value);
                }
                (cell.row, cell.row)
            }
        };
        let (first_col, last_col) = match &r.columns {
            None => (self.area.first_col, self.area.last_col),
            Some(c) => {
                let find = |name: &str| self.column(name).ok_or(ErrorKind::Ref);
                let a = find(&c.first)?;
                let b = c.last.as_deref().map_or(Ok(a), find)?;
                let at = |i: u32| self.area.first_col + i;
                (at(a.min(b)), at(a.max(b)).min(self.area.last_col))
            }
        };
        if first_row > last_row || first_col > last_col {
            return Err(ErrorKind::Ref);
        }
        Ok(Area {
            sheet: self.area.sheet,
            first_row,
            first_col,
            last_row,
            last_col,
        })
    }
}

impl TableRef {
    /// Reads what stands between the outer brackets.
    pub(crate) fn parse(table: Option<String>, text: &str) -> Option<TableRef> {
        let trimmed = text.trim();
        let mut rows = TableRows::Data;
        let mut columns = None;
        if let Some(rest) = trimmed.strip_prefix('@') {
            rows = TableRows::ThisRow;
            if rest.starts_with('[') {
                let (none, c) = parse_list(rest)?;
                columns = none.is_empty().then_some(c?);
                columns.as_ref()?;
            } else if !rest.is_empty() {
                columns = Some(one_column(unescape(rest)?));
            }
        } else if trimmed.starts_with('[') {
            let (items, c) = parse_list(trimmed)?;
            rows = combine(&items)?;
            columns = c;
        } else if trimmed.starts_with('#') {
            rows = keyword(trimmed)?;
        } else if !trimmed.is_empty() {
            columns = Some(one_column(unescape(text)?));
        }
        Some(TableRef {
            table,
            rows,
            columns,
        })
    }

    /// Whether the reference is one cell whatever the table's size.
    pub(crate) fn is_one_cell(&self) -> bool {
        let single = self.columns.as_ref().is_some_and(|c| c.last.is_none());
        let line = matches!(
            self.rows,
            TableRows::ThisRow | TableRows::Headers | TableRows::Totals
        );
        single && line
    }

    /// The text of the reference. Files write `[[#This Row],[Amount]]` where
    /// people see `[@Amount]`.
    pub(crate) fn write(&self, f: &mut impl Write, file: bool) -> std::fmt::Result {
        f.write_str(self.table.as_deref().unwrap_or_default())?;
        let name = |s: &str| escape(s, file);
        let range = self.columns.as_ref().and_then(|c| {
            let last = c.last.as_ref()?;
            Some(format!("[{}]:[{}]", name(&c.first), name(last)))
        });
        let one = self.columns.as_ref().map(|c| name(&c.first));
        let items: &[&str] = match self.rows {
            TableRows::ThisRow if !file => {
                return match (range, one) {
                    (Some(r), _) => write!(f, "[@{r}]"),
                    (None, Some(c)) if is_plain(&c) => write!(f, "[@{c}]"),
                    (None, Some(c)) => write!(f, "[@[{c}]]"),
                    (None, None) => f.write_str("[@]"),
                };
            }
            TableRows::Data => &[],
            TableRows::All => &["#All"],
            TableRows::Headers => &["#Headers"],
            TableRows::Totals => &["#Totals"],
            TableRows::HeadersAndData => &["#Headers", "#Data"],
            TableRows::DataAndTotals => &["#Data", "#Totals"],
            TableRows::ThisRow => &["#This Row"],
        };
        match (items, range, one) {
            ([], Some(r), _) => write!(f, "[{r}]"),
            // Spaces around a name belong to it only in brackets of its own.
            ([], None, Some(c)) if c.trim() != c => write!(f, "[[{c}]]"),
            ([], None, Some(c)) => write!(f, "[{c}]"),
            ([], None, None) if self.table.is_none() => f.write_str("[#Data]"),
            ([], None, None) => f.write_str("[]"),
            ([item], None, None) => write!(f, "[{item}]"),
            (items, range, one) => {
                f.write_char('[')?;
                for (i, item) in items.iter().enumerate() {
                    let comma = if i > 0 { "," } else { "" };
                    write!(f, "{comma}[{item}]")?;
                }
                match (range, one) {
                    (Some(r), _) => write!(f, ",{r}")?,
                    (None, Some(c)) => write!(f, ",[{c}]")?,
                    (None, None) => {}
                }
                f.write_char(']')
            }
        }
    }
}

fn one_column(first: String) -> TableColumns {
    TableColumns { first, last: None }
}

/// Column names that need no brackets of their own after `@`.
fn is_plain(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '|' || !c.is_ascii() && !c.is_whitespace())
}

fn escape(name: &str, file: bool) -> String {
    let mut out = String::with_capacity(name.len());
    for (i, c) in name.chars().enumerate() {
        // Excel leaves out the one before `@` in files, which at the start
        // would read as "this row" here.
        if matches!(c, '[' | ']' | '#' | '\'') || c == '@' && (!file || i == 0) {
            out.push('\'');
        }
        out.push(c);
    }
    out
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => out.push(chars.next()?),
            '[' | ']' => return None,
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn keyword(text: &str) -> Option<TableRows> {
    let words = [
        ("#All", TableRows::All),
        ("#Data", TableRows::Data),
        ("#Headers", TableRows::Headers),
        ("#Totals", TableRows::Totals),
        ("#This Row", TableRows::ThisRow),
    ];
    let mut words = words.into_iter();
    let found = words.find(|(w, _)| w.eq_ignore_ascii_case(text.trim_end()));
    found.map(|(_, rows)| rows)
}

fn combine(items: &[TableRows]) -> Option<TableRows> {
    use TableRows::*;
    Some(match items {
        [] => Data,
        [one] => *one,
        [Headers, Data] | [Data, Headers] => HeadersAndData,
        [Data, Totals] | [Totals, Data] => DataAndTotals,
        _ => return None,
    })
}

/// Reads `[#Headers],[#Data],[First]:[Last]`.
fn parse_list(text: &str) -> Option<(Vec<TableRows>, Option<TableColumns>)> {
    let mut items = Vec::new();
    let mut columns: Option<TableColumns> = None;
    let mut rest = text.trim();
    let mut colon = false;
    loop {
        let inner = rest.strip_prefix('[')?;
        let end = closing(inner)?;
        let part = &inner[..end];
        match (&mut columns, part.starts_with('#')) {
            (None, true) if !colon && items.len() < 3 => items.push(keyword(part)?),
            (None, false) if !colon => columns = Some(one_column(unescape(part)?)),
            (Some(c), false) if colon && c.last.is_none() => c.last = Some(unescape(part)?),
            _ => return None,
        }
        rest = inner[end + 1..].trim_start();
        if rest.is_empty() {
            return Some((items, columns));
        }
        colon = rest.starts_with(':');
        rest = rest.strip_prefix([',', ':'])?.trim_start();
    }
}

/// Where the bracket that opened before `text` closes.
pub(crate) fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' if depth == 0 => return Some(i),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The table a reference in a formula at `cell` means.
pub(crate) fn find_table<'s>(
    src: &'s dyn CellSource,
    r: &TableRef,
    cell: CellAddr,
) -> Option<&'s TableInfo> {
    match &r.table {
        Some(name) => src.table(name),
        None => src.table_at(cell),
    }
}

/// Why a reference to a table is not allowed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TableError {
    #[error("there is no table named {0}")]
    NoTable(String),
    #[error("the table {table} has no column {column}")]
    NoColumn { table: String, column: String },
    #[error("only a cell inside a table can leave out the table's name")]
    Outside,
}

/// Prepares a formula typed into `cell` for the workbook: references get the
/// name of their table where it was left out, and table and column names are
/// spelled as in the table. Fails for a table or column that is not there,
/// which Excel refuses to accept.
pub fn bind_tables(
    expr: &mut Expr,
    cell: CellAddr,
    src: &dyn CellSource,
) -> Result<(), TableError> {
    let mut result = Ok(());
    visit_tables(expr, &mut |e| {
        let Expr::Table(r) = e else { return };
        if result.is_err() {
            return;
        }
        let Some(info) = find_table(src, r, cell) else {
            result = Err(match &r.table {
                Some(name) => TableError::NoTable(name.clone()),
                None => TableError::Outside,
            });
            return;
        };
        if r.rows == TableRows::Data && r.columns.is_none() {
            *e = Expr::Name(info.name.clone());
            return;
        }
        r.table = Some(info.name.clone());
        let Some(c) = &mut r.columns else { return };
        for name in std::iter::once(&mut c.first).chain(&mut c.last) {
            match info.column(name) {
                Some(i) => *name = info.columns[i as usize].clone(),
                None => {
                    result = Err(TableError::NoColumn {
                        table: info.name.clone(),
                        column: name.clone(),
                    });
                }
            }
        }
    });
    result
}

/// Leaves out the name of `table`, as the formula bar does for a cell inside
/// it: `[@Amount]` for `Sales[@Amount]`.
pub fn hide_own_table(expr: &mut Expr, table: &str) {
    visit_tables(expr, &mut |e| {
        if let Expr::Table(r) = e
            && (r.columns.is_some() || r.rows != TableRows::Data)
            && r.table.as_deref().is_some_and(|t| text_eq(t, table))
        {
            r.table = None;
        }
    });
}

/// Points references at a renamed table.
pub fn rename_table(expr: &mut Expr, old: &str, new: &str) {
    visit_tables(expr, &mut |e| match e {
        Expr::Table(r) if r.table.as_deref().is_some_and(|t| text_eq(t, old)) => {
            r.table = Some(new.to_string());
        }
        Expr::Name(n) if text_eq(n, old) => *n = new.to_string(),
        _ => {}
    });
}

/// Points references at a renamed column.
pub fn rename_table_column(expr: &mut Expr, table: &str, old: &str, new: &str) {
    visit_tables(expr, &mut |e| {
        if let Expr::Table(r) = e
            && r.table.as_deref().is_some_and(|t| text_eq(t, table))
            && let Some(c) = &mut r.columns
        {
            for name in std::iter::once(&mut c.first).chain(&mut c.last) {
                if text_eq(name, old) {
                    *name = new.to_string();
                }
            }
        }
    });
}

/// Turns references to deleted columns into `#REF!`. As in Excel, a range of
/// columns is lost with either of its ends.
pub fn delete_table_columns(expr: &mut Expr, table: &str, gone: &[String]) {
    let is_gone = |name: &str| gone.iter().any(|g| text_eq(g, name));
    visit_tables(expr, &mut |e| {
        if let Expr::Table(r) = e
            && r.table.as_deref().is_some_and(|t| text_eq(t, table))
            && let Some(c) = &r.columns
            && (is_gone(&c.first) || c.last.as_deref().is_some_and(is_gone))
        {
            *e = Expr::Error(ErrorKind::Ref);
        }
    });
}

/// Moves references to single columns `by` columns to the right, or left for
/// a negative number, as filling a formula sideways does. (Copying a formula
/// leaves them as they are.) Past the last column it goes on with the first.
pub fn shift_table_columns(expr: &mut Expr, by: i64, cell: CellAddr, src: &dyn CellSource) {
    visit_tables(expr, &mut |e| {
        if let Expr::Table(r) = e
            && let Some(info) = find_table(src, r, cell)
            && let Some(c) = &mut r.columns
            && c.last.is_none()
            && let Some(i) = info.column(&c.first)
        {
            let to = (i64::from(i) + by).rem_euclid(info.columns.len() as i64);
            c.first = info.columns[to as usize].clone();
        }
    });
}

/// Turns references to a table that is gone into `#REF!`.
pub fn delete_table(expr: &mut Expr, table: &str) {
    visit_tables(expr, &mut |e| {
        let own = match e {
            Expr::Table(r) => r.table.as_deref(),
            Expr::Name(n) => Some(n.as_str()),
            _ => None,
        };
        if own.is_some_and(|t| text_eq(t, table)) {
            *e = Expr::Error(ErrorKind::Ref);
        }
    });
}

/// Replaces references to a table by the cells they mean, for a table that
/// becomes a plain range. `sheet` is the name of the table's sheet.
pub fn table_to_cells(expr: &mut Expr, table: &TableInfo, sheet: &str, cell: CellAddr) {
    visit_tables(expr, &mut |e| {
        let whole = TableRef {
            table: None,
            rows: TableRows::Data,
            columns: None,
        };
        let r = match e {
            Expr::Table(r) if r.table.as_deref().is_some_and(|t| text_eq(t, &table.name)) => &**r,
            Expr::Name(n) if text_eq(n, &table.name) => &whole,
            _ => return,
        };
        *e = match table.resolve(r, cell) {
            Ok(a) => {
                let corner = |row: u32, col: u32| CellRef {
                    row,
                    col,
                    // `[@Amount]` moves along when it is copied.
                    row_abs: r.rows != TableRows::ThisRow,
                    col_abs: true,
                };
                let (from, to) = (
                    corner(a.first_row, a.first_col),
                    corner(a.last_row, a.last_col),
                );
                Expr::Ref(Reference {
                    sheet: Some(sheet.to_string()),
                    target: match a.count() {
                        1 => RefTarget::Cell(from),
                        _ => RefTarget::Area(from, to),
                    },
                })
            }
            Err(k) => Expr::Error(k),
        };
    });
}

/// Visits every reference to a table and every name, which can be one too.
fn visit_tables(expr: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match expr {
        Expr::Table(_) | Expr::Name(_) => f(expr),
        _ => crate::file_text::for_each_part(expr, &mut |x| visit_tables(x, f)),
    }
}
