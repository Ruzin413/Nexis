//! Formulas as .xlsx files spell them: functions newer than the format have
//! a prefix, without which Excel shows `#NAME?`, and so have the variables of
//! LET and LAMBDA.

use crate::ast::{Expr, SINGLE, SPILL_RANGE};
use crate::coerce::text_eq;
use crate::eval::{find_name, variable_name};
use crate::functions::{base_name, is_array_formula_with_names, takes_one_value};
use crate::tables::TableRows;
use crate::value::CellAddr;
use crate::{CellSource, is_supported};

/// Functions of the first dynamic arrays, which have two prefixes.
const SHEET_FUNCTIONS: [&str; 2] = ["FILTER", "SORT"];

/// Functions Excel got after 2007, with those this crate does not calculate.
const NEW_FUNCTIONS: &[&str] = &[
    "ACOT",
    "ACOTH",
    "AGGREGATE",
    "ANCHORARRAY",
    "ARABIC",
    "ARRAYTOTEXT",
    "BASE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.DIST.RANGE",
    "BINOM.INV",
    "BITAND",
    "BITLSHIFT",
    "BITOR",
    "BITRSHIFT",
    "BITXOR",
    "BYCOL",
    "BYROW",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "COMBINA",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COT",
    "COTH",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "CSC",
    "CSCH",
    "DAYS",
    "DECIMAL",
    "DROP",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "FORMULATEXT",
    "GAMMA",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "GAUSS",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFNA",
    "IFS",
    "IMCOSH",
    "IMCOT",
    "IMCSC",
    "IMCSCH",
    "IMSEC",
    "IMSECH",
    "IMSINH",
    "IMTAN",
    "ISFORMULA",
    "ISOMITTED",
    "ISOWEEKNUM",
    "LAMBDA",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAKEARRAY",
    "MAP",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "MUNIT",
    "NEGBINOM.DIST",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NUMBERVALUE",
    "PDURATION",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "PERMUTATIONA",
    "PHI",
    "POISSON.DIST",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "REDUCE",
    "RRI",
    "SCAN",
    "SEC",
    "SECH",
    "SEQUENCE",
    "SHEET",
    "SHEETS",
    "SINGLE",
    "SKEW.P",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "VALUETOTEXT",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEIBULL.DIST",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "XOR",
    "Z.TEST",
];

/// A formula as a cell of an .xlsx file holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFormula {
    /// The text of the `<f>` element, without `=` and not yet escaped.
    pub text: String,
    /// Whether the file has to mark it as a dynamic array formula: `cm` on
    /// the cell, and `t="array"` with `ref` on the formula.
    pub array: bool,
}

/// The text to save for the formula in `cell`, typed or read from a file.
pub fn to_file_formula(expr: &Expr, cell: CellAddr, source: &dyn CellSource) -> FileFormula {
    let array = is_array_formula_with_names(expr, cell, source);
    let mut writer = Writer {
        cell,
        source,
        array,
        variables: Vec::new(),
    };
    let mut expr = expr.clone();
    writer.write(&mut expr, true);
    FileFormula {
        text: expr.to_formula(),
        array,
    }
}

/// Drops the prefixes from a formula read from a file, for showing it.
pub fn without_file_prefixes(expr: &mut Expr) {
    match expr {
        Expr::Name(n) => shorten(n),
        // Excel shows a whole table by its name alone.
        Expr::Table(r) if r.rows == TableRows::Data && r.columns.is_none() => {
            if let Some(name) = r.table.take() {
                *expr = Expr::Name(name);
            }
        }
        Expr::Call { name, .. } if name != SPILL_RANGE && name != SINGLE => shorten(name),
        _ => {}
    }
    for_each_part(expr, &mut |x| without_file_prefixes(x));
}

fn shorten(name: &mut String) {
    let short = variable_name(base_name(name));
    if short.len() < name.len() {
        *name = short.to_string();
    }
}

