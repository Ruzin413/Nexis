//! What is wrong in a cell, in a plain sentence, and what would repair it:
//! formulas that give errors, numbers written as text, formulas unlike their
//! neighbours and formulas that read their own result.

use std::collections::HashSet;

use ed_formula::{
    Area, BinaryOp, CellAddr, CellSource, ErrorKind, EvalContext, Expr, RefTarget, Value, evaluate,
    function_guides, parse, parse_number, shift_relative, visit_parts,
};
use ed_model::sheet::{Cell, CellRef, CellValue};
use gpui::{Context, SharedString};

use crate::book::Book;
use crate::form::{Control, Dialog, Row};
use crate::nav::{Rect, cell_name};
use crate::rules::Seen;
use crate::trace_steps::{has_variables, literal};
use crate::view::SheetView;

/// How far an error is followed from cell to cell.
const MOST_STEPS: usize = 50;
/// Cells of a list that are compared with the value looked for.
const MOST_SEARCHED: usize = 20_000;
/// Letters of a text that are written out.
const LETTERS: usize = 40;
const LOOKUPS: [&str; 6] = ["VLOOKUP", "HLOOKUP", "XLOOKUP", "LOOKUP", "MATCH", "XMATCH"];

type Place = (usize, CellRef);

/// What would repair a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub cell: Place,
    /// What to type into it.
    pub text: String,
}

/// Something that looks wrong in a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doubt {
    pub cell: Place,
    /// What is wrong, as a full sentence.
    pub because: String,
    /// The part of the formula that fails, when it is not all of it.
    pub part: Option<String>,
    /// The cell the error first appears in, when it is another.
    pub from: Option<Place>,
    pub fix: Option<Fix>,
}

struct Look<'a> {
    book: &'a Book,
    source: &'a dyn CellSource,
    place: Place,
    ctx: EvalContext,
}

fn rect_of(a: &Area) -> Cells {
    let r = Rect {
        top: a.first_row,
        left: a.first_col,
        bottom: a.last_row,
        right: a.last_col,
    };
    (a.sheet as usize, r)
}

type Cells = (usize, Rect);

fn short(text: &str) -> String {
    match text.char_indices().nth(LETTERS) {
        Some((end, _)) => format!("“{}…”", &text[..end]),
        None => format!("“{text}”"),
    }
}

fn tidy(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

fn text_of(v: &CellValue) -> String {
    match v {
        CellValue::Text(t) => t.clone(),
        CellValue::Number(n) => ed_formula::number_to_text(*n),
        CellValue::Bool(b) => b.to_string().to_uppercase(),
        _ => String::new(),
    }
}

/// How many letters differ, if they are few for the length of the texts.
fn distance(a: &str, b: &str) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let most = (a.len().min(b.len()) / 3).min(3);
    if most == 0 || a.len() > 60 || a.len().abs_diff(b.len()) > most {
        return None;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(corner + 1);
        }
    }
    Some(row[b.len()]).filter(|d| *d <= most)
}

fn nearest<'a>(word: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let word = word.to_lowercase();
    let near = all.filter_map(|w| Some((distance(&word, &w.to_lowercase())?, w)));
    near.min().map(|(_, w)| w)
}

/// A formula with one of its parts, found by where it is, replaced.
fn swapped(e: &Expr, part: &Expr, new: &Expr) -> Expr {
    if std::ptr::eq(e, part) {
        return new.clone();
    }
    let go = |x: &Expr| Box::new(swapped(x, part, new));
    match e {
        Expr::Paren(x) => Expr::Paren(go(x)),
        Expr::Unary(op, x) => Expr::Unary(*op, go(x)),
        Expr::Percent(x) => Expr::Percent(go(x)),
        Expr::Binary { first, rest } => Expr::Binary {
            first: go(first),
            rest: rest
                .iter()
                .map(|(op, x)| (*op, swapped(x, part, new)))
                .collect(),
        },
        Expr::Range(a, b) => Expr::Range(go(a), go(b)),
        Expr::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args.iter().map(|x| swapped(x, part, new)).collect(),
        },
        e => e.clone(),
    }
}

fn call(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        name: name.into(),
        args,
    }
}

