//! Paste Special, and what comes with cells besides their content: merged
//! cells, conditional formats, validation and widths.

use std::collections::{BTreeMap, HashMap};

use ed_formula::{CellRef as Corner, ErrorKind, Expr, LineRef, RefTarget, number_to_text, parse};
use ed_model::sheet::{
    Cell, CellLink, CellRange, CellRef, CellValue, Rule, SheetPart, Style, StyleId, Validation,
    cut_ranges, origin,
};
use ed_model::sheet_ops::{MAX_COLS, MAX_ROWS, SheetOp};

use crate::book::{Book, BookError, empty_cell};
use crate::clip::{Clip, MAX_PASTE_CELLS, paste_area, shift_formula};
use crate::nav::Rect;
use crate::rules::move_formulas;
use crate::sparks::{Copied, copied, pasted, without};

/// What a paste brings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PasteWhat {
    #[default]
    All,
    Formulas,
    Values,
    Formats,
    Notes,
    Validation,
    NoBorders,
    Widths,
    FormulasAndNumbers,
    ValuesAndNumbers,
}

/// What is done with a pasted number and the one that is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PasteMath {
    #[default]
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteSpecial {
    pub what: PasteWhat,
    pub math: PasteMath,
    /// Empty copied cells leave what is there.
    pub skip_blanks: bool,
    /// Rows become columns.
    pub transpose: bool,
}

/// What a clip holds besides cells. Places are counted from its corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Extras {
    pub(crate) merges: Vec<CellRange>,
    pub(crate) links: Vec<CellLink>,
    sparks: Vec<Copied>,
    /// Formulas are relative to the first cell of the ranges, `Placed::from`
    /// on the sheet.
    rules: Vec<Placed<Rule>>,
    validations: Vec<Placed<Validation>>,
    /// Columns with a width of their own.
    widths: BTreeMap<u32, f64>,
    /// Results in cells that an array formula fills.
    spilled: Vec<(u32, u32, CellValue)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Placed<T> {
    item: T,
    from: CellRef,
}

/// Rules and validations: formulas for ranges of cells.
trait OnRanges: Clone + PartialEq {
    fn ranges(&mut self) -> &mut Vec<CellRange>;
    fn formulas(&mut self) -> Vec<&mut String>;

    /// Puts it on other ranges; `from` is the cell its formulas are for.
    fn place(&mut self, from: CellRef, ranges: Vec<CellRange>) {
        let to = origin(&ranges);
        move_formulas(self.formulas(), from, to);
        *self.ranges() = ranges;
    }
}

impl OnRanges for Rule {
    fn ranges(&mut self) -> &mut Vec<CellRange> {
        &mut self.ranges
    }

    fn formulas(&mut self) -> Vec<&mut String> {
        self.formulas_mut()
    }
}

impl OnRanges for Validation {
    fn ranges(&mut self) -> &mut Vec<CellRange> {
        &mut self.ranges
    }

    fn formulas(&mut self) -> Vec<&mut String> {
        self.formulas_mut()
    }
}

/// The parts of `list` on the rows and columns that `inside` maps to places
/// in a clip.
fn taken<T: OnRanges>(
    list: &[T],
    inside: impl Fn(&CellRange) -> Option<CellRange>,
    corner: impl Fn(CellRef) -> CellRef,
) -> Vec<Placed<T>> {
    let mut out = Vec::new();
    for item in list {
        let mut item = item.clone();
        let old = std::mem::take(item.ranges());
        let ranges: Vec<CellRange> = old.iter().filter_map(&inside).collect();
        if ranges.is_empty() {
            continue;
        }
        let from = corner(origin(&ranges));
        move_formulas(item.formulas(), origin(&old), from);
        *item.ranges() = ranges;
        out.push(Placed { item, from });
    }
    out
}

/// Takes `area` off the ranges of a list.
fn clear<T: OnRanges>(list: &mut Vec<T>, area: CellRange) {
    for item in list.iter_mut() {
        if !item.ranges().iter().any(|r| r.intersects(&area)) {
            continue;
        }
        let from = origin(item.ranges());
        let mut ranges = item.ranges().clone();
        cut_ranges(&mut ranges, area);
        item.place(from, ranges);
    }
    list.retain_mut(|item| !item.ranges().is_empty());
}

