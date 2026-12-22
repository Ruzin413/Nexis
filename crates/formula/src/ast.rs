//! Formula syntax tree and printing back to formula text.

use std::fmt::{self, Write as _};

use crate::tables::TableRef;
use crate::value::{Area, ErrorKind, MAX_COLS, MAX_ROWS, column_name, parse_column};

/// One end of an A1 reference. Zero-based; `row_abs` and `col_abs` record `$`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
    pub row_abs: bool,
    pub col_abs: bool,
}

/// One end of a whole-row or whole-column reference such as `$A:C` or `1:$3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineRef {
    pub index: u32,
    pub abs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefTarget {
    Cell(CellRef),
    /// Top-left and bottom-right corners.
    Area(CellRef, CellRef),
    Columns(LineRef, LineRef),
    Rows(LineRef, LineRef),
    /// A reference that no longer points anywhere: `Sheet1!#REF!`.
    Invalid,
}

/// A reference with an optional sheet name. Without a name it means the
/// formula's own sheet.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    pub sheet: Option<String>,
    pub target: RefTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Concat,
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Eq => "=",
            BinaryOp::Ne => "<>",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::Concat => "&",
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Pow => "^",
        }
    }

    /// Precedence level, 0 binding loosest.
    pub(crate) fn level(self) -> u8 {
        match self {
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => 0,
            BinaryOp::Concat => 1,
            BinaryOp::Add | BinaryOp::Sub => 2,
            BinaryOp::Mul | BinaryOp::Div => 3,
            BinaryOp::Pow => 4,
        }
    }
}

/// A parsed formula. Parentheses are kept so the text prints back as written.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(ErrorKind),
    Ref(Reference),
    /// A defined name, with its sheet in front if one was written, or a
    /// variable of LET or LAMBDA. Evaluates to `#NAME?` if there is none.
    Name(String),
    /// A part of a table, such as `Sales[Amount]`.
    Table(Box<TableRef>),
    /// An empty function argument, as in `IF(A1,,1)`.
    Missing,
    Paren(Box<Expr>),
    Unary(UnaryOp, Box<Expr>),
    Percent(Box<Expr>),
    /// A left-to-right chain of operators of one precedence level: `1+2-3`.
    Binary {
        first: Box<Expr>,
        rest: Vec<(BinaryOp, Expr)>,
    },
    /// The `:` operator between two expressions that are not both plain cells,
    /// such as `A1:INDEX(B:B,3)`.
    Range(Box<Expr>, Box<Expr>),
    /// A function call; the name is stored in upper case. Array constants,
    /// `A1#`, `@A1:A9` and calling a LAMBDA in place are calls too, of
    /// [`ARRAY_CONSTANT`], [`SPILL_RANGE`], [`SINGLE`], [`INTERSECTION`] and
    /// [`APPLY`].
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

/// `{1,2;3,4}`: the arguments are the number of columns and then the values,
/// row by row.
pub const ARRAY_CONSTANT: &str = "{}";
/// `LAMBDA(x,x+1)(5)`: the arguments are the function and its arguments.
pub const APPLY: &str = "()";
/// `B2:B9 5:5`, a space between two references: the cells both have.
pub const INTERSECTION: &str = " ";
/// `A1#`, the cells an array formula fills, under the name files use.
pub const SPILL_RANGE: &str = "_XLFN.ANCHORARRAY";
/// `@A1:A9`, implicit intersection, under the name files use.
pub const SINGLE: &str = "_XLFN.SINGLE";

impl Reference {
    /// The cells this reference covers, given the formula's sheet and a way
    /// to find sheets by name.
    pub fn area(&self, own_sheet: u32, sheet_index: &dyn Fn(&str) -> Option<u32>) -> Option<Area> {
        let sheet = match &self.sheet {
            None => own_sheet,
            Some(name) => sheet_index(name)?,
        };
        let (first_row, first_col, last_row, last_col) = match self.target {
            RefTarget::Cell(c) => (c.row, c.col, c.row, c.col),
            RefTarget::Area(a, b) => (a.row, a.col, b.row, b.col),
            RefTarget::Columns(a, b) => (0, a.index, MAX_ROWS - 1, b.index),
            RefTarget::Rows(a, b) => (a.index, 0, b.index, MAX_COLS - 1),
            RefTarget::Invalid => return None,
        };
        Some(Area {
            sheet,
            first_row,
            first_col,
            last_row,
            last_col,
        })
    }
}

