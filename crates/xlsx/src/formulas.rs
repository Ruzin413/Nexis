//! Formulas as the file spells them: functions newer than the format have a
//! prefix there, which people do not see. The model holds what they see.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;

use ed_formula::{
    Area, CellAddr, CellSource, Expr, TableInfo, Value, parse, to_file_formula,
    without_file_prefixes,
};
use ed_model::sheet::{CellRef, Table, Workbook};

/// The formula to show for one read from a file.
pub(crate) fn shown(text: String) -> String {
    let text = if text.contains("[@") {
        escaped_at(&text)
    } else {
        text
    };
    // References to tables are long in files: `Sales[[#This Row],[Qty]]`.
    if !text.contains("_xl") && !text.contains("[#This Row]") && !text.contains("[]") {
        return text;
    }
    let Ok(mut expr) = parse(&text) else {
        return text;
    };
    without_file_prefixes(&mut expr);
    // A function that is newer than this program cannot get its prefix back
    // later, so its formula keeps the file's spelling.
    let anywhere = Formulas::new(&Workbook::default())
        .text(&expr.to_formula(), 0, A1)
        .into_owned();
    match prefixes(&anywhere) < prefixes(&text) {
        true => text,
        false => expr.to_formula(),
    }
}

/// In files `[@a]` is a column named `@a`; for users it is column `a` of this
/// row, which files write as `[#This Row]`.
fn escaped_at(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let (mut quoted, mut before) = (false, ' ');
    for c in text.chars() {
        quoted ^= c == '"';
        if c == '@' && before == '[' && !quoted && !out.ends_with("'[") {
            out.push('\'');
        }
        out.push(c);
        before = c;
    }
    out
}

const A1: CellRef = CellRef { row: 0, col: 0 };

/// Counts prefixed functions. `@` has a name in files only in some places.
fn prefixes(text: &str) -> usize {
    text.matches("_xlfn.").count() - text.matches("_xlfn.SINGLE(").count()
}

/// The defined names by sheet and name in lower case.
type Names = HashMap<(Option<u32>, String), Expr>;

/// Spells the formulas of a workbook for its file.
pub(crate) struct Formulas<'a> {
    workbook: &'a Workbook,
    names: OnceCell<Names>,
    tables: OnceCell<HashMap<String, TableInfo>>,
}

impl<'a> Formulas<'a> {
    pub fn new(workbook: &'a Workbook) -> Self {
        Formulas {
            workbook,
            names: OnceCell::new(),
            tables: OnceCell::new(),
        }
    }

    /// The text for the file, not yet escaped. Text that is no formula stays
    /// as it is, and so does one that needs no change.
    pub fn text<'t>(&self, text: &'t str, sheet: usize, at: CellRef) -> Cow<'t, str> {
        let Ok(expr) = parse(text) else {
            return Cow::Borrowed(text);
        };
        let cell = CellAddr::new(sheet as u32, at.row, at.col);
        let new = to_file_formula(&expr, cell, self).text;
        match new == expr.to_formula() {
            true => Cow::Borrowed(text),
            false => Cow::Owned(new),
        }
    }

    pub fn sheet(&self, sheet: usize) -> SheetFormulas<'_> {
        SheetFormulas {
            formulas: self,
            sheet,
        }
    }
}

/// Only names and sheets matter to how a formula is spelled, not values.
impl CellSource for Formulas<'_> {
    fn value(&self, _: CellAddr) -> Value {
        Value::Blank
    }

    fn sheet_index(&self, name: &str) -> Option<u32> {
        let lower = name.to_lowercase();
        let mut sheets = self.workbook.sheets.iter();
        let at = sheets.position(|s| s.name.to_lowercase() == lower)?;
        Some(at as u32)
    }

    fn defined_name(&self, sheet: Option<u32>, name: &str) -> Option<&Expr> {
        let names = self.names.get_or_init(|| {
            let names = self.workbook.names.iter();
            let parsed = names.filter_map(|n| {
                let key = (n.sheet.map(|s| s as u32), n.name.to_lowercase());
                Some((key, parse(&n.formula).ok()?))
            });
            parsed.collect()
        });
        names.get(&(sheet, name.to_lowercase()))
    }

    fn table(&self, name: &str) -> Option<&TableInfo> {
        let tables = self.tables.get_or_init(|| {
            let tables = self.workbook.tables();
            let info = tables.map(|(sheet, t)| (t.name.to_lowercase(), info(sheet, t)));
            info.collect()
        });
        tables.get(&name.to_lowercase())
    }
}

fn info(sheet: usize, t: &Table) -> TableInfo {
    let sheet = sheet as u32;
    TableInfo {
        name: t.name.clone(),
        area: Area {
            sheet,
            first_row: t.range.top,
            first_col: t.range.left,
            last_row: t.range.bottom,
            last_col: t.range.right,
        },
        header: t.header,
        totals: t.totals,
        columns: t.columns.iter().map(|c| c.name.clone()).collect(),
    }
}

/// [`Formulas`] for the cells of one sheet.
#[derive(Clone, Copy)]
pub(crate) struct SheetFormulas<'a> {
    formulas: &'a Formulas<'a>,
    sheet: usize,
}

impl SheetFormulas<'_> {
    pub fn text<'t>(&self, text: &'t str, at: CellRef) -> Cow<'t, str> {
        self.formulas.text(text, self.sheet, at)
    }
}
