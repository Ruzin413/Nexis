//! Built-in functions.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::array::{View, combine, common_size};
use crate::ast::{APPLY, ARRAY_CONSTANT, Expr, INTERSECTION, RefTarget};
use crate::eval::{Eval, Operand, find_name, number_value};
use crate::value::{ErrorKind, Value};

mod arrays;
mod cash;
mod criteria;
mod database;
mod dates;
mod distributions;
mod finance;
pub(crate) mod forecast;
mod info;
mod lambda;
mod logic;
mod lookup;
mod math;
mod more_info;
mod more_math;
mod normal;
mod number_format;
mod numbers;
mod paired;
mod refs;
mod reshape;
mod shape;
mod special;
mod split;
mod stats;
mod text;

pub(crate) use criteria::resized;
pub use database::rows_that_meet;
pub use shape::{is_array_formula, is_array_formula_with_names};

pub(crate) type FnResult = Result<Operand, ErrorKind>;
type Impl = fn(&Eval, &[Expr]) -> FnResult;

struct Def {
    name: &'static str,
    min: usize,
    max: usize,
    imp: Impl,
    /// How it takes its arguments, one sign each and the last for all that
    /// follow: `1` one value, `.` a range or array. `?`: see [`takes`].
    takes: &'static str,
    /// Refuses a range where it takes one value: see [`refuses_ranges`].
    addin: bool,
    /// Can give an array: see [`may_return_many`].
    many: bool,
}

const MANY: usize = crate::parser::MAX_ARGS;

const fn def(name: &'static str, min: usize, max: usize, imp: Impl) -> Def {
    Def {
        name,
        min,
        max,
        imp,
        takes: "?",
        addin: false,
        many: false,
    }
}

/// A function of single values.
const fn new(name: &'static str, min: usize, max: usize, imp: Impl) -> Def {
    Def {
        takes: "1",
        ..def(name, min, max, imp)
    }
}

/// A function of whole ranges with one result.
const fn whole(name: &'static str, min: usize, max: usize, imp: Impl) -> Def {
    Def {
        takes: ".",
        ..def(name, min, max, imp)
    }
}

/// A function of whole ranges that can give an array.
const fn many(name: &'static str, min: usize, max: usize, imp: Impl) -> Def {
    Def {
        many: true,
        ..whole(name, min, max, imp)
    }
}

/// A function that takes some arguments as ranges.
const fn some(name: &'static str, min: usize, max: usize, takes: &'static str, imp: Impl) -> Def {
    Def {
        takes,
        ..def(name, min, max, imp)
    }
}

/// A function that came to Excel from an add-in.
const fn addin(name: &'static str, min: usize, max: usize, takes: &'static str, imp: Impl) -> Def {
    Def {
        addin: true,
        ..some(name, min, max, takes, imp)
    }
}

/// The functions by topic; each file has the list of its own.
static LISTS: &[&[Def]] = &[
    DEFS,
    cash::DEFS,
    database::DEFS,
    distributions::DEFS,
    forecast::DEFS,
    more_info::DEFS,
    more_math::DEFS,
    reshape::DEFS,
];