/// Adds an item, or widens the one that says the same already.
fn join<T: OnRanges>(list: &mut Vec<T>, new: T) {
    let mut new = new;
    let from = origin(new.ranges());
    for old in list.iter_mut() {
        let at = origin(old.ranges());
        let mut same = new.clone();
        same.place(from, old.ranges().clone());
        if same == *old {
            let mut ranges = old.ranges().clone();
            for r in new.ranges().drain(..) {
                add_range(&mut ranges, r);
            }
            old.place(at, ranges);
            return;
        }
    }
    list.push(new);
}

/// Adds a range, or makes the one it continues longer.
fn add_range(ranges: &mut Vec<CellRange>, new: CellRange) {
    for r in ranges.iter_mut() {
        let cols = (r.left, r.right) == (new.left, new.right);
        let rows = (r.top, r.bottom) == (new.top, new.bottom);
        if cols && new.top <= r.bottom.saturating_add(1) && r.top <= new.bottom.saturating_add(1) {
            (r.top, r.bottom) = (r.top.min(new.top), r.bottom.max(new.bottom));
            return;
        }
        if rows && new.left <= r.right.saturating_add(1) && r.left <= new.right.saturating_add(1) {
            (r.left, r.right) = (r.left.min(new.left), r.right.max(new.right));
            return;
        }
    }
    ranges.push(new);
}

fn turned(r: CellRange) -> CellRange {
    CellRange {
        top: r.left,
        left: r.top,
        bottom: r.right,
        right: r.bottom,
    }
}

impl Extras {
    /// Everything in `rect`; `rows` are the rows copied when some are left
    /// out.
    pub fn of(book: &Book, sheet: usize, rect: Rect, rows: Option<&[u32]>) -> Extras {
        let Some(s) = book.sheet(sheet) else {
            return Extras::default();
        };
        let whole = CellRange::from(rect);
        let inside = |r: &CellRange| {
            if !r.intersects(&whole) {
                return None;
            }
            let (top, bottom) = (r.top.max(rect.top), r.bottom.min(rect.bottom));
            let (top, bottom) = match rows {
                Some(rows) => {
                    let first = rows.partition_point(|row| *row < top);
                    let end = rows.partition_point(|row| *row <= bottom);
                    (first < end).then(|| (first as u32, end as u32 - 1))?
                }
                None => (top - rect.top, bottom - rect.top),
            };
            Some(CellRange {
                top,
                bottom,
                left: r.left.max(rect.left) - rect.left,
                right: r.right.min(rect.right) - rect.left,
            })
        };
        let corner = |at: CellRef| CellRef {
            row: match rows {
                Some(rows) => rows.get(at.row as usize).copied().unwrap_or(rect.top),
                None => rect.top + at.row,
            },
            col: rect.left + at.col,
        };
        let in_full = |m: &&CellRange| {
            whole.contains(CellRef {
                row: m.top,
                col: m.left,
            }) && whole.contains(CellRef {
                row: m.bottom,
                col: m.right,
            })
        };
        let spilled = book.filled_in(sheet, rect).into_iter().filter_map(|at| {
            let cell = CellRange::from(Rect::cell(at));
            let place = inside(&cell)?;
            let value = book.value_at(sheet, at).into_owned();
            Some((place.top, place.left, value))
        });
        Extras {
            merges: s
                .merges
                .iter()
                .filter(in_full)
                .filter_map(inside)
                .filter(|m| m.top != m.bottom || m.left != m.right)
                .collect(),
            links: s
                .links
                .iter()
                .filter_map(|l| {
                    let range = inside(&l.range)?;
                    Some(CellLink { range, ..l.clone() })
                })
                .collect(),
            sparks: copied(s, |at| {
                let place = inside(&CellRange::from(Rect::cell(at)))?;
                Some(CellRef {
                    row: place.top,
                    col: place.left,
                })
            }),
            rules: taken(&s.rules, inside, corner),
            validations: taken(&s.validations, inside, corner),
            widths: s
                .col_widths
                .range(rect.left..=rect.right)
                .map(|(c, w)| (c - rect.left, *w))
                .collect(),
            spilled: spilled.collect(),
        }
    }
}

