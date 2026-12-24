//! Functions about references: ROW, COLUMNS, OFFSET, INDIRECT, `A1#`, `@`.

use super::{FnResult, num, val};
use crate::array::Array;
use crate::ast::{Expr, sheet_needs_quotes};
use crate::coerce::utf16_len;
use crate::eval::{Eval, Operand, find_name, unquoted};
use crate::parser::parse;
use crate::value::{Area, CellAddr, ErrorKind, MAX_COLS, MAX_ROWS, Value, column_name};

/// The longest sheet, with its workbook, that ADDRESS takes in Excel.
const MAX_SHEET_TEXT: usize = 255;

fn position(ev: &Eval, args: &[Expr], by_row: bool) -> FnResult {
    let cell = ev.ctx.cell;
    let area = match args.first() {
        None | Some(Expr::Missing) => Area::cell(cell),
        Some(e) => match ev.operand(e) {
            Operand::Ref(a) => a,
            Operand::Value(Value::Error(k)) => return Err(k),
            _ => return Err(ErrorKind::Value),
        },
    };
    let (first, len) = if by_row {
        (area.first_row, area.rows())
    } else {
        (area.first_col, area.cols())
    };
    if len == 1 || !ev.array {
        // Like a range, positions intersect with the formula's own cell.
        let own = if by_row { cell.row } else { cell.col };
        let i = if (first..first + len).contains(&own) {
            own
        } else {
            first
        };
        return num(f64::from(i) + 1.0);
    }
    let size = if by_row { (len, 1) } else { (1, len) };
    Ok(Array::full(ev, size, &mut |r, c| {
        Ok(Value::Number(f64::from(first + r.max(c)) + 1.0))
    })?
    .operand())
}

pub fn row(ev: &Eval, args: &[Expr]) -> FnResult {
    position(ev, args, true)
}

pub fn column(ev: &Eval, args: &[Expr]) -> FnResult {
    position(ev, args, false)
}

fn size(ev: &Eval, e: &Expr) -> Result<(u32, u32), ErrorKind> {
    match ev.operand(e) {
        Operand::Ref(a) => Ok((a.rows(), a.cols())),
        Operand::Array(a) => Ok((a.rows(), a.cols())),
        Operand::Value(Value::Error(k)) => Err(k),
        Operand::Value(_) => Ok((1, 1)),
        Operand::Lambda(_) => Err(ErrorKind::Value),
    }
}

pub fn rows(ev: &Eval, args: &[Expr]) -> FnResult {
    num(f64::from(size(ev, &args[0])?.0))
}

pub fn columns(ev: &Eval, args: &[Expr]) -> FnResult {
    num(f64::from(size(ev, &args[0])?.1))
}