fn all() -> impl Iterator<Item = &'static Def> {
    LISTS.iter().flat_map(|list| list.iter())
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
    def("FILTER", 2, 3, arrays::filter),
    def("SORT", 1, 4, arrays::sort),
    def("SORTBY", 2, MANY, arrays::sortby),
    def("UNIQUE", 1, 3, arrays::unique),
    def("SEQUENCE", 1, 4, arrays::sequence),
    def("TRANSPOSE", 1, 1, arrays::transpose),
    def("VSTACK", 1, MANY, arrays::vstack),
    def("HSTACK", 1, MANY, arrays::hstack),
    def("TAKE", 2, 3, arrays::take),
    def("DROP", 2, 3, arrays::drop_),
    def("TEXTSPLIT", 2, 6, split::textsplit),
    def("TEXTBEFORE", 2, 6, split::textbefore),
    def("TEXTAFTER", 2, 6, split::textafter),
    def("LET", 3, MANY, lambda::let_),
    def("LAMBDA", 1, MANY, lambda::lambda),
    def("MAP", 2, MANY, lambda::map),
    def("REDUCE", 3, 3, lambda::reduce),
    def("SCAN", 3, 3, lambda::scan),
    def("MAKEARRAY", 3, 3, lambda::makearray),
    def("BYROW", 2, 2, lambda::byrow),
    def("BYCOL", 2, 2, lambda::bycol),
    def("ROW", 0, 1, refs::row),
    def("COLUMN", 0, 1, refs::column),
    def("ROWS", 1, 1, refs::rows),
    def("COLUMNS", 1, 1, refs::columns),
    def("OFFSET", 3, 5, refs::offset),
    def("INDIRECT", 1, 2, refs::indirect),
    def("CEILING.MATH", 1, 3, math::ceiling_math),
    def("FLOOR.MATH", 1, 3, math::floor_math),
    def("TRUNC", 1, 2, math::trunc),
    def("PI", 0, 0, numbers::pi),
    def("EXP", 1, 1, numbers::exp),
    def("LN", 1, 1, numbers::ln),
    def("LOG", 1, 2, numbers::log),
    def("LOG10", 1, 1, numbers::log10),
    def("SIN", 1, 1, numbers::sin),
    def("COS", 1, 1, numbers::cos),
    def("TAN", 1, 1, numbers::tan),
    def("ASIN", 1, 1, numbers::asin),
    def("ACOS", 1, 1, numbers::acos),
    def("ATAN", 1, 1, numbers::atan),
    def("ATAN2", 2, 2, numbers::atan2),
    def("SINH", 1, 1, numbers::sinh),
    def("COSH", 1, 1, numbers::cosh),
    def("TANH", 1, 1, numbers::tanh),
    def("DEGREES", 1, 1, numbers::degrees),
    def("RADIANS", 1, 1, numbers::radians),
    def("EVEN", 1, 1, numbers::even),
    def("ODD", 1, 1, numbers::odd),
    def("ISEVEN", 1, 1, numbers::iseven),
    def("ISODD", 1, 1, numbers::isodd),
    def("QUOTIENT", 2, 2, numbers::quotient),
    def("SUMSQ", 1, MANY, numbers::sumsq),
    def("FACT", 1, 1, numbers::fact),
    def("COMBIN", 2, 2, numbers::combin),
    def("COMBINA", 2, 2, numbers::combina),
    def("PERMUT", 2, 2, numbers::permut),
    def("GCD", 1, MANY, numbers::gcd),
    def("LCM", 1, MANY, numbers::lcm),
    def("ROMAN", 1, 2, numbers::roman),
    def("ARABIC", 1, 1, numbers::arabic),
    def("BASE", 2, 3, numbers::base),
    def("DECIMAL", 2, 2, numbers::decimal),
    def("RAND", 0, 0, numbers::rand),
    def("RANDBETWEEN", 2, 2, numbers::randbetween),
    def("RANDARRAY", 0, 5, numbers::randarray),
    def("CORREL", 2, 2, paired::correl),
    def("PEARSON", 2, 2, paired::correl),
    def("RSQ", 2, 2, paired::rsq),
    def("COVAR", 2, 2, paired::covariance_p),
    def("COVARIANCE.P", 2, 2, paired::covariance_p),
    def("COVARIANCE.S", 2, 2, paired::covariance_s),
    def("SLOPE", 2, 2, paired::slope),
    def("INTERCEPT", 2, 2, paired::intercept),
    def("FORECAST", 3, 3, paired::forecast),
    def("FORECAST.LINEAR", 3, 3, paired::forecast),
    def("STEYX", 2, 2, paired::steyx),
    def("SUMXMY2", 2, 2, paired::sumxmy2),
    def("SUMX2MY2", 2, 2, paired::sumx2my2),
    def("SUMX2PY2", 2, 2, paired::sumx2py2),
    def("FREQUENCY", 2, 2, paired::frequency),
    def("MMULT", 2, 2, paired::mmult),
    def("MDETERM", 1, 1, paired::mdeterm),
    def("MINVERSE", 1, 1, paired::minverse),
    def("NORM.DIST", 4, 4, normal::norm_dist),
    def("NORMDIST", 4, 4, normal::norm_dist),
    def("NORM.S.DIST", 2, 2, normal::norm_s_dist),
    def("NORMSDIST", 1, 1, normal::norm_s_dist),
    def("NORM.INV", 3, 3, normal::norm_inv),
    def("NORMINV", 3, 3, normal::norm_inv),
    def("NORM.S.INV", 1, 1, normal::norm_s_inv),
    def("NORMSINV", 1, 1, normal::norm_s_inv),
    def("STANDARDIZE", 3, 3, normal::standardize),
    def("IPMT", 4, 6, finance::ipmt),
    def("PPMT", 4, 6, finance::ppmt),
    def("CUMIPMT", 6, 6, finance::cumipmt),
    def("CUMPRINC", 6, 6, finance::cumprinc),
    def("EFFECT", 2, 2, finance::effect),
    def("NOMINAL", 2, 2, finance::nominal),
    def("SLN", 3, 3, finance::sln),
    def("SYD", 4, 4, finance::syd),
    def("DB", 4, 5, finance::db),
    def("DDB", 4, 5, finance::ddb),
    def("XNPV", 3, 3, finance::xnpv),
    def("XIRR", 2, 3, finance::xirr),
    def("DAYS", 2, 2, dates::days),
    def("DAYS360", 2, 3, dates::days360),
    def("ISOWEEKNUM", 1, 1, dates::isoweeknum),
    def("DATEVALUE", 1, 1, dates::datevalue),
    def("TIMEVALUE", 1, 1, dates::timevalue),
    def("ISERR", 1, 1, info::iserr),
    def("ISNA", 1, 1, info::isna),
    def("ISLOGICAL", 1, 1, info::islogical),
    def("ISNONTEXT", 1, 1, info::isnontext),
    def("ISREF", 1, 1, info::isref),
    def("N", 1, 1, info::n),
    def("T", 1, 1, info::t),
    def("TYPE", 1, 1, info::type_),
    def("ERROR.TYPE", 1, 1, info::error_type),
    def("ADDRESS", 2, 5, refs::address),
    def("HYPERLINK", 1, 2, refs::hyperlink),
    def("AGGREGATE", 3, MANY, stats::aggregate),
    def("AVERAGEA", 1, MANY, stats::averagea),
    def("MAXA", 1, MANY, stats::maxa),
    def("MINA", 1, MANY, stats::mina),
    def("VARA", 1, MANY, stats::vara),
    def("STDEVA", 1, MANY, stats::stdeva),
    def("STDEVPA", 1, MANY, stats::stdevpa),
    def("VARPA", 1, MANY, stats::varpa),
    def("GEOMEAN", 1, MANY, stats::geomean),
    def("HARMEAN", 1, MANY, stats::harmean),
    def("AVEDEV", 1, MANY, stats::avedev),
    def("DEVSQ", 1, MANY, stats::devsq),
    def("PERCENTRANK", 2, 3, stats::percentrank_inc),
    def("PERCENTRANK.INC", 2, 3, stats::percentrank_inc),
    def("PERCENTRANK.EXC", 2, 3, stats::percentrank_exc),
    def("TRIMMEAN", 2, 2, stats::trimmean),
    def("LOOKUP", 2, 3, lookup::lookup),
    def("XOR", 1, MANY, logic::xor),
    def("CLEAN", 1, 1, text::clean),
    // Bytes are letters unless the system writes Chinese or Japanese.
    new("LEFTB", 1, 2, text::left),
    new("RIGHTB", 1, 2, text::right),
    new("MIDB", 3, 3, text::mid),
    new("LENB", 1, 1, text::len),
    new("FINDB", 2, 3, text::find),
    new("SEARCHB", 2, 3, text::search),
    new("REPLACEB", 4, 4, text::replace),
    def("FIXED", 1, 3, text::fixed),
    def("DOLLAR", 1, 2, text::dollar),
    def("NUMBERVALUE", 1, 3, text::numbervalue),
    def("AREAS", 1, 1, refs::areas),
    def("ISFORMULA", 1, 1, info::isformula),
    def("FORMULATEXT", 1, 1, info::formulatext),
    def("CELL", 1, 2, info::cell),
    def("INFO", 1, 1, info::info),
    def("ANCHORARRAY", 1, 1, refs::spill_range),
    def("SINGLE", 1, 1, refs::single),
    def(INTERSECTION, 2, 2, refs::intersection),
    def(ARRAY_CONSTANT, 2, usize::MAX, arrays::constant),
    def(APPLY, 1, usize::MAX, lambda::apply_call),
];