/// Where the copies of a block land.
struct Tiles {
    area: Rect,
    /// The size of one copy.
    rows: u32,
    cols: u32,
    transpose: bool,
}

impl Tiles {
    fn corners(&self) -> impl Iterator<Item = CellRef> + use<> {
        let a = self.area;
        let (rows, cols) = (self.rows as usize, self.cols as usize);
        (a.top..=a.bottom).step_by(rows).flat_map(move |row| {
            (a.left..=a.right)
                .step_by(cols)
                .map(move |col| CellRef { row, col })
        })
    }

    /// The ranges of a clip in every copy. What fills a copy from side to
    /// side becomes one range.
    fn ranges(&self, ranges: &[CellRange]) -> Vec<CellRange> {
        let a = self.area;
        let mut out = Vec::new();
        for r in ranges {
            let r = if self.transpose { turned(*r) } else { *r };
            let spans = |from: u32, to: u32, size: u32, first: u32, last: u32| {
                if from == 0 && to + 1 >= size {
                    return vec![(first, last)];
                }
                let tiles = (first..=last).step_by(size as usize);
                tiles
                    .map(|t| (t + from, (t + to).min(last)))
                    .filter(|(a, b)| a <= b)
                    .collect()
            };
            for (top, bottom) in spans(r.top, r.bottom, self.rows, a.top, a.bottom) {
                for (left, right) in spans(r.left, r.right, self.cols, a.left, a.right) {
                    out.push(CellRange {
                        top,
                        left,
                        bottom,
                        right,
                    });
                }
            }
        }
        out
    }

    /// `list` with the items of a clip on the area.
    fn put<T: OnRanges>(&self, list: &mut Vec<T>, items: &[Placed<T>]) {
        for placed in items {
            let mut item = placed.item.clone();
            let ranges = self.ranges(item.ranges());
            if ranges.is_empty() {
                continue;
            }
            item.place(placed.from, ranges);
            join(list, item);
        }
    }
}

/// A copied block whose rows become columns: where it was and its new
/// corner.
struct Turn<'a> {
    block: Rect,
    to: CellRef,
    /// The sheet it was copied from.
    sheet: &'a str,
}