pub fn areas(ev: &Eval, args: &[Expr]) -> FnResult {
    match ev.operand(&args[0]) {
        Operand::Ref(_) => num(1.0),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// One line of a reference in R1C1 style: `R2`, or `R[2]` counted from the
/// cell that uses it.
fn r1c1_line(letter: char, n: f64, absolute: bool) -> String {
    match (absolute, n) {
        (true, n) => format!("{letter}{n}"),
        (false, 0.0) => letter.to_string(),
        (false, n) => format!("{letter}[{n}]"),
    }
}

pub fn address(ev: &Eval, args: &[Expr]) -> FnResult {
    let given = |i: usize| args.get(i).filter(|e| **e != Expr::Missing);
    let row = ev.number(&args[0])?.trunc();
    let col = ev.number(&args[1])?.trunc();
    let (row_abs, col_abs) = match ev.opt_number(given(2), 1.0)?.trunc() {
        1.0 => (true, true),
        2.0 => (true, false),
        3.0 => (false, true),
        4.0 => (false, false),
        _ => return Err(ErrorKind::Value),
    };
    let a1 = ev.opt_bool(given(3), true)?;
    let fits = |n: f64, limit: u32, absolute: bool| {
        let limit = f64::from(limit);
        if a1 || absolute {
            (1.0..=limit).contains(&n)
        } else {
            n.abs() < limit
        }
    };
    if !fits(row, MAX_ROWS, row_abs) || !fits(col, MAX_COLS, col_abs) {
        return Err(ErrorKind::Value);
    }
    let cell = if a1 {
        let dollar = |absolute: bool| if absolute { "$" } else { "" };
        let letters = column_name(col as u32 - 1);
        format!("{}{letters}{}{row}", dollar(col_abs), dollar(row_abs))
    } else {
        r1c1_line('R', row, row_abs) + &r1c1_line('C', col, col_abs)
    };
    let Some(sheet) = args.get(4) else {
        return val(cell);
    };
    let sheet = ev.text(sheet)?;
    if utf16_len(&sheet) > MAX_SHEET_TEXT {
        return Err(ErrorKind::Value);
    }
    // The name of a workbook in front does not call for quotes.
    let own = match sheet.strip_prefix('[').and_then(|s| s.split_once(']')) {
        Some((_, own)) => own,
        None => &sheet,
    };
    // Letters of other scripts, vowel signs included, need none here either.
    let plain: String = own
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    val(if own.is_empty() || !sheet_needs_quotes(&plain) {
        format!("{sheet}!{cell}")
    } else {
        format!("'{}'!{cell}", sheet.replace('\'', "''"))
    })
}

/// The text to show for a link; following it is up to the program.
pub fn hyperlink(ev: &Eval, args: &[Expr]) -> FnResult {
    let target = ev.text(&args[0])?;
    match args.get(1) {
        None => val(target),
        Some(e) => Ok(Operand::Value(ev.value(e))),
    }
}

/// First and last line of a span that is moved and resized, on a sheet with
/// `limit` lines. A negative size counts backwards.
fn span(first: u32, by: f64, size: f64, limit: u32) -> Result<(u32, u32), ErrorKind> {
    let start = f64::from(first) + by;
    let (a, b) = if size > 0.0 {
        (start, start + size - 1.0)
    } else {
        (start + size + 1.0, start)
    };
    if size == 0.0 || a < 0.0 || b >= f64::from(limit) {
        return Err(ErrorKind::Ref);
    }
    Ok((a as u32, b as u32))
}

pub fn offset(ev: &Eval, args: &[Expr]) -> FnResult {
    let base = match ev.operand(&args[0]) {
        Operand::Ref(a) => a,
        Operand::Value(Value::Error(k)) => return Err(k),
        _ => return Err(ErrorKind::Value),
    };
    let down = ev.number(&args[1])?.trunc();
    let right = ev.number(&args[2])?.trunc();
    let size = |e: Option<&Expr>, default: u32| match e {
        None | Some(Expr::Missing) => Ok(f64::from(default)),
        Some(e) => ev.number(e).map(f64::trunc),
    };
    let rows = size(args.get(3), base.rows())?;
    let cols = size(args.get(4), base.cols())?;
    let (first_row, last_row) = span(base.first_row, down, rows, MAX_ROWS)?;
    let (first_col, last_col) = span(base.first_col, right, cols, MAX_COLS)?;
    let area = Area {
        sheet: base.sheet,
        first_row,
        first_col,
        last_row,
        last_col,
    };
    ev.found(area)?;
    Ok(Operand::Ref(area))
}

pub fn indirect(ev: &Eval, args: &[Expr]) -> FnResult {
    let text = ev.text(&args[0])?;
    if !ev.opt_bool(args.get(1), true)? {
        let area = r1c1(ev, &text).ok_or(ErrorKind::Ref)?;
        ev.found(area)?;
        return Ok(Operand::Ref(area));
    }
    if !text.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '$' | '\'' | '_' | '\\')) {
        return Err(ErrorKind::Ref);
    }
    let expr = parse(&text).map_err(|_| ErrorKind::Ref)?;
    let known = match &expr {
        Expr::Ref(_) => true,
        Expr::Call { args, .. } => expr.is_spill_range() && matches!(args[0], Expr::Ref(_)),
        Expr::Name(n) => {
            find_name(ev.src, ev.ctx.cell.sheet, n).is_some() || ev.src.table(n).is_some()
        }
        Expr::Table(r) => r.table.is_some(),
        _ => false,
    };
    if !known {
        return Err(ErrorKind::Ref);
    }
    let inner = Eval {
        report: true,
        env: &None,
        slots: &[],
        ..*ev
    };
    match inner.operand(&expr) {
        Operand::Ref(a) => Ok(Operand::Ref(a)),
        Operand::Value(Value::Error(k)) => Err(k),
        _ => Err(ErrorKind::Ref),
    }
}