/// Drops the `_xlfn.` and `_xlws.` prefixes files use for newer functions.
pub(crate) fn base_name(mut name: &str) -> &str {
    for prefix in ["_xlfn.", "_xlws."] {
        if name
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        {
            name = &name[prefix.len()..];
        }
    }
    name
}

fn find(name: &str) -> Option<&'static Def> {
    static INDEX: OnceLock<HashMap<&str, &Def>> = OnceLock::new();
    let index = INDEX.get_or_init(|| all().map(|d| (d.name, d)).collect());
    let base = base_name(name);
    match index.get(base) {
        Some(d) => Some(d),
        None if base.bytes().any(|b| b.is_ascii_lowercase()) => {
            index.get(base.to_ascii_uppercase().as_str()).copied()
        }
        None => None,
    }
}

/// Every function with the fewest and the most arguments it takes.
#[cfg(test)]
pub(crate) fn limits() -> impl Iterator<Item = (&'static str, usize, usize)> {
    all().map(|d| (d.name, d.min, d.max))
}

/// True for functions that must recompute on every recalculation.
pub fn is_volatile(name: &str) -> bool {
    let base = base_name(name);
    ["NOW", "TODAY", "RAND", "RANDBETWEEN", "RANDARRAY"]
        .iter()
        .any(|v| base.eq_ignore_ascii_case(v))
}