/// Orders two corners per axis so the first is top-left, as Excel does.
pub(crate) fn normalize_area(a: CellRef, b: CellRef) -> (CellRef, CellRef) {
    let ((row1, row_abs1), (row2, row_abs2)) = order((a.row, a.row_abs), (b.row, b.row_abs));
    let ((col1, col_abs1), (col2, col_abs2)) = order((a.col, a.col_abs), (b.col, b.col_abs));
    (
        CellRef {
            row: row1,
            col: col1,
            row_abs: row_abs1,
            col_abs: col_abs1,
        },
        CellRef {
            row: row2,
            col: col2,
            row_abs: row_abs2,
            col_abs: col_abs2,
        },
    )
}

pub(crate) fn normalize_lines(a: LineRef, b: LineRef) -> (LineRef, LineRef) {
    if a.index <= b.index { (a, b) } else { (b, a) }
}

fn order(a: (u32, bool), b: (u32, bool)) -> ((u32, bool), (u32, bool)) {
    if a.0 <= b.0 { (a, b) } else { (b, a) }
}

/// True for words a reader would take as a cell (`A1`) or R1C1 reference.
fn looks_like_reference(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let letters = upper.trim_end_matches(|c: char| c.is_ascii_digit());
    if letters.len() < upper.len() && parse_column(letters).is_some() {
        return true;
    }
    let r1c1 = |s: &str| {
        let rest = s.strip_prefix('R').unwrap_or(s);
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = rest.strip_prefix('C').unwrap_or(rest);
        rest.bytes().all(|b| b.is_ascii_digit())
    };
    (upper.starts_with('R') || upper.starts_with('C')) && r1c1(&upper)
}

pub(crate) fn sheet_needs_quotes(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return true;
    };
    !(first.is_ascii_alphabetic() || first == '_')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        || looks_like_reference(name)
        || name.eq_ignore_ascii_case("TRUE")
        || name.eq_ignore_ascii_case("FALSE")
}

pub(crate) fn write_sheet_prefix(f: &mut impl fmt::Write, name: &str) -> fmt::Result {
    if sheet_needs_quotes(name) {
        write!(f, "'{}'!", name.replace('\'', "''"))
    } else {
        write!(f, "{name}!")
    }
}

fn write_cell(f: &mut impl fmt::Write, c: CellRef) -> fmt::Result {
    let dollar = |abs: bool| if abs { "$" } else { "" };
    write!(
        f,
        "{}{}{}{}",
        dollar(c.col_abs),
        column_name(c.col),
        dollar(c.row_abs),
        c.row + 1
    )
}

impl fmt::Display for RefTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dollar = |abs: bool| if abs { "$" } else { "" };
        match *self {
            RefTarget::Cell(c) => write_cell(f, c),
            RefTarget::Area(a, b) => {
                write_cell(f, a)?;
                f.write_char(':')?;
                write_cell(f, b)
            }
            RefTarget::Columns(a, b) => write!(
                f,
                "{}{}:{}{}",
                dollar(a.abs),
                column_name(a.index),
                dollar(b.abs),
                column_name(b.index)
            ),
            RefTarget::Rows(a, b) => write!(
                f,
                "{}{}:{}{}",
                dollar(a.abs),
                a.index + 1,
                dollar(b.abs),
                b.index + 1
            ),
            RefTarget::Invalid => f.write_str("#REF!"),
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(name) = &self.sheet {
            write_sheet_prefix(f, name)?;
        }
        write!(f, "{}", self.target)
    }
}

