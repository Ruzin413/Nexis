//! Tells from its text whether a formula works with arrays.

use super::{Takes, find, takes};
use crate::ast::{APPLY, ARRAY_CONSTANT, Expr, Reference, SPILL_RANGE};
use crate::coerce::text_eq;
use crate::eval::{CellSource, find_name, variable_name};
use crate::tables::find_table;
use crate::value::{Area, CellAddr};

/// Most definitions gone through for the names in one formula.
const MAX_NAMES: usize = 200;

/// True if Excel saves the formula, typed into a cell, as a dynamic array
/// formula: its result can be more than one value, or a part of it is
/// calculated for each value of a range, as in `SUM(A1:A3*2)`. Such a formula
/// gives another result if it is saved as a plain one. False promises that
/// [`crate::evaluate`] and [`crate::evaluate_array`] give the same one value.
///
/// Names count as ranges here; [`is_array_formula_with_names`] looks them up.
pub fn is_array_formula(expr: &Expr) -> bool {
    Shape::default().whole(expr)
}

/// Like [`is_array_formula`] for a formula in `cell`, with the defined names
/// of `source`.
pub fn is_array_formula_with_names(expr: &Expr, cell: CellAddr, source: &dyn CellSource) -> bool {
    let names = Some((source, cell));
    Shape {
        names,
        ..Shape::default()
    }
    .whole(expr)
}

#[derive(Default)]
struct Shape<'a> {
    names: Option<(&'a dyn CellSource, CellAddr)>,
    /// Variables of LET, and whether they can be more than one value.
    variables: Vec<(&'a str, bool)>,
    looked_up: usize,
    /// Whether some part is calculated for each value of a range.
    repeats: bool,
}

/// True for a number other than 0 written in the formula.
fn picks_one(e: Option<&Expr>) -> bool {
    matches!(e, Some(Expr::Number(n)) if n.trunc() != 0.0)
}

impl<'a> Shape<'a> {
    /// The cells of a plain reference; on which sheet does not matter.
    fn area(&self, e: &Expr) -> Option<Area> {
        match e {
            Expr::Ref(r) => {
                let local = Reference {
                    sheet: None,
                    ..r.clone()
                };
                local.area(0, &|_| None)
            }
            Expr::Table(r) => {
                let (source, cell) = self.names?;
                find_table(source, r, cell)?.resolve(r, cell).ok()
            }
            Expr::Paren(x) => self.area(x),
            _ => None,
        }
    }

    fn whole(&mut self, e: &'a Expr) -> bool {
        self.many(e) || self.repeats
    }

    /// Whether an expression can be more than one value.
    fn many(&mut self, e: &'a Expr) -> bool {
        match e {
            Expr::Ref(_) => self.area(e).is_some_and(|a| a.count() > 1),
            Expr::Table(r) => match self.area(e) {
                Some(a) => a.count() > 1,
                None => !r.is_one_cell(),
            },
            Expr::Range(a, b) => {
                self.many(a);
                self.many(b);
                true
            }
            Expr::Name(name) => self.name(name),
            Expr::Paren(x) => self.many(x),
            Expr::Unary(_, x) | Expr::Percent(x) => {
                let many = self.many(x);
                self.repeats |= many;
                many
            }
            Expr::Binary { first, rest } => {
                let mut many = self.many(first);
                for (_, x) in rest {
                    many |= self.many(x);
                }
                self.repeats |= many;
                many
            }
            Expr::Call { name, args } => self.call(name, args),
            _ => false,
        }
    }

    fn name(&mut self, name: &str) -> bool {
        let own = variable_name(name);
        if let Some((_, many)) = self.variables.iter().rev().find(|v| text_eq(v.0, own)) {
            return *many;
        }
        let Some((source, cell)) = self.names else {
            return true;
        };
        self.looked_up += 1;
        if self.looked_up > MAX_NAMES {
            return true;
        }
        let Some(definition) = find_name(source, cell.sheet, name) else {
            return source.table(name).is_some_and(|t| t.data().count() > 1);
        };
        let variables = std::mem::take(&mut self.variables);
        // What a name calculates for each value stays inside it.
        let repeats = self.repeats;
        let many = self.many(definition);
        self.repeats = repeats;
        self.variables = variables;
        many
    }

    fn call(&mut self, name: &str, args: &'a [Expr]) -> bool {
        let Some(name) = find(name).map(|d| d.name) else {
            // Functions of this workbook, or ones not known here.
            for a in args {
                self.many(a);
            }
            return true;
        };
        match name {
            ARRAY_CONSTANT | SPILL_RANGE | APPLY | "ANCHORARRAY" | "LAMBDA" | "MAP" | "REDUCE"
            | "SCAN" | "MAKEARRAY" | "BYROW" | "BYCOL" => return true,
            "LET" => return self.let_(args),
            _ => {}
        }
        let mut lifted = false;
        let mut given = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let many = self.many(a);
            given.push(many);
            match takes(name, i) {
                Takes::Whole => {}
                Takes::One => {
                    self.repeats |= many;
                    lifted |= many;
                }
                // The branch chosen can be a range.
                Takes::Branch => lifted |= many,
            }
        }
        if lifted {
            return true;
        }
        let given = |i: usize| given.get(i).copied().unwrap_or(false);
        match name {
            "FILTER" | "SORT" | "SORTBY" | "UNIQUE" | "SEQUENCE" | "RANDARRAY" | "TRANSPOSE"
            | "VSTACK" | "HSTACK" | "TAKE" | "DROP" | "TEXTSPLIT" | "FREQUENCY" | "MMULT"
            | "MINVERSE" | "INDIRECT" | "SWITCH" | "IFS" | "CELL" => true,
            "ROW" | "COLUMN" | "ISFORMULA" | "FORMULATEXT" => given(0),
            "AGGREGATE" => matches!(args[0], Expr::Number(n) if n >= 14.0) && given(3),
            "OFFSET" => given(0) || args.len() > 3,
            "INDEX" if !given(0) => false,
            "INDEX" => match args.get(2) {
                Some(col) => !picks_one(args.get(1)) || !picks_one(Some(col)),
                None => {
                    let one_line = self
                        .area(&args[0])
                        .is_some_and(|a| a.rows() == 1 || a.cols() == 1);
                    !(one_line && picks_one(args.get(1)))
                }
            },
            "XLOOKUP" => match (self.area(&args[1]), self.area(&args[2])) {
                (Some(keys), Some(results)) if keys.cols() == 1 => results.cols() > 1,
                (Some(_), Some(results)) => results.rows() > 1,
                _ => true,
            },
            _ => false,
        }
    }

    fn let_(&mut self, args: &'a [Expr]) -> bool {
        let before = self.variables.len();
        let (pairs, last) = args.as_chunks::<2>();
        for [name, value] in pairs {
            let many = self.many(value);
            if let Expr::Name(n) = name {
                self.variables.push((variable_name(n), many));
            }
        }
        let many = last.first().is_some_and(|e| self.many(e));
        self.variables.truncate(before);
        many
    }
}