/// True for functions that read cells their arguments do not name.
pub(crate) fn finds_ranges(name: &str) -> bool {
    matches!(base_name(name), "OFFSET" | "INDIRECT")
}

/// True for functions whose result changes when rows are hidden or shown.
pub(crate) fn sees_hidden_rows(name: &str) -> bool {
    matches!(base_name(name), "SUBTOTAL" | "AGGREGATE")
}

/// True for functions that give their third argument the size of the first.
pub(crate) fn sums_resized(name: &str) -> bool {
    matches!(base_name(name), "SUMIF" | "AVERAGEIF")
}

/// True if argument `i` of the function counts only by its position.
pub(crate) fn uses_position(name: &str, i: usize, args: &[Expr]) -> bool {
    match base_name(name) {
        "ROW" | "COLUMN" | "ROWS" | "COLUMNS" | "AREAS" | "SHEET" | "SHEETS" => true,
        "OFFSET" => i == 0,
        "CELL" => matches!(
            args.first(),
            Some(Expr::Text(t)) if i == 1 && info::cell_uses_position(t)
        ),
        _ => false,
    }
}

/// True for functions that ask about the formula of a cell.
pub(crate) fn asks_formula(name: &str) -> bool {
    matches!(base_name(name), "ISFORMULA" | "FORMULATEXT")
}

/// How a function takes an argument when arrays are wanted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    /// The whole range or array.
    Whole,
    /// One value: an array there means one call for each of its values.
    One,
    /// One value that is only evaluated if it is needed.
    Branch,
}