/// Shortest text that reads back as the same number.
fn write_number(f: &mut impl fmt::Write, n: f64) -> fmt::Result {
    let a = n.abs();
    if a != 0.0 && !(1e-7..1e21).contains(&a) {
        let s = format!("{n:e}");
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let exp = exp
            .strip_prefix('-')
            .map_or_else(|| format!("+{exp}"), |e| format!("-{e}"));
        write!(f, "{mantissa}E{exp}")
    } else {
        write!(f, "{n}")
    }
}

fn write_list(f: &mut fmt::Formatter<'_>, args: &[Expr]) -> fmt::Result {
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            f.write_char(',')?;
        }
        write!(f, "{a}")?;
    }
    Ok(())
}

fn write_array(f: &mut fmt::Formatter<'_>, cols: usize, values: &[Expr]) -> fmt::Result {
    f.write_char('{')?;
    for (i, row) in values.chunks(cols).enumerate() {
        if i > 0 {
            f.write_char(';')?;
        }
        write_list(f, row)?;
    }
    f.write_char('}')
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Number(n) => write_number(f, *n),
            Expr::Text(s) => write!(f, "\"{}\"", s.replace('"', "\"\"")),
            Expr::Bool(true) => f.write_str("TRUE"),
            Expr::Bool(false) => f.write_str("FALSE"),
            Expr::Error(e) => f.write_str(e.as_str()),
            Expr::Ref(r) => write!(f, "{r}"),
            Expr::Name(n) => f.write_str(n),
            Expr::Table(r) => r.write(f, false),
            Expr::Missing => Ok(()),
            Expr::Paren(e) => write!(f, "({e})"),
            Expr::Unary(UnaryOp::Plus, e) => write!(f, "+{e}"),
            Expr::Unary(UnaryOp::Minus, e) => write!(f, "-{e}"),
            Expr::Percent(e) => write!(f, "{e}%"),
            Expr::Binary { first, rest } => {
                write!(f, "{first}")?;
                for (op, e) in rest {
                    write!(f, "{}{e}", op.symbol())?;
                }
                Ok(())
            }
            Expr::Range(a, b) => write!(f, "{a}:{b}"),
            Expr::Call { name, args } => {
                match (name.as_str(), args.as_slice()) {
                    (ARRAY_CONSTANT, [Expr::Number(cols), values @ ..]) if *cols >= 1.0 => {
                        return write_array(f, *cols as usize, values);
                    }
                    (SPILL_RANGE, [a]) if a.can_have_spill_mark() => return write!(f, "{a}#"),
                    (SINGLE, [a]) if a.is_tight() => return write!(f, "@{a}"),
                    (INTERSECTION, [a, b]) => return write!(f, "{a} {b}"),
                    (APPLY, [callee, rest @ ..]) => {
                        write!(f, "{callee}(")?;
                        write_list(f, rest)?;
                        return f.write_char(')');
                    }
                    _ => {}
                }
                write!(f, "{name}(")?;
                write_list(f, args)?;
                f.write_char(')')
            }
        }
    }
}

impl Expr {
    /// True for the parts `#` can follow.
    pub(crate) fn can_have_spill_mark(&self) -> bool {
        match self {
            Expr::Ref(r) => matches!(r.target, RefTarget::Cell(_)),
            Expr::Name(_) => true,
            _ => false,
        }
    }

    /// True for `A1#`.
    pub(crate) fn is_spill_range(&self) -> bool {
        matches!(self, Expr::Call { name, args } if name == SPILL_RANGE && args.len() == 1)
    }

    /// True for the parts that bind tighter than a sign, so `@` can go in
    /// front without parentheses.
    fn is_tight(&self) -> bool {
        match self {
            Expr::Unary(..) | Expr::Percent(_) | Expr::Binary { .. } | Expr::Missing => false,
            Expr::Number(n) => n.is_sign_positive(),
            Expr::Call { name, .. } if name == INTERSECTION => false,
            Expr::Call { name, args } if name == SINGLE => args.len() != 1 || !args[0].is_tight(),
            _ => true,
        }
    }

    /// Formula text without the leading `=`.
    pub fn to_formula(&self) -> String {
        self.to_string()
    }
}
