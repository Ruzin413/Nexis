//! Recursive-descent parser with Excel's operator precedence.
//!
//! From tightest to loosest: `:`, a space between references, unary `-` and `+`, `%`, `^`, `*` and `/`,
//! `+` and `-`, `&`, comparisons. All binary operators are left-associative,
//! so `-2^2` is 4 and `2^3^2` is 64.

use crate::ast::{
    APPLY, ARRAY_CONSTANT, BinaryOp, CellRef, Expr, INTERSECTION, LineRef, RefTarget, Reference,
    SINGLE, SPILL_RANGE, UnaryOp, normalize_area, normalize_lines, write_sheet_prefix,
};
use crate::lexer::{Tok, tokenize};
use crate::tables::TableRef;
use crate::value::{ErrorKind, MAX_ROWS, parse_column};

/// Deepest nesting of parentheses, function calls and unary operators.
pub const MAX_DEPTH: usize = 100;
/// Longest formula in UTF-16 units, as in Excel.
pub const MAX_FORMULA_LEN: usize = 8192;
/// Most arguments in one function call, as in Excel.
pub const MAX_ARGS: usize = 255;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message} at byte {position}")]
pub struct ParseError {
    pub message: String,
    pub position: usize,
}

/// Parses formula text, with or without a leading `=`.
pub fn parse(formula: &str) -> Result<Expr, ParseError> {
    if formula.len() > MAX_FORMULA_LEN * 3
        || formula.chars().map(char::len_utf16).sum::<usize>() > MAX_FORMULA_LEN
    {
        return Err(ParseError {
            message: "formula is too long".to_string(),
            position: 0,
        });
    }
    let trimmed = formula.trim_start();
    let offset = formula.len() - trimmed.len();
    let (body, offset) = match trimmed.strip_prefix('=') {
        Some(rest) => (rest, offset + 1),
        None => (trimmed, offset),
    };
    let toks = tokenize(body).map_err(|e| ParseError {
        position: e.position + offset,
        ..e
    })?;
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
    };
    let expr = p.expr().map_err(|e| ParseError {
        position: e.position + offset,
        ..e
    })?;
    if !matches!(p.peek(0), Tok::End) {
        return Err(ParseError {
            message: "unexpected text after formula".to_string(),
            position: p.position() + offset,
        });
    }
    Ok(expr)
}

type PResult<T> = Result<T, ParseError>;

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
}

const END: Tok = Tok::End;

pub(crate) fn cell_ref(word: &str) -> Option<CellRef> {
    let (col_abs, rest) = match word.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, word),
    };
    let letters_end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let col = parse_column(&rest[..letters_end])?;
    let rest = &rest[letters_end..];
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let row = row_number(digits)?;
    Some(CellRef {
        row,
        col,
        row_abs,
        col_abs,
    })
}

/// Zero-based row for 1-based digits without a leading zero.
fn row_number(digits: &str) -> Option<u32> {
    if digits.is_empty()
        || digits.len() > 7
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (n <= MAX_ROWS).then(|| n - 1)
}

fn column_word(tok: &Tok) -> Option<LineRef> {
    let Tok::Word(w) = tok else { return None };
    let (abs, letters) = match w.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, w.as_str()),
    };
    Some(LineRef {
        index: parse_column(letters)?,
        abs,
    })
}

fn row_word(tok: &Tok) -> Option<LineRef> {
    let (abs, digits) = match tok {
        Tok::Number(n) => (false, n.as_str()),
        Tok::Word(w) => (true, w.strip_prefix('$')?),
        _ => return None,
    };
    Some(LineRef {
        index: row_number(digits)?,
        abs,
    })
}

fn word_cell(tok: &Tok) -> Option<CellRef> {
    match tok {
        Tok::Word(w) => cell_ref(w),
        _ => None,
    }
}

fn can_be_reference(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Ref(_)
            | Expr::Name(_)
            | Expr::Table(_)
            | Expr::Call { .. }
            | Expr::Paren(_)
            | Expr::Error(_)
            | Expr::Range(..)
    )
}

impl Parser {
    fn peek(&self, ahead: usize) -> &Tok {
        self.toks.get(self.pos + ahead).map_or(&END, |t| &t.0)
    }