fn takes(name: &str, i: usize) -> Takes {
    let one = |yes: bool| if yes { Takes::One } else { Takes::Whole };
    let branch = |yes: bool| if yes { Takes::Branch } else { Takes::One };
    match name {
        "ABS" | "INT" | "SIGN" | "SQRT" | "MOD" | "POWER" | "ROUND" | "ROUNDUP" | "ROUNDDOWN"
        | "MROUND" | "CEILING" | "FLOOR" | "LEN" | "LEFT" | "RIGHT" | "MID" | "TRIM" | "UPPER"
        | "LOWER" | "PROPER" | "CONCATENATE" | "SUBSTITUTE" | "REPLACE" | "FIND" | "SEARCH"
        | "VALUE" | "TEXT" | "EXACT" | "REPT" | "CHAR" | "CODE" | "UNICHAR" | "UNICODE"
        | "DATE" | "YEAR" | "MONTH" | "DAY" | "HOUR" | "MINUTE" | "SECOND" | "TIME" | "WEEKDAY"
        | "EDATE" | "EOMONTH" | "WEEKNUM" | "DATEDIF" | "YEARFRAC" | "PMT" | "PV" | "FV"
        | "NPER" | "RATE" | "NOT" | "ISBLANK" | "ISNUMBER" | "ISTEXT" | "ISERROR" | "SEQUENCE"
        | "INDIRECT" | "CEILING.MATH" | "FLOOR.MATH" | "TRUNC" | "EXP" | "LN" | "LOG" | "LOG10"
        | "SIN" | "COS" | "TAN" | "ASIN" | "ACOS" | "ATAN" | "ATAN2" | "SINH" | "COSH" | "TANH"
        | "DEGREES" | "RADIANS" | "EVEN" | "ODD" | "ISEVEN" | "ISODD" | "QUOTIENT" | "FACT"
        | "COMBIN" | "COMBINA" | "PERMUT" | "ROMAN" | "ARABIC" | "BASE" | "DECIMAL"
        | "RANDBETWEEN" | "NORM.DIST" | "NORMDIST" | "NORM.S.DIST" | "NORMSDIST" | "NORM.INV"
        | "NORMINV" | "NORM.S.INV" | "NORMSINV" | "STANDARDIZE" | "IPMT" | "PPMT" | "CUMIPMT"
        | "CUMPRINC" | "EFFECT" | "NOMINAL" | "SLN" | "SYD" | "DB" | "DDB" | "DAYS" | "DAYS360"
        | "ISOWEEKNUM" | "DATEVALUE" | "TIMEVALUE" | "ISERR" | "ISNA" | "ISLOGICAL"
        | "ISNONTEXT" | "ERROR.TYPE" | "ADDRESS" | "HYPERLINK" | "FIXED" | "DOLLAR"
        | "NUMBERVALUE" | "CLEAN" | "INFO" => Takes::One,
        "IF" | "IFERROR" | "IFNA" | "CHOOSE" => branch(i > 0),
        "IFS" => branch(i % 2 == 1),
        "SWITCH" => branch(i > 0 && i.is_multiple_of(2)),
        "MATCH" | "XMATCH" | "VLOOKUP" | "HLOOKUP" | "RANK" | "RANK.EQ" | "RANK.AVG" => one(i != 1),
        "NETWORKDAYS" | "WORKDAY" => one(i < 2),
        "XLOOKUP" | "SUBTOTAL" | "NPV" | "TEXTSPLIT" | "LOOKUP" | "FORECAST"
        | "FORECAST.LINEAR" | "XNPV" | "CELL" => one(i == 0),
        "AGGREGATE" => one(i < 2),
        "INDEX" | "OFFSET" => one(i > 0),
        "SUMIF" | "COUNTIF" | "AVERAGEIF" | "LARGE" | "SMALL" | "PERCENTILE" | "PERCENTILE.INC"
        | "PERCENTILE.EXC" | "QUARTILE" | "QUARTILE.INC" | "QUARTILE.EXC" | "IRR" | "TEXTJOIN" => {
            one(i == 1)
        }
        "PERCENTRANK" | "PERCENTRANK.INC" | "PERCENTRANK.EXC" | "TRIMMEAN" => one(i > 0),
        "XIRR" => one(i == 2),
        "TEXTBEFORE" | "TEXTAFTER" => one(i != 1 && i != 5),
        "COUNTIFS" => one(i % 2 == 1),
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => one(i > 0 && i.is_multiple_of(2)),
        _ => {
            let signs = find(name).map_or("", |d| d.takes).as_bytes();
            one(signs.get(i).or(signs.last()) == Some(&b'1'))
        }
    }
}