impl Turn<'_> {
    fn line(index: u32, from: u32, to: u32, limit: u32) -> Option<u32> {
        let moved = i64::from(to) + i64::from(index) - i64::from(from);
        u32::try_from(moved).ok().filter(|i| *i < limit)
    }

    fn corner(&self, c: Corner) -> Option<Corner> {
        Some(Corner {
            row: Self::line(c.col, self.block.left, self.to.row, MAX_ROWS)?,
            col: Self::line(c.row, self.block.top, self.to.col, MAX_COLS)?,
            row_abs: c.col_abs,
            col_abs: c.row_abs,
        })
    }

    /// As in Excel, references with a `$` only turn when they point into the
    /// block.
    fn target(&self, target: RefTarget, here: bool) -> Option<RefTarget> {
        let b = self.block;
        Some(match target {
            RefTarget::Cell(c) => {
                let inside = here
                    && b.contains(CellRef {
                        row: c.row,
                        col: c.col,
                    });
                match inside || !(c.row_abs || c.col_abs) {
                    true => RefTarget::Cell(self.corner(c)?),
                    false => target,
                }
            }
            RefTarget::Area(p, q) => {
                let area = Rect {
                    top: p.row,
                    left: p.col,
                    bottom: q.row,
                    right: q.col,
                };
                let fixed = p.row_abs || p.col_abs || q.row_abs || q.col_abs;
                match here && b.intersects(&area) || !fixed {
                    true => RefTarget::Area(self.corner(p)?, self.corner(q)?),
                    false => target,
                }
            }
            // Whole columns become whole rows.
            RefTarget::Columns(p, q) => {
                let line = |l: LineRef| {
                    let index = Self::line(l.index, b.left, self.to.row, MAX_ROWS)?;
                    Some(LineRef { index, ..l })
                };
                let touches = here && p.index <= b.right && b.left <= q.index;
                match touches || !(p.abs || q.abs) {
                    true => RefTarget::Rows(line(p)?, line(q)?),
                    false => target,
                }
            }
            RefTarget::Rows(p, q) => {
                let line = |l: LineRef| {
                    let index = Self::line(l.index, b.top, self.to.col, MAX_COLS)?;
                    Some(LineRef { index, ..l })
                };
                let touches = here && p.index <= b.bottom && b.top <= q.index;
                match touches || !(p.abs || q.abs) {
                    true => RefTarget::Columns(line(p)?, line(q)?),
                    false => target,
                }
            }
            RefTarget::Invalid => target,
        })
    }

    fn walk(&self, e: &mut Expr) {
        match e {
            Expr::Ref(r) => {
                let sheet = r.sheet.as_deref();
                let here = sheet.is_none_or(|s| s.to_lowercase() == self.sheet.to_lowercase());
                r.target = self.target(r.target, here).unwrap_or(RefTarget::Invalid);
            }
            Expr::Paren(e) | Expr::Unary(_, e) | Expr::Percent(e) => self.walk(e),
            Expr::Binary { first, rest } => {
                self.walk(first);
                rest.iter_mut().for_each(|(_, e)| self.walk(e));
            }
            Expr::Range(a, b) => {
                self.walk(a);
                self.walk(b);
            }
            Expr::Call { args, .. } => args.iter_mut().for_each(|e| self.walk(e)),
            Expr::Number(_)
            | Expr::Text(_)
            | Expr::Bool(_)
            | Expr::Error(_)
            | Expr::Name(_)
            | Expr::Table(_)
            | Expr::Missing => {}
        }
    }

    fn formula(&self, formula: &str) -> String {
        let Ok(mut e) = parse(formula) else {
            return formula.to_owned();
        };
        self.walk(&mut e);
        e.to_formula()
    }
}

/// A cell as an operand: a formula, a number, or nothing that counts.
enum Operand {
    Formula(String),
    Number(f64),
}

fn operand(value: &CellValue, formula: Option<&str>) -> Option<Operand> {
    match (formula, value) {
        (Some(f), _) => Some(Operand::Formula(f.to_owned())),
        (None, CellValue::Number(n)) => Some(Operand::Number(*n)),
        (None, CellValue::Empty) => Some(Operand::Number(0.0)),
        _ => None,
    }
}

/// The content that `math` makes of what is there and what is pasted.
fn calculated(math: PasteMath, old: Operand, new: Operand) -> (CellValue, Option<String>) {
    let sign = match math {
        PasteMath::None | PasteMath::Add => "+",
        PasteMath::Subtract => "-",
        PasteMath::Multiply => "*",
        PasteMath::Divide => "/",
    };
    if let (Operand::Number(a), Operand::Number(b)) = (&old, &new) {
        let n = match math {
            PasteMath::None | PasteMath::Add => a + b,
            PasteMath::Subtract => a - b,
            PasteMath::Multiply => a * b,
            PasteMath::Divide if *b == 0.0 => {
                let error = ErrorKind::Div0.as_str().to_owned();
                return (CellValue::Error(error), None);
            }
            PasteMath::Divide => a / b,
        };
        let value = match n.is_finite() {
            true => CellValue::Number(n),
            false => CellValue::Error(ErrorKind::Num.as_str().to_owned()),
        };
        return (value, None);
    }
    let text = |o: Operand| match o {
        Operand::Formula(f) => format!("({f})"),
        Operand::Number(n) => number_to_text(n),
    };
    let formula = format!("{}{sign}{}", text(old), text(new));
    (CellValue::Empty, Some(formula))
}

/// Finds styles, and adds those that are new.
struct Styles<'a> {
    book: &'a Book,
    made: HashMap<(StyleId, StyleId), StyleId>,
    new: Vec<Style>,
}