    fn position(&self) -> usize {
        self.toks
            .get(self.pos)
            .or(self.toks.last())
            .map_or(0, |t| t.1)
    }

    fn error<T>(&self, message: &str) -> PResult<T> {
        Err(ParseError {
            message: message.to_string(),
            position: self.position(),
        })
    }

    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.error("formula is nested too deeply");
        }
        Ok(())
    }

    fn expr(&mut self) -> PResult<Expr> {
        self.binary(0)
    }

    fn binary_op(&self, level: u8) -> Option<BinaryOp> {
        match self.peek(0) {
            Tok::Op(op) if op.level() == level => Some(*op),
            _ => None,
        }
    }

    fn binary(&mut self, level: u8) -> PResult<Expr> {
        let first = self.operand(level)?;
        let mut rest = Vec::new();
        while let Some(op) = self.binary_op(level) {
            self.pos += 1;
            rest.push((op, self.operand(level)?));
        }
        Ok(if rest.is_empty() {
            first
        } else {
            Expr::Binary {
                first: Box::new(first),
                rest,
            }
        })
    }

    fn operand(&mut self, level: u8) -> PResult<Expr> {
        if level < 4 {
            self.binary(level + 1)
        } else {
            self.percent()
        }
    }

    fn percent(&mut self) -> PResult<Expr> {
        let mut e = self.unary()?;
        let mut extra = 0;
        while matches!(self.peek(0), Tok::Percent) {
            extra += 1;
            if self.depth + extra > MAX_DEPTH {
                return self.error("formula is nested too deeply");
            }
            self.pos += 1;
            e = Expr::Percent(Box::new(e));
        }
        Ok(e)
    }

    fn unary(&mut self) -> PResult<Expr> {
        let op = match self.peek(0) {
            Tok::Op(BinaryOp::Sub) => UnaryOp::Minus,
            Tok::Op(BinaryOp::Add) => UnaryOp::Plus,
            _ => return self.crossing(),
        };
        self.pos += 1;
        self.enter()?;
        let e = self.unary()?;
        self.depth -= 1;
        Ok(Expr::Unary(op, Box::new(e)))
    }

    /// References with only spaces between them.
    fn crossing(&mut self) -> PResult<Expr> {
        let mut e = self.range()?;
        let mut extra = 0;
        while matches!(
            self.peek(0),
            Tok::Word(_) | Tok::Sheet(_) | Tok::Brackets(_) | Tok::Error(_)
        ) && can_be_reference(&e)
        {
            extra += 1;
            if self.depth + extra > MAX_DEPTH {
                return self.error("formula is nested too deeply");
            }
            let start = self.pos;
            let other = self.range()?;
            if !can_be_reference(&other) {
                self.pos = start;
                return self.error("unexpected text after formula");
            }
            e = Expr::Call {
                name: INTERSECTION.to_string(),
                args: vec![e, other],
            };
        }
        Ok(e)
    }

    fn range(&mut self) -> PResult<Expr> {
        if matches!(self.peek(0), Tok::At) {
            self.pos += 1;
            self.enter()?;
            let e = self.range()?;
            self.depth -= 1;
            return Ok(Expr::Call {
                name: SINGLE.to_string(),
                args: vec![e],
            });
        }
        let mut e = self.postfix()?;
        let mut extra = 0;
        while matches!(self.peek(0), Tok::Colon) {
            if !can_be_reference(&e) {
                return self.error("`:` needs references on both sides");
            }
            extra += 1;
            if self.depth + extra > MAX_DEPTH {
                return self.error("formula is nested too deeply");
            }
            self.pos += 1;
            let rhs = self.postfix()?;
            if !can_be_reference(&rhs) {
                return self.error("`:` needs references on both sides");
            }
            e = Expr::Range(Box::new(e), Box::new(rhs));
        }
        Ok(e)
    }

    /// A part with `#` or call brackets behind it.
    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        if matches!(self.peek(0), Tok::Hash) {
            if !e.can_have_spill_mark() {
                return self.error("`#` needs a cell in front of it");
            }
            self.pos += 1;
            e = Expr::Call {
                name: SPILL_RANGE.to_string(),
                args: vec![e],
            };
        }
        let mut extra = 0;
        while matches!(self.peek(0), Tok::LParen) && matches!(e, Expr::Call { .. }) {
            extra += 1;
            if self.depth + extra > MAX_DEPTH {
                return self.error("formula is nested too deeply");
            }
            self.pos += 1;
            let mut args = vec![e];
            self.arguments(&mut args)?;
            e = Expr::Call {
                name: APPLY.to_string(),
                args,
            };
        }
        Ok(e)
    }

    /// The values of an array constant, after its `{`.
    fn array(&mut self) -> PResult<Expr> {
        let mut args = vec![Expr::Number(0.0)];
        let mut cols = None;
        let mut row = 0;
        loop {
            let sign = match self.peek(0) {
                Tok::Op(BinaryOp::Sub) => Some(-1.0),
                Tok::Op(BinaryOp::Add) => Some(1.0),
                _ => None,
            };
            self.pos += usize::from(sign.is_some());
            args.push(match self.peek(0).clone() {
                Tok::Number(raw) => {
                    let n: f64 = raw.parse().or_else(|_| self.error("bad number"))?;
                    if !n.is_finite() {
                        return self.error("number is too large");
                    }
                    Expr::Number(n * sign.unwrap_or(1.0))
                }
                _ if sign.is_some() => return self.error("expected a number"),
                Tok::Text(s) => Expr::Text(s),
                Tok::Error(k) => Expr::Error(k),
                Tok::Word(w) if w.eq_ignore_ascii_case("TRUE") => Expr::Bool(true),
                Tok::Word(w) if w.eq_ignore_ascii_case("FALSE") => Expr::Bool(false),
                _ => return self.error("an array can only hold plain values"),
            });
            self.pos += 1;
            row += 1;
            let end = match self.peek(0) {
                Tok::Comma => {
                    self.pos += 1;
                    continue;
                }
                Tok::Semicolon => false,
                Tok::RBrace => true,
                _ => return self.error("expected , ; or }"),
            };
            if *cols.get_or_insert(row) != row {
                return self.error("the rows of an array must be equally long");
            }
            self.pos += 1;
            if end {
                args[0] = Expr::Number(row as f64);
                return Ok(Expr::Call {
                    name: ARRAY_CONSTANT.to_string(),
                    args,
                });
            }
            row = 0;
        }
    }

    /// Reads a cell, area, column range or row range at the current token.
    fn reference(&mut self, sheet: Option<String>) -> Option<Reference> {
        let first = self.peek(0);
        let colon = matches!(self.peek(1), Tok::Colon);
        let second = self.peek(2);
        let (target, used) = if let Some(a) = word_cell(first) {
            match word_cell(second).filter(|_| colon) {
                Some(b) => {
                    let (a, b) = normalize_area(a, b);
                    (RefTarget::Area(a, b), 3)
                }
                None => (RefTarget::Cell(a), 1),
            }
        } else if let (true, Some(a), Some(b)) = (colon, column_word(first), column_word(second)) {
            let (a, b) = normalize_lines(a, b);
            (RefTarget::Columns(a, b), 3)
        } else if let (true, Some(a), Some(b)) = (colon, row_word(first), row_word(second)) {
            let (a, b) = normalize_lines(a, b);
            (RefTarget::Rows(a, b), 3)
        } else {
            return None;
        };
        self.pos += used;
        Some(Reference { sheet, target })
    }

    fn primary(&mut self) -> PResult<Expr> {
        let tok = self.peek(0).clone();
        match tok {
            Tok::Number(raw) => {
                if let Some(r) = self.reference(None) {
                    return Ok(Expr::Ref(r));
                }
                let n: f64 = raw.parse().or_else(|_| self.error("bad number"))?;
                if !n.is_finite() {
                    return self.error("number is too large");
                }
                self.pos += 1;
                Ok(Expr::Number(n))
            }
            Tok::Text(s) => {
                self.pos += 1;
                Ok(Expr::Text(s))
            }
            Tok::Error(k) => {
                self.pos += 1;
                Ok(Expr::Error(k))
            }
            Tok::Sheet(name) => {
                self.pos += 1;
                if matches!(self.peek(0), Tok::Error(ErrorKind::Ref)) {
                    self.pos += 1;
                    return Ok(Expr::Ref(Reference {
                        sheet: Some(name),
                        target: RefTarget::Invalid,
                    }));
                }
                if let Some(r) = self.reference(Some(name.clone())) {
                    return Ok(Expr::Ref(r));
                }
                match self.peek(0).clone() {
                    // The sheet of a table needs no telling.
                    Tok::Word(w) if matches!(self.peek(1), Tok::Brackets(_)) => {
                        self.pos += 1;
                        self.table(Some(w))
                    }
                    Tok::Word(w)
                        if !w.contains('$')
                            && !w.eq_ignore_ascii_case("TRUE")
                            && !w.eq_ignore_ascii_case("FALSE")
                            && !matches!(self.peek(1), Tok::LParen) =>
                    {
                        self.pos += 1;
                        let mut text = String::new();
                        let _ = write_sheet_prefix(&mut text, &name);
                        Ok(Expr::Name(text + &w))
                    }
                    _ => self.error("expected a reference after the sheet name"),
                }
            }
            Tok::Brackets(_) => self.table(None),
            Tok::Word(w) => {
                if matches!(self.peek(1), Tok::LParen) {
                    return self.call(w);
                }
                if matches!(self.peek(1), Tok::Brackets(_)) {
                    self.pos += 1;
                    return self.table(Some(w));
                }
                if w.eq_ignore_ascii_case("TRUE") || w.eq_ignore_ascii_case("FALSE") {
                    self.pos += 1;
                    return Ok(Expr::Bool(w.eq_ignore_ascii_case("TRUE")));
                }
                if let Some(r) = self.reference(None) {
                    return Ok(Expr::Ref(r));
                }
                self.pos += 1;
                Ok(Expr::Name(w))
            }
            Tok::LBrace => {
                self.pos += 1;
                self.array()
            }
            Tok::LParen => {
                self.pos += 1;
                self.enter()?;
                let e = self.expr()?;
                if !matches!(self.peek(0), Tok::RParen) {
                    return self.error("expected )");
                }
                self.pos += 1;
                self.depth -= 1;
                Ok(Expr::Paren(Box::new(e)))
            }
            Tok::End => self.error("formula ends too early"),
            _ => self.error("unexpected token"),
        }
    }

    /// A part of a table, at its brackets.
    fn table(&mut self, name: Option<String>) -> PResult<Expr> {
        let Tok::Brackets(text) = self.peek(0) else {
            return self.error("expected [");
        };
        // What Excel leaves of a column that was deleted.
        let expr = match text.eq_ignore_ascii_case("#REF!") {
            true => Some(Expr::Error(ErrorKind::Ref)),
            false => TableRef::parse(name, text).map(|r| Expr::Table(Box::new(r))),
        };
        let Some(expr) = expr else {
            return self.error("this is no part of a table");
        };
        self.pos += 1;
        Ok(expr)
    }

    fn call(&mut self, name: String) -> PResult<Expr> {
        if name.contains('$') {
            return self.error("bad function name");
        }
        self.pos += 2;
        let mut args = Vec::new();
        self.arguments(&mut args)?;
        Ok(Expr::Call {
            name: name.to_ascii_uppercase(),
            args,
        })
    }

    /// The arguments of a call, after its `(`.
    fn arguments(&mut self, args: &mut Vec<Expr>) -> PResult<()> {
        self.enter()?;
        let given = args.len();
        if matches!(self.peek(0), Tok::RParen) {
            self.pos += 1;
        } else {
            loop {
                if args.len() - given >= MAX_ARGS {
                    return self.error("too many arguments");
                }
                if matches!(self.peek(0), Tok::Comma | Tok::RParen) {
                    args.push(Expr::Missing);
                } else {
                    args.push(self.expr()?);
                }
                match self.peek(0) {
                    Tok::Comma => self.pos += 1,
                    Tok::RParen => {
                        self.pos += 1;
                        break;
                    }
                    _ => return self.error("expected , or )"),
                }
            }
        }
        self.depth -= 1;
        Ok(())
    }
}
