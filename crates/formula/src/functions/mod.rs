//! Built-in functions.

use crate::ast::Expr;
use crate::eval::{Eval, Operand, number_value};
use crate::value::{ErrorKind, Value};

mod criteria;
mod dates;
mod finance;
mod info;
mod logic;
mod lookup;
mod math;
mod number_format;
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
    def("SUMPRODUCT", 1, MANY, math::sumproduct),
    def("SUBTOTAL", 2, MANY, stats::subtotal),
    def("ROUND", 2, 2, math::round),
    def("ROUNDUP", 2, 2, math::roundup),
    def("ROUNDDOWN", 2, 2, math::rounddown),
    def("INT", 1, 1, math::int),
    def("MOD", 2, 2, math::modulo),
    def("ABS", 1, 1, math::abs),
    def("SQRT", 1, 1, math::sqrt),
    def("POWER", 2, 2, math::power),
    def("SIGN", 1, 1, math::sign),
    def("MROUND", 2, 2, math::mround),
    def("CEILING", 2, 2, math::ceiling),
    def("FLOOR", 2, 2, math::floor),
    def("AVERAGE", 1, MANY, stats::average),
    def("COUNT", 1, MANY, stats::count),
    def("COUNTA", 1, MANY, stats::counta),
    def("COUNTBLANK", 1, 1, stats::countblank),
    def("MIN", 1, MANY, stats::min),
    def("MAX", 1, MANY, stats::max),
    def("MEDIAN", 1, MANY, stats::median),
    def("STDEV.S", 1, MANY, stats::stdev_s),
    def("VAR.S", 1, MANY, stats::var_s),
    def("STDEV", 1, MANY, stats::stdev_s),
    def("STDEV.P", 1, MANY, stats::stdev_p),
    def("STDEVP", 1, MANY, stats::stdev_p),
    def("VAR", 1, MANY, stats::var_s),
    def("VAR.P", 1, MANY, stats::var_p),
    def("VARP", 1, MANY, stats::var_p),
    def("MODE", 1, MANY, stats::mode),
    def("MODE.SNGL", 1, MANY, stats::mode),
    def("PERCENTILE", 2, 2, stats::percentile_inc),
    def("PERCENTILE.INC", 2, 2, stats::percentile_inc),
    def("PERCENTILE.EXC", 2, 2, stats::percentile_exc),
    def("QUARTILE", 2, 2, stats::quartile_inc),
    def("QUARTILE.INC", 2, 2, stats::quartile_inc),
    def("QUARTILE.EXC", 2, 2, stats::quartile_exc),
    def("LARGE", 2, 2, stats::large),
    def("SMALL", 2, 2, stats::small),
    def("RANK", 2, 3, stats::rank_eq),
    def("RANK.EQ", 2, 3, stats::rank_eq),
    def("RANK.AVG", 2, 3, stats::rank_avg),
    def("PMT", 3, 5, finance::pmt),
    def("PV", 3, 5, finance::pv),
    def("FV", 3, 5, finance::fv),
    def("NPER", 3, 5, finance::nper),
    def("RATE", 3, 6, finance::rate),
    def("NPV", 2, MANY, finance::npv),
    def("IRR", 1, 2, finance::irr),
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
    def("AVERAGEIFS", 3, MANY, criteria::averageifs),
    def("MAXIFS", 3, MANY, criteria::maxifs),
    def("MINIFS", 3, MANY, criteria::minifs),
    def("VLOOKUP", 3, 4, lookup::vlookup),
    def("HLOOKUP", 3, 4, lookup::hlookup),
    def("XLOOKUP", 3, 6, lookup::xlookup),
    def("XMATCH", 2, 4, lookup::xmatch),
    def("CHOOSE", 2, MANY, lookup::choose),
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
    def("CONCATENATE", 1, MANY, text::concatenate),
    def("CONCAT", 1, MANY, text::concat),
    def("TEXTJOIN", 3, MANY, text::textjoin),
    def("SUBSTITUTE", 3, 4, text::substitute),
    def("FIND", 2, 3, text::find),
    def("SEARCH", 2, 3, text::search),
    def("VALUE", 1, 1, text::value),
    def("REPLACE", 4, 4, text::replace),
    def("TEXT", 2, 2, text::text),
    def("EXACT", 2, 2, text::exact),
    def("REPT", 2, 2, text::rept),
    def("CHAR", 1, 1, text::char_),
    def("CODE", 1, 1, text::code),
    def("UNICHAR", 1, 1, text::unichar),
    def("UNICODE", 1, 1, text::unicode),
    def("DATE", 3, 3, dates::date),
    def("YEAR", 1, 1, dates::year),
    def("MONTH", 1, 1, dates::month),
    def("DAY", 1, 1, dates::day),
    def("WEEKDAY", 1, 2, dates::weekday),
    def("EDATE", 2, 2, dates::edate),
    def("EOMONTH", 2, 2, dates::eomonth),
    def("NETWORKDAYS", 2, 3, dates::networkdays),
    def("WORKDAY", 2, 3, dates::workday),
    def("WEEKNUM", 1, 2, dates::weeknum),
    def("DATEDIF", 3, 3, dates::datedif),
    def("YEARFRAC", 2, 3, dates::yearfrac),
    def("HOUR", 1, 1, dates::hour),
    def("MINUTE", 1, 1, dates::minute),
    def("SECOND", 1, 1, dates::second),
    def("TIME", 3, 3, dates::time),
    def("TODAY", 0, 0, dates::today),
    def("NOW", 0, 0, dates::now),
    def("ISBLANK", 1, 1, info::isblank),
    def("ISNUMBER", 1, 1, info::isnumber),
    def("ISTEXT", 1, 1, info::istext),
    def("ISERROR", 1, 1, info::iserror),
    def("NA", 0, 0, info::na),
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

/// True for functions whose result can be a range of cells.
pub(crate) fn may_return_area(name: &str) -> bool {
    matches!(base_name(name), "INDEX" | "CHOOSE" | "XLOOKUP")
}

/// True if argument `i` of the function is one value, so that a range given
/// there inside an array expression means one call for each of its cells.
pub(crate) fn takes_one_value(name: &str, i: usize) -> bool {
    match base_name(name) {
        "ABS" | "INT" | "SIGN" | "SQRT" | "MOD" | "POWER" | "ROUND" | "ROUNDUP" | "ROUNDDOWN"
        | "CEILING" | "FLOOR" | "LEN" | "LEFT" | "RIGHT" | "MID" | "TRIM" | "UPPER" | "LOWER"
        | "PROPER" | "SUBSTITUTE" | "REPLACE" | "FIND" | "SEARCH" | "VALUE" | "TEXT" | "EXACT"
        | "REPT" | "CHAR" | "CODE" | "UNICHAR" | "UNICODE" | "DATE" | "YEAR" | "MONTH" | "DAY"
        | "HOUR" | "MINUTE" | "SECOND" | "TIME" | "WEEKDAY" | "IF" | "IFERROR" | "IFNA" | "NOT"
        | "ISBLANK" | "ISNUMBER" | "ISTEXT" | "ISERROR" => true,
        "MATCH" | "XMATCH" | "VLOOKUP" | "HLOOKUP" | "RANK" | "RANK.EQ" => i == 0,
        "SUMIF" | "COUNTIF" | "AVERAGEIF" | "LARGE" | "SMALL" => i == 1,
        "COUNTIFS" => i % 2 == 1,
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => i > 0 && i.is_multiple_of(2),
        _ => false,
    }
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