impl Styles<'_> {
    /// The style that `mix` makes of the one there and the one pasted.
    fn mixed(
        &mut self,
        old: StyleId,
        new: StyleId,
        mix: impl FnOnce(&mut Style, &Style),
    ) -> StyleId {
        if let Some(id) = self.made.get(&(old, new)) {
            return *id;
        }
        let all = self.book.workbook().styles.iter().chain(&self.new);
        let of = |id: StyleId| {
            let mut all = all.clone();
            all.nth(id.0 as usize).unwrap_or(self.book.style(id))
        };
        let mut style = of(old).clone();
        mix(&mut style, of(new));
        let known = all.clone().position(|s| *s == style);
        let id = StyleId(known.unwrap_or_else(|| all.count()) as u32);
        if known.is_none() {
            self.new.push(style);
        }
        self.made.insert((old, new), id);
        id
    }
}

impl Book {
    /// What a paste at `area` does besides cells and notes. Cut cells take
    /// what they had along.
    pub(crate) fn pasted_parts(
        &self,
        sheet: usize,
        clip: &Clip,
        area: Rect,
        how: PasteSpecial,
    ) -> Result<Vec<SheetOp>, BookError> {
        use PasteWhat as W;
        let mut ops = Vec::new();
        let Some(s) = self.sheet(sheet) else {
            return Ok(ops);
        };
        let (rows, cols) = clip.size();
        let (rows, cols) = match how.transpose {
            true => (cols, rows),
            false => (rows, cols),
        };
        let tiles = Tiles {
            area,
            rows,
            cols,
            transpose: how.transpose,
        };
        let whole = CellRange::from(area);
        let from = CellRange::from(clip.rect);
        let formats = matches!(how.what, W::All | W::Formats | W::NoBorders);
        let checks = matches!(how.what, W::All | W::Validation | W::NoBorders);
        let extras = &clip.extras;
        let here = clip.sheet == sheet;
        let mut set = |part: SheetPart, sheet: usize| ops.push(SheetOp::SetPart { sheet, part });
        // Cut cells leave their sheet as they go.
        let there = self.sheet(clip.sheet).filter(|_| clip.cut && !here);
        if let Some(there) = there {
            let (mut rules, mut list) = (there.rules.clone(), there.validations.clone());
            clear(&mut rules, from);
            clear(&mut list, from);
            let mut merges = there.merges.clone();
            merges.retain(|m| !m.intersects(&from));
            if rules != there.rules {
                set(SheetPart::Rules(rules), clip.sheet);
            }
            if list != there.validations {
                set(SheetPart::Validations(list), clip.sheet);
            }
            if merges != there.merges {
                set(SheetPart::Merges(merges), clip.sheet);
            }
            let links = self.links_without(clip.sheet, &[clip.rect]);
            if links != there.links {
                set(SheetPart::Links(links), clip.sheet);
            }
            let sparks = without(&there.sparks, &[clip.rect]);
            if sparks != there.sparks {
                set(SheetPart::Sparks(sparks), clip.sheet);
            }
        }
        if how.what == W::All && !(extras.sparks.is_empty() && s.sparks.is_empty()) {
            let mut groups = match clip.cut && here {
                true => without(&s.sparks, &[clip.rect, area]),
                false => without(&s.sparks, &[area]),
            };
            let new = extras.sparks.iter();
            groups.extend(new.map(|c| pasted(c, tiles.corners(), area, how.transpose, clip.cut)));
            groups.retain(|g| !g.sparks.is_empty());
            if groups != s.sparks {
                set(SheetPart::Sparks(groups), sheet);
            }
        }
        if how.what == W::All && !(extras.links.is_empty() && s.links.is_empty()) {
            let mut list = match clip.cut && here {
                true => self.links_without(sheet, &[clip.rect, area]),
                false => self.links_without(sheet, &[area]),
            };
            // One cell into many: one link for them all.
            let one = clip.size() == (1, 1);
            list.extend(extras.links.iter().filter(|_| one).map(|l| CellLink {
                range: whole,
                ..l.clone()
            }));
            for corner in tiles.corners().filter(|_| !one) {
                for l in &extras.links {
                    let r = if how.transpose {
                        turned(l.range)
                    } else {
                        l.range
                    };
                    let range = CellRange {
                        top: corner.row + r.top,
                        left: corner.col + r.left,
                        bottom: corner.row + r.bottom,
                        right: corner.col + r.right,
                    };
                    if range.bottom <= area.bottom && range.right <= area.right {
                        list.push(CellLink { range, ..l.clone() });
                    }
                }
            }
            if list != s.links {
                set(SheetPart::Links(list), sheet);
            }
        }
        if formats {
            let mut merges = s.merges.clone();
            if clip.cut && here {
                merges.retain(|m| !m.intersects(&from));
            }
            let cut = |m: &&CellRange| m.intersects(&whole);
            let one = clip.size() == (1, 1);
            for m in merges.iter().filter(cut) {
                let inside = m.top >= area.top
                    && m.left >= area.left
                    && m.bottom <= area.bottom
                    && m.right <= area.right;
                if !inside && !one {
                    return Err(BookError::Refused(
                        "This would change a part of merged cells. Unmerge them, or choose another place",
                    ));
                }
            }
            // A single cell goes into merged ones; a block takes their place.
            if !one {
                merges.retain(|m| !m.intersects(&whole));
            }
            for corner in tiles.corners() {
                for m in &extras.merges {
                    let m = if how.transpose { turned(*m) } else { *m };
                    let m = CellRange {
                        top: corner.row + m.top,
                        left: corner.col + m.left,
                        bottom: corner.row + m.bottom,
                        right: corner.col + m.right,
                    };
                    if m.bottom <= area.bottom && m.right <= area.right {
                        merges.push(m);
                    }
                }
            }
            merges.sort_unstable();
            if merges != s.merges {
                set(SheetPart::Merges(merges), sheet);
            }
            let mut rules = s.rules.clone();
            if clip.cut && here {
                clear(&mut rules, from);
            }
            clear(&mut rules, whole);
            tiles.put(&mut rules, &extras.rules);
            if rules != s.rules {
                set(SheetPart::Rules(rules), sheet);
            }
        }
        if checks {
            let mut list = s.validations.clone();
            if clip.cut && here {
                clear(&mut list, from);
            }
            clear(&mut list, whole);
            tiles.put(&mut list, &extras.validations);
            if list != s.validations {
                set(SheetPart::Validations(list), sheet);
            }
        }
        // Whole columns come with their widths, as in Excel.
        let columns = how.what == W::All && clip.rect.full_cols() && !how.transpose;
        if how.what == W::Widths || columns {
            for col in area.left..=area.right {
                let width = extras.widths.get(&((col - area.left) % cols)).copied();
                if width != s.col_widths.get(&col).copied() {
                    ops.push(SheetOp::SetColWidth { sheet, col, width });
                }
            }
        }
        Ok(ops)
    }