/// True if a plain formula takes one value of a range in argument `i` of the
/// function.
pub(crate) fn takes_one_value(name: &str, i: usize) -> bool {
    takes(name, i) == Takes::One
}

/// Functions that refuse a range where they take one value, though not an
/// array: they came to Excel from an add-in.
fn refuses_ranges(name: &str) -> bool {
    let listed = matches!(
        name,
        "EDATE"
            | "EOMONTH"
            | "WEEKNUM"
            | "NETWORKDAYS"
            | "WORKDAY"
            | "YEARFRAC"
            | "MROUND"
            | "ISEVEN"
            | "ISODD"
            | "QUOTIENT"
            | "RANDBETWEEN"
            | "EFFECT"
            | "NOMINAL"
            | "CUMIPMT"
            | "CUMPRINC"
            | "XNPV"
            | "XIRR"
    );
    listed || find(name).is_some_and(|d| d.addin)
}

/// False if the function gives one value whenever its one-value arguments do.
fn may_return_many(name: &str) -> bool {
    let listed = matches!(
        name,
        "INDEX"
            | "CHOOSE"
            | "XLOOKUP"
            | "IF"
            | "IFS"
            | "SWITCH"
            | "IFERROR"
            | "IFNA"
            | "FILTER"
            | "SORT"
            | "SORTBY"
            | "UNIQUE"
            | "SEQUENCE"
            | "RANDARRAY"
            | "FREQUENCY"
            | "MMULT"
            | "MINVERSE"
            | "AGGREGATE"
            | "ISFORMULA"
            | "FORMULATEXT"
            | "N"
            | "T"
            | "HYPERLINK"
            | "LOOKUP"
            | "TRANSPOSE"
            | "VSTACK"
            | "HSTACK"
            | "TAKE"
            | "DROP"
            | "TEXTSPLIT"
            | "TEXTBEFORE"
            | "TEXTAFTER"
            | "LET"
            | "LAMBDA"
            | "MAP"
            | "REDUCE"
            | "SCAN"
            | "MAKEARRAY"
            | "BYROW"
            | "BYCOL"
            | "ROW"
            | "COLUMN"
            | "OFFSET"
            | "INDIRECT"
            | "ANCHORARRAY"
            | ARRAY_CONSTANT
            | INTERSECTION
            | APPLY
    );
    listed || find(name).is_some_and(|d| d.many)
}

/// False if the expression is sure to give one value.
pub(crate) fn may_be_many(e: &Expr) -> bool {
    match e {
        Expr::Ref(r) => !matches!(r.target, RefTarget::Cell(_) | RefTarget::Invalid),
        Expr::Table(r) => !r.is_one_cell(),
        Expr::Name(_) | Expr::Range(..) => true,
        Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => may_be_many(x),
        Expr::Binary { first, rest } => {
            may_be_many(first) || rest.iter().any(|(_, x)| may_be_many(x))
        }
        Expr::Call { name, args } => match find(name) {
            Some(d) => {
                may_return_many(d.name)
                    || args
                        .iter()
                        .enumerate()
                        .any(|(i, a)| takes(d.name, i) != Takes::Whole && may_be_many(a))
            }
            None => true,
        },
        _ => false,
    }
}

/// True if this engine implements the function.
pub fn is_supported(name: &str) -> bool {
    find(name).is_some()
}

pub(crate) fn call(ev: &Eval, name: &str, args: &[Expr]) -> Operand {
    let error = |k| Operand::Value(Value::Error(k));
    let result = match (ev.variable(name), find(name)) {
        (Some(Operand::Lambda(f)), _) => lambda::call(ev, f, args),
        (_, Some(d)) if args.len() < d.min || args.len() > d.max => Err(ErrorKind::Value),
        (_, Some(d)) if ev.array => call_with_arrays(ev, d, args),
        (_, Some(d)) => (d.imp)(ev, args),
        (Some(Operand::Value(Value::Error(k))), None) => Err(*k),
        (_, None) => match find_name(ev.src, ev.ctx.cell.sheet, name) {
            Some(_) => match ev.eval(&Expr::Name(name.to_string())) {
                Operand::Lambda(f) => lambda::call(ev, &f, args),
                Operand::Value(Value::Error(k)) => Err(k),
                _ => Err(ErrorKind::Ref),
            },
            None => Err(ErrorKind::Name),
        },
    };
    result.unwrap_or_else(error)
}

