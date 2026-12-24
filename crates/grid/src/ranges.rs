//! Several ranges selected at once: with Ctrl and the mouse, by Go To
//! Special, or by typing `A1:A9,C1:C9` in the name box.

use ed_model::sheet::{CellRange, CellRef, SheetPart, Validation, cut_ranges, origin};
use ed_model::sheet_ops::Axis;
use gpui::Context;

use crate::book::{Book, BookError};
use crate::nav::{Dir, Rect, Selection};
use crate::rules::move_formulas;
use crate::view::{SheetView, short_message};

/// Takes the cells of `area` out of `list`.
pub(crate) fn cut(list: &mut Vec<Rect>, area: Rect) {
    if !list.iter().any(|r| r.intersects(&area)) {
        return;
    }
    let mut ranges: Vec<CellRange> = list.iter().map(|r| (*r).into()).collect();
    cut_ranges(&mut ranges, area.into());
    *list = ranges.into_iter().map(Rect::from).collect();
}

/// The rows or columns that `ranges` touch, as sorted first and last ones
/// that do not meet.
pub(crate) fn lines(ranges: &[Rect], axis: Axis) -> Vec<(u32, u32)> {
    let mut all: Vec<(u32, u32)> = ranges
        .iter()
        .map(|r| match axis {
            Axis::Rows => (r.top, r.bottom),
            Axis::Cols => (r.left, r.right),
        })
        .collect();
    all.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (first, last) in all {
        match out.last_mut() {
            Some(before) if first <= before.1 + 1 => before.1 = before.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// `A1:B2,D4`; many are cut short.
pub(crate) fn name(ranges: &[Rect]) -> String {
    const MOST: usize = 8;
    let names: Vec<String> = ranges.iter().take(MOST).map(Rect::name).collect();
    let more = if ranges.len() > MOST { ",…" } else { "" };
    names.join(",") + more
}

impl Book {
    /// Runs `f` as one undo step, whatever it calls.
    pub(crate) fn as_one<T>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Book) -> Result<T, BookError>,
    ) -> Result<T, BookError> {
        let before = self.steps();
        let result = f(self);
        match &result {
            Ok(_) => self.join_steps(before, label),
            Err(_) => while self.steps() > before && self.undo() {},
        }
        result
    }

    /// Lets the cells of `ranges` take only what `v` says; its formulas are
    /// for the top left cell of them all.
    pub(crate) fn set_validation_on(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        v: Option<Validation>,
    ) -> Result<(), BookError> {
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let mut list = s.validations.clone();
        for old in &mut list {
            let from = origin(&old.ranges);
            for r in ranges {
                cut_ranges(&mut old.ranges, (*r).into());
            }
            let to = origin(&old.ranges);
            move_formulas(old.formulas_mut(), from, to);
        }
        list.retain(|v| !v.ranges.is_empty());
        list.extend(v.map(|v| Validation {
            ranges: ranges.iter().map(|r| (*r).into()).collect(),
            ..v
        }));
        self.set_part("Data validation", sheet, SheetPart::Validations(list))
    }
}

/// The ranges selected besides the one with the active cell. They count
/// while the selection is still `of`: whatever selects cells without a word
/// about them drops them.
#[derive(Default)]
pub(crate) struct Others {
    of: (usize, Selection),
    list: Vec<Rect>,
    /// The click with Ctrl was on a selected cell: letting go of the mouse
    /// takes the cells out.
    takes: bool,
}

impl Others {
    /// Those beside this selection.
    pub(crate) fn list_of(&self, sheet: usize, sel: Selection) -> &[Rect] {
        match self.of == (sheet, sel) {
            true => &self.list,
            false => &[],
        }
    }
}

impl SheetView {
    pub(crate) fn others(&self) -> &[Rect] {
        match self.others.of == (self.sheet, self.sel) {
            true => &self.others.list,
            false => &[],
        }
    }

    /// Everything selected, no cell twice. The range with the active cell is
    /// the last one.
    pub(crate) fn rects(&self) -> Vec<Rect> {
        let main = self.rect();
        let mut all = self.others().to_vec();
        cut(&mut all, main);
        all.push(main);
        all
    }

    /// Selects these too, next to the range with the active cell.
    pub(crate) fn select_too(&mut self, list: Vec<Rect>) {
        self.others = Others {
            of: (self.sheet, self.sel),
            list,
            takes: false,
        };
    }

    /// Forgets the others once the selection is another one.
    pub(crate) fn drop_others(&mut self) {
        if self.others.of != (self.sheet, self.sel) {
            self.others = Others::default();
        }
    }

    /// Changes the range with the active cell; the others stay.
    pub(crate) fn resizing(&mut self, f: impl FnOnce(&mut Self)) {
        let had = !self.others().is_empty();
        f(self);
        if had {
            self.others.of = (self.sheet, self.sel);
        }
    }

    /// Selects one more range, or takes it out when `at` is selected.
    pub(crate) fn one_more(&mut self, at: Option<CellRef>, f: impl FnOnce(&mut Self)) {
        let list = self.rects();
        let takes = at.is_some_and(|at| list.iter().any(|r| r.contains(at)));
        f(self);
        let of = (self.sheet, self.sel);
        self.others = Others { of, list, takes };
    }

    /// The mouse let go of a new range.
    pub(crate) fn range_done(&mut self) {
        if !std::mem::take(&mut self.others.takes) {
            return;
        }
        let mut list = self.others().to_vec();
        cut(&mut list, self.rect());
        // One range stays selected whatever happens.
        match list.is_empty() {
            true => self.others = Others::default(),
            false => self.set_ranges(list),
        }
    }

    /// Selects these ranges; the last one gets the active cell.
    pub(crate) fn set_ranges(&mut self, mut list: Vec<Rect>) {
        let Some(main) = list.pop() else { return };
        self.sel.select_rect(main);
        self.sel.active = main.top_left();
        self.others = Others {
            of: (self.sheet, self.sel),
            list,
            takes: false,
        };
    }

    /// Selects several ranges and shows the first one.
    pub fn select_ranges(&mut self, mut list: Vec<Rect>, cx: &mut Context<Self>) {
        if list.is_empty() || !self.finish_edit(cx) {
            return;
        }
        // The active cell is in the first one.
        list.rotate_left(1);
        self.set_ranges(list);
        self.scroll_to(self.sel.active);
        self.done(cx);
    }

    /// Enter and Tab with several ranges: on in this one, then in the next.
    pub(crate) fn advance_among(&mut self, dir: Dir) {
        let shown = |v: &Self| {
            let at = v.sel.active;
            let merged = v.book.merge_at(v.sheet, at);
            v.book.visible(v.sheet, at, dir) == at && merged.is_none_or(|m| m.top_left() == at)
        };
        for _ in 0..1000 {
            let main = self.sel.rect();
            let (first, last) = (main.top_left(), last_cell(&main));
            let forward = matches!(dir, Dir::Down | Dir::Right);
            let end = if forward { last } else { first };
            if self.sel.active != end {
                self.resizing(|v| v.sel.advance(dir));
            } else {
                let mut list = self.others().to_vec();
                if forward {
                    list.push(main);
                    // The one selected first comes next.
                    list.rotate_left(1);
                } else {
                    list.insert(0, main);
                }
                self.set_ranges(list);
                if !forward {
                    let at = last_cell(&self.sel.rect());
                    self.resizing(|v| v.sel.active = at);
                }
            }
            if shown(self) {
                break;
            }
        }
    }

    /// Runs `f` for every selected range, as one undo step.
    pub(crate) fn on_each(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        mut f: impl FnMut(&mut Book, usize, Rect) -> Result<(), BookError>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        let (sheet, all) = (self.sheet, self.rects());
        let result = match all[..] {
            [r] => f(&mut self.book, sheet, r),
            _ => self.book.as_one(label, |book| {
                all.iter().try_for_each(|r| f(book, sheet, *r))
            }),
        };
        if let Err(e) = result {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }

    /// Ctrl+Enter: what is typed goes into every selected cell.
    pub(crate) fn enter_everywhere(&mut self, cx: &mut Context<Self>) {
        let typed = match &self.edit {
            Some(e) if e.target == crate::view::Target::Cell(self.sel.active) => {
                e.line.text.clone()
            }
            _ => String::new(),
        };
        let several = !self.is_single() && self.edit.is_some() && !typed.is_empty();
        if !several {
            self.finish_edit(cx);
            return self.done(cx);
        }
        let (sheet, at, all) = (self.sheet, self.sel.active, self.rects());
        let before = self.book.steps();
        if !self.finish_edit(cx) {
            return;
        }
        let result = self.book.repeat(sheet, at, &typed, &all);
        self.book.join_steps(before, "Typing");
        if let Err(e) = result {
            self.message = Some(short_message(&e));
        }
        self.after_book_change(cx);
        self.done(cx);
    }
}

fn last_cell(r: &Rect) -> CellRef {
    CellRef {
        row: r.bottom,
        col: r.right,
    }
}
