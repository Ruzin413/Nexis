//! Built-in functions.

use crate::ast::Expr;
use crate::eval::{Eval, Operand, number_value};
use crate::value::{ErrorKind, Value};

mod criteria;
mod dates;
mod info;
mod logic;
mod lookup;
mod math;
mod stats;
mod text;

pub(crate) type FnResult = Result<Operand, ErrorKind>;
type Impl = fn(&Eval, &[Expr]) -> FnResult;

struct Def {
    name: &'static str,
    min: usize,
    max: usize,
    imp: Impl,
}

const MANY: usize = crate::parser::MAX_ARGS;

const fn def(name: &'static str, min: usize, max: usize, imp: Impl) -> Def {
    Def {
        name,
        min,
        max,
        imp,
    }
}

static DEFS: &[Def] = &[
    def("SUM", 1, MANY, math::sum),
    def("PRODUCT", 1, MANY, math::product),
    def("ROUND", 2, 2, math::round),
    def("ROUNDUP", 2, 2, math::roundup),
    def("ROUNDDOWN", 2, 2, math::rounddown),
    def("INT", 1, 1, math::int),
    def("MOD", 2, 2, math::modulo),
    def("ABS", 1, 1, math::abs),
    def("SQRT", 1, 1, math::sqrt),
    def("POWER", 2, 2, math::power),
    def("SIGN", 1, 1, math::sign),
    def("AVERAGE", 1, MANY, stats::average),
    def("COUNT", 1, MANY, stats::count),
    def("COUNTA", 1, MANY, stats::counta),
    def("COUNTBLANK", 1, 1, stats::countblank),
    def("MIN", 1, MANY, stats::min),
    def("MAX", 1, MANY, stats::max),
    def("MEDIAN", 1, MANY, stats::median),
    def("STDEV.S", 1, MANY, stats::stdev_s),
    def("VAR.S", 1, MANY, stats::var_s),
    def("LARGE", 2, 2, stats::large),
    def("SMALL", 2, 2, stats::small),
    def("RANK.EQ", 2, 3, stats::rank_eq),
    def("IF", 2, 3, logic::if_),
    def("IFS", 2, MANY, logic::ifs),
    def("IFERROR", 2, 2, logic::iferror),
    def("IFNA", 2, 2, logic::ifna),
    def("AND", 1, MANY, logic::and),
    def("OR", 1, MANY, logic::or),
    def("NOT", 1, 1, logic::not),
    def("SWITCH", 3, MANY, logic::switch),
    def("TRUE", 0, 0, logic::true_),
    def("FALSE", 0, 0, logic::false_),
    def("SUMIF", 2, 3, criteria::sumif),
    def("SUMIFS", 3, MANY, criteria::sumifs),
    def("COUNTIF", 2, 2, criteria::countif),
    def("COUNTIFS", 2, MANY, criteria::countifs),
    def("AVERAGEIF", 2, 3, criteria::averageif),
    def("VLOOKUP", 3, 4, lookup::vlookup),
    def("HLOOKUP", 3, 4, lookup::hlookup),
    def("XLOOKUP", 3, 6, lookup::xlookup),
    def("INDEX", 2, 4, lookup::index),
    def("MATCH", 2, 3, lookup::match_),
    def("LEFT", 1, 2, text::left),
    def("RIGHT", 1, 2, text::right),
    def("MID", 3, 3, text::mid),
    def("LEN", 1, 1, text::len),
    def("TRIM", 1, 1, text::trim),
    def("UPPER", 1, 1, text::upper),
    def("LOWER", 1, 1, text::lower),
    def("PROPER", 1, 1, text::proper),
    def("CONCAT", 1, MANY, text::concat),
    def("TEXTJOIN", 3, MANY, text::textjoin),
    def("SUBSTITUTE", 3, 4, text::substitute),
    def("FIND", 2, 3, text::find),
    def("SEARCH", 2, 3, text::search),
    def("VALUE", 1, 1, text::value),
    def("DATE", 3, 3, dates::date),
    def("YEAR", 1, 1, dates::year),
    def("MONTH", 1, 1, dates::month),
    def("DAY", 1, 1, dates::day),
    def("WEEKDAY", 1, 2, dates::weekday),
    def("EDATE", 2, 2, dates::edate),
    def("EOMONTH", 2, 2, dates::eomonth),
    def("TODAY", 0, 0, dates::today),
    def("NOW", 0, 0, dates::now),
    def("ISBLANK", 1, 1, info::isblank),
    def("ISNUMBER", 1, 1, info::isnumber),
    def("ISTEXT", 1, 1, info::istext),
    def("ISERROR", 1, 1, info::iserror),
];

/// Drops the `_xlfn.` and `_xlws.` prefixes files use for newer functions.
fn base_name(name: &str) -> &str {
    for prefix in ["_xlfn.", "_xlws."] {
        if name
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        {
            return &name[prefix.len()..];
        }
    }
    name
}

fn find(name: &str) -> Option<&'static Def> {
    let base = base_name(name);
    DEFS.iter().find(|d| d.name.eq_ignore_ascii_case(base))
}

/// True for functions that must recompute on every recalculation.
pub fn is_volatile(name: &str) -> bool {
    let base = base_name(name);
    base.eq_ignore_ascii_case("NOW") || base.eq_ignore_ascii_case("TODAY")
}

/// True if this engine implements the function.
pub fn is_supported(name: &str) -> bool {
    find(name).is_some()
}

pub(crate) fn call(ev: &Eval, name: &str, args: &[Expr]) -> Operand {
    let result = match find(name) {
        None => Err(ErrorKind::Name),
        Some(d) if args.len() < d.min || args.len() > d.max => Err(ErrorKind::Value),
        Some(d) => (d.imp)(ev, args),
    };
    result.unwrap_or_else(|k| Operand::Value(Value::Error(k)))
}

pub(crate) fn num(n: f64) -> FnResult {
    match number_value(n) {
        Value::Error(k) => Err(k),
        v => Ok(Operand::Value(v)),
    }
}

pub(crate) fn val(v: impl Into<Value>) -> FnResult {
    Ok(Operand::Value(v.into()))
}

/// Evaluates a chosen result argument; an empty one gives 0, as in `IF(A1,,1)`.
pub(crate) fn branch(ev: &Eval, e: &Expr) -> FnResult {
    match e {
        Expr::Missing => val(0.0),
        e => Ok(ev.eval(e)),
    }
}