/// Calls a function once for each value of the arrays given where it takes
/// one value, or just once if there are none.
fn call_with_arrays(ev: &Eval, d: &Def, args: &[Expr]) -> FnResult {
    let takes_one = |i: usize, a: &Expr| *a != Expr::Missing && takes(d.name, i) == Takes::One;
    let candidate = |(i, a): (usize, &Expr)| takes_one(i, a) && may_be_many(a);
    if !args.iter().enumerate().any(candidate) {
        return (d.imp)(ev, args);
    }
    let mut exprs = args.to_vec();
    let mut slots = Vec::with_capacity(args.len());
    let mut many = false;
    for (i, a) in args.iter().enumerate() {
        if takes_one(i, a) {
            let op = ev.eval(a);
            if op.is_many() {
                if matches!(op, Operand::Ref(_)) && refuses_ranges(d.name) {
                    return Err(ErrorKind::Value);
                }
                many = true;
            }
            exprs[i] = Eval::placeholder(slots.len());
            slots.push(op);
        }
    }
    if !many {
        return (d.imp)(
            &Eval {
                slots: &slots,
                ..*ev
            },
            &exprs,
        );
    }
    // Arguments that are one value each, by slot; the others stay whole.
    let mut each: Vec<(usize, View)> = Vec::new();
    for (i, op) in slots.iter_mut().enumerate() {
        let op = std::mem::replace(op, Operand::Value(Value::Blank));
        each.push((i, View::of(ev, op)));
    }
    let wanted = if d.name == "IF" {
        conditions(ev, &each[0].1)?
    } else {
        [true, true]
    };
    for (i, a) in args.iter().enumerate() {
        if *a == Expr::Missing || takes(d.name, i) == Takes::One {
            continue;
        }
        let slot = slots.len();
        if takes(d.name, i) == Takes::Whole {
            slots.push(ev.eval(a));
        } else {
            if d.name == "IF" && !wanted[i - 1] {
                continue;
            }
            slots.push(Operand::Value(Value::Blank));
            each.push((slot, View::of(ev, ev.eval(a))));
        }
        exprs[i] = Eval::placeholder(slot);
    }
    let (numbers, views): (Vec<usize>, Vec<View>) = each.into_iter().unzip();
    // Refuse at once what would only end at the limit on work.
    let reads: u64 = slots
        .iter()
        .filter_map(|op| match op {
            Operand::Ref(a) => Some(ev.extent(a)),
            _ => None,
        })
        .map(|(r, c)| u64::from(r) * u64::from(c))
        .sum();
    let (_, (rows, cols)) = common_size(&views);
    let calls = (u64::from(rows) + 1) * (u64::from(cols) + 1);
    ev.can_afford(calls.saturating_mul(reads))?;
    let array = combine(ev, &views, &mut |r, c| {
        ev.charge(1)?;
        for (slot, v) in numbers.iter().zip(&views) {
            slots[*slot] = Operand::Value(v.broadcast(ev, r, c));
        }
        let inner = Eval {
            slots: &slots,
            ..*ev
        };
        Ok(match (d.imp)(&inner, &exprs) {
            Ok(op) => inner.deref(op),
            Err(k) => Value::Error(k),
        })
    })?;
    Ok(array.operand())
}

/// Whether any of the conditions of IF is true, and any false.
fn conditions(ev: &Eval, v: &View) -> Result<[bool; 2], ErrorKind> {
    let (rows, cols) = v.stored();
    ev.charge(u64::from(rows) * u64::from(cols))?;
    let mut found = [false; 2];
    for r in 0..rows {
        for c in 0..cols {
            if let Ok(yes) = crate::coerce::to_bool(&v.get(ev, r, c)) {
                found[usize::from(!yes)] = true;
            }
        }
    }
    Ok(found)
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
