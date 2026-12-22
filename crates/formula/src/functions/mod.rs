//! Built-in functions.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::array::{View, combine, common_size};
use crate::ast::{APPLY, ARRAY_CONSTANT, Expr, RefTarget};
use crate::eval::{Eval, Operand, find_name, number_value};
use crate::value::{ErrorKind, Value};

mod arrays;
mod criteria;
mod dates;
mod finance;
mod info;
mod lambda;
mod logic;
mod lookup;
mod math;
mod number_format;
mod refs;
mod split;
mod stats;
mod text;

pub(crate) use criteria::resized;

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
    // OFFSET and INDIRECT are written (`refs::offset`, `refs::indirect`) but
    // left out until the graph follows the ranges they find
    // (`State::found`): without that, results could be stale.
    def("ANCHORARRAY", 1, 1, refs::spill_range),
    def("SINGLE", 1, 1, refs::single),
    def(ARRAY_CONSTANT, 2, usize::MAX, arrays::constant),
    def(APPLY, 1, usize::MAX, lambda::apply_call),
];

/// Drops the `_xlfn.` and `_xlws.` prefixes files use for newer functions.
fn base_name(mut name: &str) -> &str {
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
    let index = INDEX.get_or_init(|| DEFS.iter().map(|d| (d.name, d)).collect());
    let base = base_name(name);
    match index.get(base) {
        Some(d) => Some(d),
        None if base.bytes().any(|b| b.is_ascii_lowercase()) => {
            index.get(base.to_ascii_uppercase().as_str()).copied()
        }
        None => None,
    }
}

/// True for functions that must recompute on every recalculation.
pub fn is_volatile(name: &str) -> bool {
    let base = base_name(name);
    base.eq_ignore_ascii_case("NOW") || base.eq_ignore_ascii_case("TODAY")
}

/// True for functions that give their third argument the size of the first.
pub(crate) fn sums_resized(name: &str) -> bool {
    matches!(base_name(name), "SUMIF" | "AVERAGEIF")
}

/// True for functions that use only the position of a reference.
pub(crate) fn uses_position(name: &str) -> bool {
    matches!(base_name(name), "ROW" | "COLUMN" | "ROWS" | "COLUMNS")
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
        | "INDIRECT" => Takes::One,
        "IF" | "IFERROR" | "IFNA" | "CHOOSE" => branch(i > 0),
        "IFS" => branch(i % 2 == 1),
        "SWITCH" => branch(i > 0 && i.is_multiple_of(2)),
        "MATCH" | "XMATCH" | "VLOOKUP" | "HLOOKUP" | "RANK" | "RANK.EQ" | "RANK.AVG" => one(i != 1),
        "NETWORKDAYS" | "WORKDAY" => one(i < 2),
        "XLOOKUP" | "SUBTOTAL" | "NPV" | "TEXTSPLIT" => one(i == 0),
        "INDEX" | "OFFSET" => one(i > 0),
        "SUMIF" | "COUNTIF" | "AVERAGEIF" | "LARGE" | "SMALL" | "PERCENTILE" | "PERCENTILE.INC"
        | "PERCENTILE.EXC" | "QUARTILE" | "QUARTILE.INC" | "QUARTILE.EXC" | "IRR" | "TEXTJOIN" => {
            one(i == 1)
        }
        "TEXTBEFORE" | "TEXTAFTER" => one(i != 1 && i != 5),
        "COUNTIFS" => one(i % 2 == 1),
        "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => one(i > 0 && i.is_multiple_of(2)),
        _ => Takes::Whole,
    }
}

/// Functions that refuse a range where they take one value, though not an
/// array: they came to Excel from an add-in.
fn refuses_ranges(name: &str) -> bool {
    matches!(
        name,
        "EDATE" | "EOMONTH" | "WEEKNUM" | "NETWORKDAYS" | "WORKDAY" | "YEARFRAC" | "MROUND"
    )
}

/// False if the function gives one value whenever its one-value arguments do.
fn may_return_many(name: &str) -> bool {
    matches!(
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
            | APPLY
    )
}

/// False if the expression is sure to give one value.
fn may_be_many(e: &Expr) -> bool {
    match e {
        Expr::Ref(r) => !matches!(r.target, RefTarget::Cell(_) | RefTarget::Invalid),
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