/// Reads one end of an R1C1 reference: a row, a column or both, each
/// absolute (`R5`) or counted from the formula's cell (`R[-2]`, `R`).
fn r1c1_end(text: &str, cell: CellAddr) -> Option<(Option<u32>, Option<u32>)> {
    fn part(text: &str, letter: char, own: u32, limit: u32) -> Option<(Option<u32>, &str)> {
        let Some(rest) = text.strip_prefix([letter, letter.to_ascii_lowercase()]) else {
            return Some((None, text));
        };
        let (at, rest) = if let Some(rest) = rest.strip_prefix('[') {
            let (n, rest) = rest.split_once(']')?;
            (i64::from(own) + n.parse::<i32>().ok().map(i64::from)?, rest)
        } else {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            if end == 0 {
                (i64::from(own), rest)
            } else {
                (
                    i64::from(rest[..end].parse::<u32>().ok()?) - 1,
                    &rest[end..],
                )
            }
        };
        let at = u32::try_from(at).ok().filter(|i| *i < limit)?;
        Some((Some(at), rest))
    }
    let (row, rest) = part(text, 'R', cell.row, MAX_ROWS)?;
    let (col, rest) = part(rest, 'C', cell.col, MAX_COLS)?;
    (rest.is_empty() && (row.is_some() || col.is_some())).then_some((row, col))
}

fn r1c1(ev: &Eval, text: &str) -> Option<Area> {
    let cell = ev.ctx.cell;
    let (sheet, text) = match text.rsplit_once('!') {
        Some((s, t)) => (ev.src.sheet_index(&unquoted(s))?, t),
        None => (cell.sheet, text),
    };
    let (a, b) = match text.split_once(':') {
        Some((a, b)) => (r1c1_end(a, cell)?, r1c1_end(b, cell)?),
        None => {
            let a = r1c1_end(text, cell)?;
            (a, a)
        }
    };
    let axis = |a: Option<u32>, b: Option<u32>, limit: u32| match (a, b) {
        (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
        (None, None) => Some((0, limit - 1)),
        _ => None,
    };
    let (first_row, last_row) = axis(a.0, b.0, MAX_ROWS)?;
    let (first_col, last_col) = axis(a.1, b.1, MAX_COLS)?;
    Some(Area {
        sheet,
        first_row,
        first_col,
        last_row,
        last_col,
    })
}

/// `A1#`: the cells the array formula in A1 fills.
pub fn spill_range(ev: &Eval, args: &[Expr]) -> FnResult {
    let anchor = match ev.operand(&args[0]) {
        Operand::Ref(a) if a.rows() == 1 && a.cols() == 1 => a.at(0, 0),
        Operand::Value(Value::Error(k)) => return Err(k),
        _ => return Err(ErrorKind::Ref),
    };
    match ev.state.formulas.spill(anchor) {
        Some(area) => Ok(Operand::Ref(area)),
        None => match ev.src.value(anchor) {
            Value::Error(ErrorKind::Spill) => Err(ErrorKind::Spill),
            _ => Err(ErrorKind::Ref),
        },
    }
}

/// `B2:B9 5:5`: the cells that both ranges have.
pub fn intersection(ev: &Eval, args: &[Expr]) -> FnResult {
    match (ev.operand(&args[0]), ev.operand(&args[1])) {
        (Operand::Ref(a), Operand::Ref(b)) => {
            let both = Area {
                sheet: a.sheet,
                first_row: a.first_row.max(b.first_row),
                first_col: a.first_col.max(b.first_col),
                last_row: a.last_row.min(b.last_row),
                last_col: a.last_col.min(b.last_col),
            };
            let none = both.first_row > both.last_row || both.first_col > both.last_col;
            match none || a.sheet != b.sheet {
                true => Err(ErrorKind::Null),
                false => Ok(Operand::Ref(both)),
            }
        }
        (Operand::Value(Value::Error(k)), _) | (_, Operand::Value(Value::Error(k))) => Err(k),
        _ => Err(ErrorKind::Value),
    }
}

/// `@`: one value of a range or an array.
pub fn single(ev: &Eval, args: &[Expr]) -> FnResult {
    val(match ev.operand(&args[0]) {
        Operand::Ref(a) => ev.intersect(&a),
        op => ev.deref(op),
    })
}