    /// Where a clip goes: a single cell into the first of merged ones.
    pub(crate) fn paste_target(&self, sheet: usize, clip: &Clip, dest: Rect) -> Rect {
        let merged = clip.size() == (1, 1)
            && self
                .sheet(sheet)
                .is_some_and(|s| s.merges.contains(&dest.into()));
        match merged {
            true => Rect::cell(dest.top_left()),
            false => dest,
        }
    }

    /// Pastes copied cells at `dest` in the way `how` says, as one undo
    /// step. Returns the pasted area.
    pub fn paste_special(
        &mut self,
        sheet: usize,
        clip: &Clip,
        dest: Rect,
        how: PasteSpecial,
    ) -> Result<Rect, BookError> {
        use PasteWhat as W;
        if how == PasteSpecial::default() {
            return self.paste_clip(sheet, clip, dest);
        }
        if clip.cut {
            return Err(BookError::Refused(
                "Cut cells can only move as they are. Copy them to choose what to paste",
            ));
        }
        let (rows, cols) = clip.size();
        let (rows, cols) = match how.transpose {
            true => (cols, rows),
            false => (rows, cols),
        };
        if rows > MAX_ROWS || cols > MAX_COLS {
            return Err(BookError::Refused(
                "So many rows do not fit as columns. Copy fewer cells",
            ));
        }
        let dest = self.paste_target(sheet, clip, dest);
        let mut area = paste_area(dest, rows, cols);
        let count = u64::from(area.rows() / rows) * u64::from(area.cols() / cols);
        if count * clip.cells.len().max(1) as u64 > MAX_PASTE_CELLS {
            area = paste_area(Rect::cell(dest.top_left()), rows, cols);
        }
        let tiles = Tiles {
            area,
            rows,
            cols,
            transpose: how.transpose,
        };
        let more = self.pasted_parts(sheet, clip, area, how)?;
        let (mut cells, mut ops) = (Vec::new(), Vec::new());
        let content = !matches!(how.what, W::Notes | W::Validation | W::Widths);
        if content {
            let mut styles = Styles {
                book: self,
                made: HashMap::new(),
                // Those the clip brings have their numbers already.
                new: clip.styles.clone(),
            };
            cells = self.special_cells(sheet, clip, &tiles, how, &mut styles);
            ops.extend(styles.new.into_iter().map(SheetOp::AddStyle));
        }
        ops.extend(more);
        if matches!(how.what, W::All | W::Notes | W::NoBorders) {
            let turned = how.transpose.then(|| clip.turned());
            ops.extend(self.pasted_notes(sheet, turned.as_ref().unwrap_or(clip), area));
        }
        self.put("Paste Special", sheet, cells, ops)?;
        Ok(area)
    }