impl Look<'_> {
    fn value(&self, e: &Expr) -> Value {
        evaluate(e, self.source, &self.ctx)
    }

    /// Whether it is a cell with nothing in it, which counts as 0.
    fn is_blank(&self, e: &Expr) -> bool {
        let here = self.place.0 as u32;
        let Expr::Ref(r) = e else { return false };
        r.area(here, &|n| self.source.sheet_index(n))
            .filter(|a| a.rows() == 1 && a.cols() == 1)
            .is_some_and(|a| self.source.value(a.at(0, 0)) == Value::Blank)
    }

    fn name(&self, place: Place) -> String {
        self.book.place_name(place, self.place.0)
    }

    /// The innermost part of a formula that gives its error.
    fn failing<'e>(&self, expr: &'e Expr) -> &'e Expr {
        let mut part = expr;
        loop {
            let error = self.value(part);
            if !matches!(error, Value::Error(_)) {
                return part;
            }
            let inner: Vec<&Expr> = match part {
                Expr::Paren(x) | Expr::Unary(_, x) | Expr::Percent(x) => vec![x],
                Expr::Binary { first, rest } => std::iter::once(&**first)
                    .chain(rest.iter().map(|(_, x)| x))
                    .collect(),
                Expr::Call { name, .. } if has_variables(name) => return part,
                // Only the way that is taken counts.
                Expr::Call { name, args } if name == "IF" && args.len() > 1 => {
                    let taken = match self.value(&args[0]) {
                        Value::Error(_) => 0,
                        Value::Bool(false) | Value::Blank => 2,
                        Value::Number(n) if n == 0.0 => 2,
                        _ => 1,
                    };
                    args.get(taken).into_iter().collect()
                }
                Expr::Call { args, .. } => args.iter().collect(),
                _ => return part,
            };
            match inner.into_iter().find(|x| self.value(x) == error) {
                Some(x) => part = x,
                None => return part,
            }
        }
    }

    /// The cells a reference, a name or a part of a table stands for.
    fn cells_of(&self, e: &Expr) -> Option<Cells> {
        let own = self.place.0 as u32;
        let index = |name: &str| self.source.sheet_index(name);
        let area = match e {
            Expr::Ref(r) => r.area(own, &index)?,
            Expr::Table(t) => {
                let table = match &t.table {
                    Some(name) => self.source.table(name)?,
                    None => self.source.table_at(self.ctx.cell)?,
                };
                table.resolve(t, self.ctx.cell).ok()?
            }
            Expr::Name(n) => {
                let known = self.source.defined_name(Some(own), n);
                match known.or_else(|| self.source.defined_name(None, n))? {
                    Expr::Ref(r) => r.area(own, &index)?,
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(rect_of(&area))
    }

    /// The first cell among those a part reads that has its error.
    fn source_cell(&self, part: &Expr) -> Option<Place> {
        let Value::Error(error) = self.value(part) else {
            return None;
        };
        // When nothing is found, only the value looked for counts.
        if let Some((_, value, Some(_))) = self.search(part)
            && !matches!(value, Value::Error(_))
            && error == ErrorKind::NA
        {
            return None;
        }
        let mut found = None;
        visit_parts(part, &mut |e| {
            if found.is_some() {
                return;
            }
            let Some((sheet, r)) = self.cells_of(e) else {
                return;
            };
            let is_it = |(at, c): &(&CellRef, &Cell)| {
                matches!(&c.value, CellValue::Error(e) if e == error.as_str())
                    && (sheet, **at) != self.place
            };
            let mut cells = self.book.cells_in(sheet, r);
            found = cells.find(is_it).map(|(at, _)| (sheet, *at));
        });
        found
    }

    /// The function that searches, what it looks for, and the cells it looks
    /// through.
    fn search<'e>(&self, part: &'e Expr) -> Option<(&'e str, Value, Option<Cells>)> {
        let Expr::Call { name, args } = part else {
            return None;
        };
        let name = name.trim_start_matches("_XLFN.");
        let (true, [wanted, list, ..]) = (LOOKUPS.contains(&name), args.as_slice()) else {
            return None;
        };
        let mut cells = self.cells_of(list);
        if let Some((_, r)) = &mut cells {
            match name {
                "VLOOKUP" => r.right = r.left,
                "HLOOKUP" => r.bottom = r.top,
                _ => {}
            }
        }
        Some((name, self.value(wanted), cells))
    }

    fn doubt(&self, because: String) -> Doubt {
        Doubt {
            cell: self.place,
            because,
            part: None,
            from: None,
            fix: None,
        }
    }

    fn fix(&self, formula: &Expr) -> Option<Fix> {
        Some(Fix {
            cell: self.place,
            text: format!("={}", formula.to_formula()),
        })
    }

    fn explain(&self, whole: &Expr) -> Doubt {
        let part = self.failing(whole);
        let Value::Error(error) = self.value(part) else {
            return self.doubt(
                "The formula works now. The error goes away when it is calculated again.".into(),
            );
        };
        let mut lost = false;
        visit_parts(part, &mut |e| {
            lost |= match e {
                Expr::Error(ErrorKind::Ref) => true,
                Expr::Ref(r) => r.target == RefTarget::Invalid,
                _ => false,
            };
        });
        let mut out = self.doubt(String::new());
        out.part = Some(part.to_formula()).filter(|_| part != whole);
        let empty = || Expr::Text(String::new());
        out.because = match (error, part) {
            _ if lost => {
                "It reads cells that were deleted. Put the right cells in place of #REF!.".into()
            }
            (ErrorKind::Div0, Expr::Binary { rest, .. }) => {
                let zero = |x: &&(BinaryOp, Expr)| {
                    x.0 == BinaryOp::Div
                        && match self.value(&x.1) {
                            Value::Number(n) => n == 0.0,
                            Value::Blank | Value::Bool(false) => true,
                            _ => false,
                        }
                };
                match rest.iter().find(zero) {
                    Some((_, x)) => {
                        let bare = match x {
                            Expr::Paren(x) => x,
                            x => x,
                        };
                        let test = Expr::Binary {
                            first: Box::new(bare.clone()),
                            rest: vec![(BinaryOp::Eq, Expr::Number(0.0))],
                        };
                        out.fix = self.fix(&call("IF", vec![test, empty(), whole.clone()]));
                        let what = match (bare, self.value(x)) {
                            (Expr::Number(_), _) => "It divides by 0".into(),
                            _ if self.is_blank(bare) => format!("{} is empty", bare.to_formula()),
                            _ => format!("{} is 0", bare.to_formula()),
                        };
                        format!("{what}, and nothing can be divided by 0.")
                    }
                    None => "It divides by 0.".into(),
                }
            }
            (ErrorKind::Div0, Expr::Call { name, .. }) => {
                out.fix = self.fix(&call("IFERROR", vec![whole.clone(), empty()]));
                format!(
                    "{name} finds no numbers: the cells are empty, hold text, or none fits the condition."
                )
            }
            (ErrorKind::Value, Expr::Binary { first, rest }) => {
                let all = || std::iter::once(&**first).chain(rest.iter().map(|(_, x)| x));
                let texts: Vec<_> = all()
                    .filter_map(|x| match self.value(x) {
                        Value::Text(t) => Some(match x {
                            Expr::Text(_) => format!("{} is text", short(&t)),
                            x => format!("{} is the text {}", x.to_formula(), short(&t)),
                        }),
                        _ => None,
                    })
                    .collect();
                let is_sum = rest.iter().all(|(op, _)| *op == BinaryOp::Add)
                    && all().all(|x| matches!(x, Expr::Ref(_)));
                if is_sum {
                    let sum = call("SUM", all().cloned().collect());
                    out.fix = self.fix(&swapped(whole, part, &sum));
                }
                match texts.as_slice() {
                    [] => "A value has the wrong kind for this calculation.".into(),
                    t => format!("{}, and text cannot be calculated with.", t.join(" and ")),
                }
            }
            (ErrorKind::NA, Expr::Call { name, args }) => match (self.search(part), args.first()) {
                (Some((_, value, cells)), Some(wanted)) => {
                    let (because, fix) = self.not_found(whole, part, &value, cells, wanted);
                    out.fix = fix;
                    because
                }
                _ => format!("{name} finds no value."),
            },
            (ErrorKind::Name, part) => self.unknown(whole, part, &mut out),
            (ErrorKind::Ref, _) => {
                "It reaches past the cells it was given, such as to a column that the table does not have."
                    .into()
            }
            (ErrorKind::Num, _) => {
                "The numbers are too large, too small or not allowed for this calculation.".into()
            }
            (ErrorKind::Null, _) => {
                "The two ranges have no cell in common. Put a comma between them to use both."
                    .into()
            }
            (ErrorKind::Value, _) => {
                "A value has the wrong kind, such as text in place of a number, or ranges have different sizes."
                    .into()
            }
            _ => "The formula cannot be calculated.".into(),
        };
        out
    }

    /// A name or function that is not known.
    fn unknown(&self, whole: &Expr, part: &Expr, out: &mut Doubt) -> String {
        let mut wrong = None;
        visit_parts(part, &mut |e| {
            let is_wrong = match e {
                Expr::Name(_) => self.value(e) == Value::Error(ErrorKind::Name),
                Expr::Call { name, .. } => !has_variables(name) && !ed_formula::is_supported(name),
                _ => false,
            };
            if is_wrong && wrong.is_none() {
                wrong = Some(e);
            }
        });
        match wrong {
            Some(e @ Expr::Call { name, args }) => {
                let known = function_guides().iter().map(|g| g.name);
                match nearest(name, known) {
                    Some(near) => {
                        let new = call(near, args.clone());
                        out.fix = self.fix(&swapped(whole, e, &new));
                        format!("There is no function {name}. {near} is spelled nearly the same.")
                    }
                    None => format!("There is no function {name}."),
                }
            }
            Some(e @ Expr::Name(name)) => {
                let names = self.book.names().iter().filter(|n| !n.hidden);
                let near = nearest(name, names.map(|n| n.name.as_str()));
                let new = match near {
                    Some(near) => Expr::Name(near.into()),
                    None => Expr::Text(name.clone()),
                };
                out.fix = self.fix(&swapped(whole, e, &new));
                match near {
                    Some(near) => {
                        format!("No cells are named {name}. {near} is spelled nearly the same.")
                    }
                    None => format!(
                        "No cells are named {name}. A text has to stand in quotes: \"{name}\"."
                    ),
                }
            }
            _ => "It has a name that this workbook does not know.".into(),
        }
    }

    /// Why a search finds nothing.
    fn not_found(
        &self,
        whole: &Expr,
        part: &Expr,
        value: &Value,
        cells: Option<Cells>,
        wanted: &Expr,
    ) -> (String, Option<Fix>) {
        let text = match value {
            Value::Text(t) => t.clone(),
            Value::Number(n) => ed_formula::number_to_text(*n),
            Value::Bool(b) => b.to_string().to_uppercase(),
            _ => String::new(),
        };
        let shown = match value {
            Value::Text(t) => short(t),
            v => literal(v).to_formula(),
        };
        let other = |new: Expr| self.fix(&swapped(whole, wanted, &new));
        let instead = vec![whole.clone(), Expr::Text("Not found".into())];
        let instead = self.fix(&call("IFNA", instead));
        if text.is_empty() {
            let why = format!(
                "{} is empty, so there is nothing to look for.",
                wanted.to_formula()
            );
            let none = Expr::Binary {
                first: Box::new(wanted.clone()),
                rest: vec![(BinaryOp::Eq, Expr::Text(String::new()))],
            };
            let new = vec![none, Expr::Text(String::new()), whole.clone()];
            return (why, self.fix(&call("IF", new)));
        }
        let Some((sheet, r)) = cells else {
            return (format!("{shown} is not there."), instead);
        };
        let list = || {
            let cells = self.book.cells_in(sheet, r);
            let filled = cells.filter(|(_, c)| crate::nav::has_content(c));
            filled.take(MOST_SEARCHED)
        };
        let is_text = matches!(value, Value::Text(_));
        for (at, c) in list() {
            let there = self.name((sheet, *at));
            let has = text_of(&c.value);
            let same_kind = matches!(c.value, CellValue::Text(_)) == is_text;
            if same_kind && has.to_lowercase() == text.to_lowercase() {
                let why = format!(
                    "{there} is {shown}, but this way of searching needs a sorted list. Search for the exact value."
                );
                return (why, self.exact(whole, part));
            }
            if !same_kind && has.trim() == text.trim() {
                let (kind, that, new) = match is_text {
                    true => ("text", "a number", call("VALUE", vec![wanted.clone()])),
                    false => {
                        let joined = Expr::Binary {
                            first: Box::new(wanted.clone()),
                            rest: vec![(BinaryOp::Concat, Expr::Text(String::new()))],
                        };
                        ("a number", "text", joined)
                    }
                };
                let why = format!(
                    "{there} looks the same, but it holds {that}, and the value looked for is {kind}."
                );
                return (why, other(new));
            }
            if is_text && same_kind && tidy(&has) == tidy(&text) {
                let clean: Vec<_> = text.split_whitespace().collect();
                let fix = match clean.join(" ").to_lowercase() == has.to_lowercase() {
                    true => other(call("TRIM", vec![wanted.clone()])),
                    false => self.typed_over((sheet, *at), &text),
                };
                return (format!("{there} is the same but for spaces."), fix);
            }
        }
        let words = list().filter_map(|(at, c)| match &c.value {
            CellValue::Text(t) => Some((distance(&tidy(t), &tidy(&text))?, *at, t)),
            _ => None,
        });
        let place = self.book.range_name(sheet, r, self.place.0);
        match words.min_by_key(|w| w.0) {
            Some((_, at, near)) => {
                let why = format!(
                    "{shown} is not in {place}. {} is spelled nearly the same: {}.",
                    self.name((sheet, at)),
                    short(near)
                );
                let from = self.cells_of(wanted).filter(|(_, r)| r.is_cell());
                let typed = from.and_then(|(s, r)| self.typed_over((s, r.top_left()), near));
                (why, typed.or(instead))
            }
            None => (format!("{shown} is not in {place}."), instead),
        }
    }

    /// The text put into a cell in which something was typed.
    fn typed_over(&self, cell: Place, text: &str) -> Option<Fix> {
        let there = self.book.cell(cell.0, cell.1)?;
        let date1904 = self.book.workbook().date1904;
        let plain =
            parse_number(text, date1904).is_none() && !text.starts_with(['=', '\'', '+', '-']);
        (there.formula.is_none() && plain).then(|| Fix {
            cell,
            text: text.to_owned(),
        })
    }

    /// The same search, for the exact value.
    fn exact(&self, whole: &Expr, part: &Expr) -> Option<Fix> {
        let Expr::Call { name, args } = part else {
            return None;
        };
        let (count, last) = match name.trim_start_matches("_XLFN.") {
            "VLOOKUP" | "HLOOKUP" => (3, Expr::Bool(false)),
            "MATCH" => (2, Expr::Number(0.0)),
            _ => return None,
        };
        let mut args = args.get(..count)?.to_vec();
        args.push(last);
        self.fix(&swapped(whole, part, &call(name, args)))
    }
}

impl Book {
    /// A cell as it is written on a sheet: with its own sheet in front when
    /// that is another.
    pub(crate) fn place_name(&self, (sheet, at): Place, seen_from: usize) -> String {
        self.range_name(sheet, Rect::cell(at), seen_from)
    }

    pub(crate) fn range_name(&self, sheet: usize, r: Rect, seen_from: usize) -> String {
        match self.sheet(sheet) {
            Some(s) if sheet != seen_from => format!("{}!{}", s.name, r.name()),
            _ => r.name(),
        }
    }

    fn formula_at(&self, (sheet, at): Place) -> Option<Expr> {
        parse(self.cell(sheet, at)?.formula.as_deref()?).ok()
    }

    fn look<'a>(&'a self, source: &'a dyn CellSource, place: Place) -> Look<'a> {
        Look {
            book: self,
            source,
            place,
            ctx: self.context(place.0, place.1),
        }
    }

    /// Why a cell shows an error.
    fn error_in(&self, place: Place, error: &str) -> Doubt {
        let source = Seen::of(self);
        if error == ErrorKind::Spill.as_str() {
            return self.no_room(place);
        }
        // The cell the error first appears in.
        let mut root = place;
        let mut seen = HashSet::from([place]);
        for _ in 0..MOST_STEPS {
            let Some(f) = self.formula_at(root) else {
                break;
            };
            let look = self.look(&source, root);
            match look.source_cell(look.failing(&f)) {
                Some(next) if seen.insert(next) => root = next,
                _ => break,
            }
        }
        let look = self.look(&source, root);
        let mut out = match self.formula_at(root) {
            Some(f) => look.explain(&f),
            None => look.doubt("The error itself was typed or pasted here.".into()),
        };
        if root != place {
            let name = self.place_name(root, place.0);
            out.because = format!("The error comes from {name}. {}", out.because);
            out.from = Some(root);
            out.cell = place;
        }
        out
    }

    /// An array that has no room for its values.
    fn no_room(&self, place: Place) -> Doubt {
        let anchor = CellAddr::new(place.0 as u32, place.1.row, place.1.col);
        let wants = self.graph().blocked_spill(anchor).map(|a| rect_of(&a));
        let because = match wants {
            Some((sheet, r)) => {
                let mut cells = self.cells_in(sheet, r);
                let filled = cells
                    .find(|(at, c)| **at != place.1 && crate::nav::has_content(c))
                    .map(|(at, _)| cell_name(*at));
                match filled {
                    Some(there) => format!(
                        "The result needs the cells {}, but {there} is not empty. Clear it or move the formula.",
                        r.name()
                    ),
                    None => format!(
                        "The result needs the cells {}, which are not free.",
                        r.name()
                    ),
                }
            }
            None => "The result fills several cells, and they are not free.".into(),
        };
        Doubt {
            cell: place,
            because,
            part: None,
            from: None,
            fix: None,
        }
    }

    /// The formula two neighbours have in common, if this one is another.
    fn unlike(&self, place: Place, own: &str) -> Option<(String, &'static str)> {
        let (sheet, at) = place;
        let s = self.sheet(sheet)?;
        let near = |rows: i64, cols: i64| {
            let row = u32::try_from(i64::from(at.row) + rows).ok()?;
            let col = u32::try_from(i64::from(at.col) + cols).ok()?;
            let f = s.cells.get(&CellRef { row, col })?.formula.as_deref()?;
            let mut e = parse(f).ok()?;
            shift_relative(&mut e, -rows, -cols);
            Some(e)
        };
        let own = parse(own).ok()?;
        for (rows, cols, where_) in [(1, 0, "above and below"), (0, 1, "to its left and right")] {
            let Some(before) = near(-rows, -cols) else {
                continue;
            };
            if before == own {
                return None;
            }
            if near(rows, cols).is_some_and(|after| after == before) {
                return Some((before.to_formula(), where_));
            }
        }
        None
    }

    fn doubt_in(&self, place: Place, c: &Cell, circles: &HashSet<Place>) -> Option<Doubt> {
        if let CellValue::Error(e) = &c.value {
            return Some(self.error_in(place, e));
        }
        let new = |because: String, text: Option<String>| {
            Some(Doubt {
                cell: place,
                because,
                part: None,
                from: None,
                fix: text.map(|text| Fix { cell: place, text }),
            })
        };
        if circles.contains(&place) {
            return new(
                "The formula reads its own result, itself or through other cells, so it never comes to an end."
                    .into(),
                None,
            );
        }
        if let Some(f) = &c.formula {
            let (other, neighbours) = self.unlike(place, f)?;
            return new(
                format!("The formulas {neighbours} are alike, but this one is different."),
                Some(format!("={other}")),
            );
        }
        let CellValue::Text(t) = &c.value else {
            return None;
        };
        let t = t.trim();
        // Codes such as 00123 and long card numbers are meant as text.
        let digits = t.chars().filter(char::is_ascii_digit).count();
        let code = digits > 15 || (t.starts_with('0') && t.len() > 1 && !t.starts_with("0."));
        let format = &self.style(c.style).number_format;
        if digits == 0 || code || format == "@" || parse_number(t, false).is_none() {
            return None;
        }
        new(
            format!("{} is text, so sums leave it out.", short(t)),
            Some(t.to_owned()),
        )
    }

    fn circles(&self) -> HashSet<Place> {
        let place = |a: &CellAddr| {
            let at = CellRef {
                row: a.row,
                col: a.col,
            };
            (a.sheet as usize, at)
        };
        self.cycles().iter().map(place).collect()
    }

    /// What is wrong in a cell, if anything is.
    pub fn doubt(&self, sheet: usize, at: CellRef) -> Option<Doubt> {
        self.doubt_in((sheet, at), self.cell(sheet, at)?, &self.circles())
    }

    /// The next cell with something wrong, through all sheets and round to
    /// the cell itself.
    pub fn next_doubt(&self, sheet: usize, at: CellRef, back: bool) -> Option<Doubt> {
        let circles = self.circles();
        let count = self.sheet_count();
        for i in 0..=count {
            let step = if back { count * 2 - i } else { i };
            let sheet = (sheet + step) % count;
            let Some(s) = self.sheet(sheet) else {
                continue;
            };
            let ahead = |c: &CellRef| if back { *c < at } else { *c > at };
            let wanted = |c: &CellRef| match i {
                0 => ahead(c),
                i if i == count => !ahead(c),
                _ => true,
            };
            let look = |(c, cell): (&CellRef, &Cell)| match wanted(c) {
                true => self.doubt_in((sheet, *c), cell, &circles),
                false => None,
            };
            let found = match back {
                true => s.cells.iter().rev().find_map(look),
                false => s.cells.iter().find_map(look),
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

struct Checking {
    found: Doubt,
    shows: String,
    formula: String,
}

const FIX: usize = 0;
const BACK: usize = 1;
const NEXT: usize = 2;
const STEPS: usize = 3;
const SOURCE: usize = 4;

impl Checking {
    fn new(view: &SheetView, found: Doubt) -> Checking {
        let (sheet, at) = found.cell;
        Checking {
            shows: view.book.shown(sheet, at).text.unwrap_or_default(),
            formula: view.book.edit_text(sheet, at),
            found,
        }
    }
}

impl Dialog for Checking {
    fn title(&self) -> SharedString {
        format!("{} shows {}", cell_name(self.found.cell.1), self.shows).into()
    }

    fn rows(&self, _: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new(self.found.because.clone(), [])];
        if self.formula.starts_with('=') {
            rows.push(Row::new(format!("Formula:  {}", self.formula), []));
        }
        if let Some(part) = &self.found.part {
            rows.push(Row::new(format!("The part that fails:  {part}"), []));
        }
        if let Some(fix) = &self.found.fix {
            let there = match fix.cell == self.found.cell {
                true => String::new(),
                false => format!(" in {}", cell_name(fix.cell.1)),
            };
            rows.push(Row::new(format!("Repaired{there}:  {}", fix.text), []));
        }
        rows
    }

    fn confirm(&self) -> &'static str {
        "Close"
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        let mut out = Vec::new();
        if self.found.fix.is_some() {
            out.push(("Repair", FIX));
        }
        if self.found.from.is_some() {
            out.push(("Go to its cause", SOURCE));
        } else if self.formula.starts_with('=') {
            out.push(("Show steps", STEPS));
        }
        out.extend([("Previous", BACK), ("Next", NEXT)]);
        out
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        which: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        let (sheet, at) = self.found.cell;
        let next = match which {
            FIX => {
                if let Some(fix) = &self.found.fix {
                    let (sheet, at) = fix.cell;
                    if let Err(e) = view.book.enter(sheet, at, &fix.text) {
                        view.message = Some(crate::view::short_message(&e).into());
                        return false;
                    }
                    view.after_book_change(cx);
                }
                // What is still wrong here comes first.
                let still = view.book.doubt(sheet, at);
                still.or_else(|| view.book.next_doubt(sheet, at, false))
            }
            STEPS => {
                view.evaluate_formula(cx);
                return false;
            }
            SOURCE => match self.found.from {
                Some((sheet, at)) => view.book.doubt(sheet, at),
                None => None,
            },
            back_or_next => view.book.next_doubt(sheet, at, back_or_next == BACK),
        };
        match next {
            Some(found) => {
                view.go_to(found.cell.0, Rect::cell(found.cell.1), cx);
                *self = Checking::new(view, found);
                false
            }
            None => {
                view.say_done("Nothing else looks wrong");
                true
            }
        }
    }

    fn apply(
        &self,
        _: &mut SheetView,
        _: &[Control],
        _: &mut Context<SheetView>,
    ) -> Result<(), String> {
        Ok(())
    }
}

impl SheetView {
    /// Shows what is wrong in the active cell, or in the next one with
    /// something wrong.
    pub fn check_errors(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let at = self.sel.active;
        let here = self.book.doubt(self.sheet, at);
        match here.or_else(|| self.book.next_doubt(self.sheet, at, false)) {
            Some(found) => {
                self.go_to(found.cell.0, Rect::cell(found.cell.1), cx);
                let form = Checking::new(self, found);
                self.open_form(form, Vec::new(), cx);
            }
            None => {
                self.say_done("No errors found in this workbook");
                self.done(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(cells: &[(&str, &str)]) -> Book {
        let mut b = Book::new();
        for (name, text) in cells {
            let (_, r) = b.cells_named(0, name).unwrap();
            b.enter(0, r.top_left(), text).unwrap();
        }
        b
    }

    fn place(b: &Book, name: &str) -> CellRef {
        b.cells_named(0, name).unwrap().1.top_left()
    }

    /// The sentence, what repairs the cell, and what the cell shows after.
    fn found(cells: &[(&str, &str)], name: &str) -> (String, String, String) {
        let mut b = book(cells);
        let at = place(&b, name);
        let d = b.doubt(0, at).unwrap();
        let Some(fix) = d.fix else {
            return (d.because, String::new(), String::new());
        };
        b.enter(fix.cell.0, fix.cell.1, &fix.text).unwrap();
        let shown = b.shown(0, at).text.unwrap_or_default();
        (d.because, fix.text, shown)
    }

    #[test]
    fn a_sentence_and_a_repair_for_each_error() {
        let all = [
            (
                vec![("A1", "6"), ("C1", "=A1/B1+1")],
                "B1 is empty, and nothing can be divided by 0.",
                "=IF(B1=0,\"\",A1/B1+1)",
                "",
            ),
            (
                vec![("A1", "6"), ("B1", "0"), ("C1", "=A1/B1")],
                "B1 is 0, and nothing can be divided by 0.",
                "=IF(B1=0,\"\",A1/B1)",
                "",
            ),
            (
                vec![("A1", "6"), ("B1", "six"), ("C1", "=A1+B1")],
                "B1 is the text “six”, and text cannot be calculated with.",
                "=SUM(A1,B1)",
                "6",
            ),
            (
                vec![("A1", "6"), ("C1", "=A1+\"x\"")],
                "“x” is text, and text cannot be calculated with.",
                "",
                "",
            ),
            (
                vec![("A1", "6"), ("C1", "=SUMM(A1)")],
                "There is no function SUMM. SUM is spelled nearly the same.",
                "=SUM(A1)",
                "6",
            ),
            (
                vec![("A1", "yes"), ("C1", "=A1=yes")],
                "No cells are named yes. A text has to stand in quotes: \"yes\".",
                "=A1=\"yes\"",
                "TRUE",
            ),
            (
                vec![("A1", "'12"), ("B1", "12"), ("C1", "=MATCH(A1,B1:B3,0)")],
                "B1 looks the same, but it holds a number, and the value looked for is text.",
                "=MATCH(VALUE(A1),B1:B3,0)",
                "1",
            ),
            (
                vec![
                    ("A1", "चिनी "),
                    ("B1", "चिनी"),
                    ("C1", "=MATCH(A1,B1:B3,0)"),
                ],
                "B1 is the same but for spaces.",
                "=MATCH(TRIM(A1),B1:B3,0)",
                "1",
            ),
            (
                vec![
                    ("A1", "suger"),
                    ("B1", "sugar"),
                    ("C1", "=MATCH(A1,B1:B3,0)"),
                ],
                "“suger” is not in B1:B3. B1 is spelled nearly the same: “sugar”.",
                "sugar",
                "1",
            ),
            (
                vec![("A1", "tea"), ("B1", "rice"), ("C1", "=MATCH(A1,B1:B3,0)")],
                "“tea” is not in B1:B3.",
                "=IFNA(MATCH(A1,B1:B3,0),\"Not found\")",
                "Not found",
            ),
        ];
        for (cells, because, fix, shows) in all {
            let (b, f, s) = found(&cells, "C1");
            assert_eq!((b.as_str(), f.as_str()), (because, fix));
            assert_eq!(s, shows, "{fix}");
        }
    }

    #[test]
    fn an_error_is_followed_to_where_it_starts() {
        let b = book(&[("A1", "=1/0"), ("A2", "=A1+1"), ("A3", "=SUM(A1:A2)")]);
        let d = b.doubt(0, place(&b, "A3")).unwrap();
        assert_eq!(d.from, Some((0, place(&b, "A1"))));
        assert_eq!(
            d.because,
            "The error comes from A1. It divides by 0, and nothing can be divided by 0."
        );
    }

    #[test]
    fn doubts_besides_errors() {
        let cells = [
            ("A1", "1"),
            ("A2", "'2"),
            ("A3", "'0042"),
            ("B1", "=A1*2"),
            ("B2", "=A2*3"),
            ("B3", "=A3*2"),
        ];
        let b = book(&cells);
        assert_eq!(b.doubt(0, place(&b, "A1")), None);
        assert_eq!(b.doubt(0, place(&b, "A3")), None);
        assert_eq!(found(&cells, "A2").1, "2");
        assert_eq!(found(&cells, "B2").1, "=A2*2");
        assert_eq!(b.doubt(0, place(&b, "B1")), None);
        // Round through the sheet, both ways.
        let next = |name, back| {
            let d = b.next_doubt(0, place(&b, name), back).unwrap();
            cell_name(d.cell.1)
        };
        assert_eq!([next("A1", false), next("A2", false)], ["A2", "B2"]);
        assert_eq!([next("B2", false), next("A2", true)], ["A2", "B2"]);
    }

    #[test]
    fn arrays_say_which_cell_is_in_the_way() {
        let b = book(&[("A3", "x"), ("A1", "=SEQUENCE(4)")]);
        assert_eq!(
            b.doubt(0, place(&b, "A1")).unwrap().because,
            "The result needs the cells A1:A4, but A3 is not empty. Clear it or move the formula."
        );
    }
}