pub(crate) fn for_each_part(expr: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match expr {
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => f(x),
        Expr::Binary { first, rest } => {
            f(first);
            rest.iter_mut().for_each(|(_, x)| f(x));
        }
        Expr::Range(a, b) => {
            f(a);
            f(b);
        }
        Expr::Call { args, .. } => args.iter_mut().for_each(f),
        _ => {}
    }
}

struct Writer<'a> {
    cell: CellAddr,
    source: &'a dyn CellSource,
    array: bool,
    /// The variables known at the place that is being written.
    variables: Vec<String>,
}

impl Writer<'_> {
    fn is_variable(&self, name: &str) -> bool {
        self.variables.iter().any(|v| text_eq(v, name))
    }

    /// `one` tells that the place takes one value: there a plain formula
    /// picks the cell in its own row or column without being told by `@`.
    fn write(&mut self, e: &mut Expr, one: bool) {
        match e {
            Expr::Name(n) => {
                if self.is_variable(variable_name(n)) {
                    *n = variable(n);
                } else if let Some(t) = self.source.table(n)
                    && find_name(self.source, self.cell.sheet, n).is_none()
                {
                    *n = format!("{}[]", t.name);
                }
            }
            Expr::Table(r) => {
                if r.table.is_none() {
                    let own = self.source.table_at(self.cell);
                    r.table = own.map(|t| t.name.clone());
                }
                let mut text = String::new();
                let _ = r.write(&mut text, true);
                *e = Expr::Name(text);
            }
            Expr::Paren(x) => self.write(x, one),
            Expr::Range(a, b) => {
                self.write(a, false);
                self.write(b, false);
            }
            Expr::Call { name, args } if name == SINGLE && args.len() == 1 => {
                self.write(&mut args[0], one);
                if one && !self.array {
                    *e = args.remove(0);
                } else {
                    *name = "_xlfn.SINGLE".to_string();
                }
            }
            Expr::Call { name, args } => self.write_call(name, args),
            e => for_each_part(e, &mut |x| self.write(x, true)),
        }
    }

    fn write_call(&mut self, name: &mut String, args: &mut [Expr]) {
        let base = base_name(name);
        let known = self.variables.len();
        let new_name = if self.is_variable(variable_name(base)) {
            variable(base)
        } else if SHEET_FUNCTIONS.contains(&base) {
            format!("_xlfn._xlws.{base}")
        } else if NEW_FUNCTIONS.binary_search(&base).is_ok() {
            format!("_xlfn.{base}")
        } else if is_supported(base) {
            base.to_string()
        } else {
            // As it was read, prefix and all.
            name.clone()
        };
        match base {
            "LET" | "LAMBDA" => self.write_with_variables(base == "LET", args),
            _ => {
                for (i, a) in args.iter_mut().enumerate() {
                    self.write(a, takes_one_value(base, i));
                }
            }
        }
        self.variables.truncate(known);
        *name = new_name;
    }

    /// The arguments of LET, or of LAMBDA, where all but the last are names.
    fn write_with_variables(&mut self, is_let: bool, args: &mut [Expr]) {
        let last = args.len().saturating_sub(1);
        // The variable of a LET is known only after its value.
        let mut waiting = None;
        for (i, a) in args.iter_mut().enumerate() {
            match a {
                Expr::Name(n) if i < last && (!is_let || i % 2 == 0) => {
                    let short = variable_name(n).to_string();
                    *n = variable(n);
                    if is_let {
                        waiting = Some(short);
                    } else {
                        self.variables.push(short);
                    }
                }
                a => {
                    self.write(a, false);
                    self.variables.extend(waiting.take());
                }
            }
        }
    }
}

fn variable(name: &str) -> String {
    format!("_xlpm.{}", variable_name(name))
}

#[test]
fn new_functions_are_in_order() {
    assert!(NEW_FUNCTIONS.is_sorted());
}