    fn special_cells(
        &self,
        sheet: usize,
        clip: &Clip,
        tiles: &Tiles,
        how: PasteSpecial,
        styles: &mut Styles<'_>,
    ) -> Vec<(CellRef, Option<Cell>)> {
        use PasteWhat as W;
        let area = tiles.area;
        let turn = |r: u32, c: u32| if how.transpose { (c, r) } else { (r, c) };
        // By the place in the pasted block: the cell, and where it was.
        let mut new: HashMap<(u32, u32), (Cell, CellRef)> = HashMap::new();
        for (r, c, cell) in &clip.cells {
            let from = CellRef {
                row: clip.source_row(*r),
                col: clip.rect.left + c,
            };
            new.insert(turn(*r, *c), (cell.clone(), from));
        }
        let results = matches!(how.what, W::Values | W::ValuesAndNumbers);
        if results || how.math != PasteMath::None {
            for (r, c, value) in &clip.extras.spilled {
                let from = CellRef {
                    row: clip.source_row(*r),
                    col: clip.rect.left + c,
                };
                let slot = new.entry(turn(*r, *c));
                let slot = slot.or_insert_with(|| (Cell::default(), from));
                if slot.0.formula.is_none() {
                    slot.0.value = value.clone();
                }
            }
        }
        let mut places: Vec<CellRef> = Vec::new();
        for corner in tiles.corners() {
            places.extend(new.keys().map(|(r, c)| CellRef {
                row: corner.row.saturating_add(*r),
                col: corner.col.saturating_add(*c),
            }));
        }
        places.retain(|at| area.contains(*at));
        if !how.skip_blanks && how.math == PasteMath::None {
            places.extend(self.cells_in(sheet, area).map(|(at, _)| *at));
        }
        places.sort_unstable();
        places.dedup();

        let wb = self.workbook();
        let band = |at| self.sheet(sheet).map(|s| s.band_style(at));
        let mut out = Vec::new();
        for at in places {
            let key = (
                (at.row - area.top) % tiles.rows,
                (at.col - area.left) % tiles.cols,
            );
            let old = self.cell(sheet, at);
            let old_style = old.map_or_else(|| band(at).unwrap_or_default(), |c| c.style);
            let source = new.get(&key);
            let blank = Cell::default();
            let (cell, from) = source.map_or((&blank, at), |(c, from)| (c, *from));
            let empty = cell.formula.is_none() && cell.value == CellValue::Empty;
            if empty && how.skip_blanks {
                continue;
            }
            let style = match how.what {
                W::Formulas | W::Values => old_style,
                W::FormulasAndNumbers | W::ValuesAndNumbers => {
                    styles.mixed(old_style, cell.style, |old, new| {
                        old.number_format.clone_from(&new.number_format);
                    })
                }
                W::NoBorders => styles.mixed(old_style, cell.style, |old, new| {
                    let borders = old.borders;
                    old.clone_from(new);
                    old.borders = borders;
                }),
                _ => cell.style,
            };
            let formula = cell.formula.as_ref().filter(|_| !results);
            let formula = formula.map(|f| match how.transpose {
                true => {
                    let to = CellRef {
                        row: at.row - key.0,
                        col: at.col - key.1,
                    };
                    let sheet = self.sheet(clip.sheet).map_or("", |s| s.name.as_str());
                    let block = clip.rect;
                    Turn { block, to, sheet }.formula(f)
                }
                false => shift_formula(
                    f,
                    i64::from(at.row) - i64::from(from.row),
                    i64::from(at.col) - i64::from(from.col),
                ),
            });
            let kept = || {
                let old = old.cloned();
                old.or_else(|| empty_cell(wb, sheet, at, style))
                    .map(|c| Cell { style, ..c })
            };
            let done = if how.what == W::Formats {
                kept()
            } else if how.math != PasteMath::None {
                let there = operand(
                    old.map_or(&CellValue::Empty, |c| &c.value),
                    old.and_then(|c| c.formula.as_deref()),
                );
                let pasted = operand(&cell.value, formula.as_deref());
                match there.zip(pasted) {
                    // Text stays as it is.
                    None => kept(),
                    Some((there, pasted)) => {
                        let (value, formula) = calculated(how.math, there, pasted);
                        Some(Cell {
                            value,
                            formula,
                            style,
                            ..Cell::default()
                        })
                    }
                }
            } else if empty {
                empty_cell(wb, sheet, at, style)
            } else {
                Some(Cell {
                    value: cell.value.clone(),
                    spill: cell.spill.clone().filter(|_| formula.is_some()),
                    formula,
                    style,
                })
            };
            if done.as_ref() != old {
                out.push((at, done));
            }
        }
        out
    }

