//! Copies of whole sheets.

use std::collections::HashSet;

use super::{
    MAX_SHEET_NAME, RewriteFn, SheetError, SheetOp, StructureChange, TableChange, rewrite_parts,
};
use crate::sheet::{Workbook, free_name};

/// `base` with the first number behind it that makes it a free name, as in
/// `Sales (2)`. The copy of a copy counts on.
pub fn free_copy_name(wb: &Workbook, base: &str) -> String {
    let numbered = base.strip_suffix(')').and_then(|s| s.rsplit_once(" ("));
    let stem = match numbered {
        Some((stem, n)) if !stem.is_empty() && n.parse::<u32>().is_ok() => stem,
        _ => base,
    };
    let taken: HashSet<String> = wb.sheets.iter().map(|s| s.name.to_lowercase()).collect();
    let named = |i: u32| {
        let end = format!(" ({i})");
        let room = MAX_SHEET_NAME - end.len();
        let mut units = 0;
        let fits = |c: &char| {
            units += c.len_utf16();
            units <= room
        };
        let start: String = stem.chars().take_while(fits).collect();
        format!("{}{end}", start.trim_end())
    };
    let mut names = (2..).map(named);
    names
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default()
}

/// The steps that put a copy of `sheet` at `to`. What the sheet says about
/// itself and its tables the copy says about its own; tables get free names.
pub fn copy_sheet(
    wb: &Workbook,
    sheet: usize,
    to: usize,
    rewrite: RewriteFn,
) -> Result<Vec<SheetOp>, SheetError> {
    let original = wb.sheets.get(sheet).ok_or(SheetError::NoSheet(sheet))?;
    let mut new = original.clone();
    new.name = free_copy_name(wb, &original.name);

    let mut tables = Vec::new();
    let mut taken = HashSet::new();
    let mut id = wb.tables().map(|(_, t)| t.id).max().unwrap_or(0);
    for t in &mut new.tables {
        let name = free_name(&t.name, |n| {
            taken.contains(&n.to_lowercase()) || wb.table_name_problem(n, None).is_some()
        });
        taken.insert(name.to_lowercase());
        tables.push(TableChange::Renamed {
            old: std::mem::replace(&mut t.name, name.clone()),
            new: name,
        });
        id = id.saturating_add(1);
        t.id = id;
    }
    let renamed = StructureChange::SheetRenamed {
        old: &original.name,
        new: &new.name.clone(),
    };
    let host = new.name.clone();
    let mut follow = |formula: &str| {
        let first = rewrite(formula, &host, &renamed);
        if tables.is_empty() {
            return first;
        }
        let text = first.as_deref().unwrap_or(formula);
        rewrite(text, &host, &StructureChange::Tables(&tables)).or(first)
    };
    for cell in new.cells.values_mut() {
        if let Some(formula) = &mut cell.formula
            && let Some(text) = follow(formula)
        {
            *formula = text;
        }
    }
    rewrite_parts(&mut new, &mut follow);
    // A copied pivot table still counts the records of the original.
    let mut id = wb.sheets.iter().flat_map(|s| &s.pivots).map(|p| p.id).max();
    new.pivots.clone_from(&original.pivots);
    for p in &mut new.pivots {
        let next = id.unwrap_or(0).saturating_add(1);
        (p.id, id) = (next, Some(next));
    }

    // Names of the sheet, and those of the workbook that point into it, are
    // there for the copy as well.
    let mut names = wb.names.clone();
    for n in &mut names {
        n.sheet = n.sheet.map(|s| s + usize::from(s >= to));
    }
    let own: HashSet<String> = wb
        .names
        .iter()
        .filter(|n| n.sheet == Some(sheet))
        .map(|n| n.name.to_lowercase())
        .collect();
    for n in &wb.names {
        let formula = follow(&n.formula);
        let copied = match n.sheet {
            Some(s) => s == sheet,
            None => formula.is_some() && !own.contains(&n.name.to_lowercase()),
        };
        if copied {
            let mut n = n.clone();
            n.sheet = Some(to);
            n.formula = formula.unwrap_or(n.formula);
            names.push(n);
        }
    }
    let more = names.len() > wb.names.len();
    let mut ops = vec![SheetOp::AddSheet {
        index: to,
        sheet: Box::new(new),
        formulas: Vec::new(),
    }];
    ops.extend(more.then_some(SheetOp::SetNames(names)));
    Ok(ops)
}

impl Workbook {
    /// Whether a sheet other than `sheet` can be seen.
    pub fn others_shown(&self, sheet: usize) -> bool {
        let mut all = self.sheets.iter().enumerate();
        all.any(|(i, s)| i != sheet && s.tab.is_shown())
    }
}