    /// Pastes formulas that show what the copied cells hold, so that it
    /// changes with them.
    pub fn paste_link(&mut self, sheet: usize, clip: &Clip, dest: Rect) -> Result<Rect, BookError> {
        if clip.outside {
            return Err(BookError::Refused(
                "Cells of another program cannot be linked. Paste them instead",
            ));
        }
        let (rows, cols) = clip.size();
        if u64::from(rows) * u64::from(cols) > MAX_PASTE_CELLS {
            return Err(BookError::Refused(
                "These are too many cells to link. Copy fewer of them",
            ));
        }
        let Some(source) = self.sheet(clip.sheet) else {
            return Err(BookError::Refused("The copied sheet is gone"));
        };
        let area = paste_area(Rect::cell(dest.top_left()), rows, cols);
        let one = (rows, cols) == (1, 1);
        let name = (clip.sheet != sheet).then(|| source.name.clone());
        let mut cells = Vec::new();
        for r in 0..area.rows() {
            for c in 0..area.cols() {
                let target = Corner {
                    row: clip.source_row(r),
                    col: clip.rect.left + c,
                    row_abs: one,
                    col_abs: one,
                };
                let formula = Expr::Ref(ed_formula::Reference {
                    sheet: name.clone(),
                    target: RefTarget::Cell(target),
                });
                let at = CellRef {
                    row: area.top + r,
                    col: area.left + c,
                };
                let old = self.cell(sheet, at).map(|c| c.style);
                let band = self.sheet(sheet).map(|s| s.band_style(at));
                let cell = Cell {
                    formula: Some(formula.to_formula()),
                    style: old.or(band).unwrap_or_default(),
                    ..Cell::default()
                };
                cells.push((at, Some(cell)));
            }
        }
        self.put("Paste Link", sheet, cells, Vec::new())?;
        Ok(area)
    }
}
