//! What is proposed and not accepted yet, on the sheet.
//!
//! The workbook never has any of it. A second book has the proposals in it,
//! calculated, and the cells of a frame are drawn from that one, while every
//! command, saving, printing, copying and searching go on with the workbook.
//! What is edited beside the proposals is done in the second book as well;
//! an edit of something proposed makes it stale, and the workbook itself
//! shows until there is a new one.
//!
//! Rows and columns that a proposal puts in or takes out make the cells of
//! the second book stand elsewhere. A frame is then drawn with the numbers
//! of the second book, and its layout gets those of the workbook, so that
//! the mouse and the keys meet the cells that are there.

use gpui::{
    Bounds, Context, IntoElement, MouseButton, ParentElement, Pixels, Point, SharedString, Styled,
    Window, div, point, prelude::*, px, rgb,
};

use std::collections::HashSet;

use ed_model::sheet::{Cell, CellRef, PartKind, SheetPart};
use ed_model::sheet_ops::{Axis, SheetOp, SheetTarget};
use ed_model::suggest::Inspect;

use crate::book::{Book, SheetMove, rewrite_formula};
use crate::clip::Clip;
use crate::nav::{Rect, Selection};
use crate::paint::{Draw, Layout, RowHeights};
use crate::shifts::{Shifts, pushed};
use crate::view::{Hit, SheetView, theme};
use crate::windows::Seat;

/// Runs `f` and prints how long it took, when `NEXIS_TIMING` is set: for
/// measuring in the program itself.
pub fn timed<R>(what: &str, f: impl FnOnce() -> R) -> R {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !ON.get_or_init(|| std::env::var_os("NEXIS_TIMING").is_some()) {
        return f();
    }
    let start = std::time::Instant::now();
    let r = f();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!("{what}: {ms:.2} ms");
    r
}

/// How the sheet shows what is proposed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProposedLook {
    /// With a tint on what is new.
    #[default]
    Marked,
    /// The workbook as it is.
    Before,
    /// As if all were accepted.
    After,
}

/// The cells one proposal changes, by the sheets of the second book.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposedCells {
    pub card: u64,
    pub title: String,
    pub places: Vec<(usize, Rect)>,
}

/// Rows or columns of the workbook that a proposal takes out.
#[derive(Clone, Debug, PartialEq)]
pub struct GoneLines {
    pub card: u64,
    /// The sheet of the second book, and where in it they would stand.
    pub sheet: usize,
    pub axis: Axis,
    pub at: u32,
    /// Their numbers in the workbook.
    pub lines: Vec<u32>,
}

/// A book with the proposals accepted in it.
pub struct Waiting {
    pub book: Book,
    pub cards: Vec<ProposedCells>,
    /// Sheets of it whose cells stand elsewhere than now, and how.
    pub moved: Vec<(usize, Shifts)>,
    /// The cells of these sheets that proposals write.
    pub written: HashSet<(usize, CellRef)>,
    pub gone: Vec<GoneLines>,
}

/// What belongs to the second book as it is now: other than when all is
/// accepted, rows and columns that would go can stand in it.
#[derive(Clone)]
struct Places {
    cards: Vec<ProposedCells>,
    moved: Vec<(usize, Shifts)>,
    written: HashSet<(usize, CellRef)>,
}

pub(crate) struct Proposals {
    /// While a frame is drawn, the workbook itself.
    book: Book,
    heights: RowHeights,
    cards: Vec<ProposedCells>,
    moved: Vec<(usize, Shifts)>,
    written: HashSet<(usize, CellRef)>,
    gone: Vec<GoneLines>,
    /// While what goes stands in the second book: how it was without.
    without: Option<Places>,
    /// The first cell shown in the workbook's numbers and in those of the
    /// second book: a new row has none of the first kind.
    corner: Option<([u32; 2], [u32; 2])>,
    /// Where the proposals were in the last frame of a sheet that moved.
    spots: Option<Vec<(u64, Bounds<Pixels>)>>,
    /// Where each sheet of the workbook is in the second book.
    places: Vec<Option<usize>>,
    /// The sheets that are only proposed.
    new: Vec<usize>,
    /// The one of them that is looked at, and where.
    viewing: Option<(usize, Box<Seat>)>,
    look: ProposedLook,
    /// The proposal looked at, as an index of `cards`.
    at: usize,
    stale: bool,
    /// The version of the workbook when it was compared last.
    seen: u64,
    /// The changed cell under the mouse.
    mouse: Option<CellRef>,
}

/// Where sheets are after `moves`, and which came.
fn follow(count: usize, moves: &[SheetMove]) -> (Vec<Option<usize>>, Vec<usize>) {
    let mut now: Vec<Option<usize>> = (0..count).map(Some).collect();
    for m in moves {
        match *m {
            SheetMove::Added(at) => now.insert(at.min(now.len()), None),
            SheetMove::Removed(at) if at < now.len() => {
                now.remove(at);
            }
            SheetMove::Moved { from, to } if from < now.len() => {
                let sheet = now.remove(from);
                now.insert(to.min(now.len()), sheet);
            }
            _ => {}
        }
    }
    let at = |sheet: usize| now.iter().position(|s| *s == Some(sheet));
    let places = (0..count).map(at).collect();
    let new = (0..now.len()).filter(|i| now[*i].is_none()).collect();
    (places, new)
}

impl Proposals {
    /// Sheets have the same places in both, new ones after them.
    fn is_plain(&self) -> bool {
        self.places.iter().enumerate().all(|(i, p)| *p == Some(i))
    }

    /// How the cells of a sheet of the second book moved, if they did.
    fn shifts(&self, sheet: usize) -> Option<&Shifts> {
        let mut all = self.moved.iter();
        all.find(|m| m.0 == sheet).map(|m| &m.1)
    }

    /// The proposals on a sheet with this layout of it, and where they are.
    fn spots_on(&self, sheet: usize, l: &Layout) -> Vec<(u64, Bounds<Pixels>)> {
        let clip = l.cells_clip();
        let spot = |c: &ProposedCells| {
            let here = c.places.iter().filter(|p| p.0 == sheet);
            let bounds = here.filter_map(|p| Some(l.rect_bounds(p.1)?.intersect(&clip)));
            let bounds = bounds.filter(|b| b.size.width > px(1.) && b.size.height > px(1.));
            Some((c.card, bounds.reduce(|a, b| a.union(&b))?))
        };
        self.cards.iter().filter_map(spot).collect()
    }

    /// Whether an operation meets a cell that is proposed.
    fn meets(&self, targets: &[SheetTarget]) -> bool {
        // Its cells have other numbers there.
        let moved = targets.iter().any(|t| match t {
            SheetTarget::Cell { sheet, .. }
            | SheetTarget::Range { sheet, .. }
            | SheetTarget::Band { sheet, .. } => self.shifts(*sheet).is_some(),
            _ => !self.moved.is_empty(),
        });
        if moved {
            return true;
        }
        let of = |sheet: usize| {
            let all = self.cards.iter().flat_map(|c| &c.places);
            all.filter(move |p| p.0 == sheet).map(|p| p.1)
        };
        targets.iter().any(|t| match t {
            SheetTarget::Cell { sheet, at } => of(*sheet).any(|r| r.contains(*at)),
            SheetTarget::Range { sheet, .. } | SheetTarget::Band { sheet, .. } => {
                of(*sheet).next().is_some()
            }
            SheetTarget::Sheet(_) | SheetTarget::SheetName(_) => true,
            _ => false,
        })
    }
}

impl Proposals {
    /// Puts the rows and columns that would go back into the second book, to
    /// be seen there, or takes them out again.
    fn show_gone(&mut self, real: &Book, on: bool) {
        if self.gone.is_empty() || on == self.without.is_some() {
            return;
        }
        self.heights = RowHeights::default();
        (self.corner, self.spots) = (None, None);
        if let Some(p) = self.without.take() {
            let mut done = true;
            for g in &self.gone {
                let count = g.lines.len() as u32;
                let op = SheetOp::delete(g.sheet, g.axis, g.at, count);
                done &= self
                    .book
                    .apply("", &[op.rewriting(rewrite_formula)])
                    .is_ok();
            }
            self.stale |= !done;
            (self.cards, self.moved, self.written) = (p.cards, p.moved, p.written);
            return;
        }
        self.without = Some(Places {
            cards: self.cards.clone(),
            moved: self.moved.clone(),
            written: self.written.clone(),
        });
        // Those further down first, so that the places of the others hold.
        let key = |g: &GoneLines| (g.sheet, g.at, g.lines.first().copied());
        self.gone.sort_by_key(|g| std::cmp::Reverse(key(g)));
        for g in self.gone.clone() {
            self.put_back(real, &g);
        }
        // To take them out in turn, each from where it stands then.
        self.gone.reverse();
    }

    fn put_back(&mut self, real: &Book, g: &GoneLines) {
        let home = self.places.iter().position(|p| *p == Some(g.sheet));
        let Some(from) = home.and_then(|h| real.sheet(h)) else {
            return;
        };
        let (axis, at, count) = (g.axis, g.at, g.lines.len() as u32);
        let mut op = SheetOp::insert(g.sheet, axis, at, count).rewriting(rewrite_formula);
        if let SheetOp::Insert { widths, styles, .. } = &mut op {
            for (i, line) in (at..).zip(&g.lines) {
                let style = match axis {
                    Axis::Rows => from.row_styles.get(line),
                    Axis::Cols => from.col_styles.get(line),
                };
                styles.extend(style.map(|s| (i, *s)));
                let width = from.col_widths.get(line).filter(|_| axis == Axis::Cols);
                widths.extend(width.map(|w| (i, *w)));
            }
        }
        if self.book.apply("", &[op]).is_err() {
            self.stale = true;
            return;
        }
        if axis == Axis::Rows
            && let Some(SheetPart::RowHeights(mut all)) = self
                .book
                .sheet(g.sheet)
                .map(|s| s.part(PartKind::RowHeights))
        {
            for (i, line) in (at..).zip(&g.lines) {
                all.set(i, i, from.row_heights.get(*line));
            }
            let part = SheetPart::RowHeights(all);
            let sheet = g.sheet;
            let _ = self.book.apply("", &[SheetOp::SetPart { sheet, part }]);
        }
        // Only to be seen: no sum counts them.
        let mut cells: Vec<(CellRef, Cell)> = Vec::new();
        for (i, line) in (at..).zip(&g.lines) {
            let (row, col) = (CellRef { row: *line, col: 0 }, *line);
            let shown = |c: &Cell| Cell {
                formula: None,
                spill: None,
                ..c.clone()
            };
            match axis {
                Axis::Rows => {
                    let all = from.cells.range(row..);
                    let all = all.take_while(|(p, _)| p.row == *line);
                    cells.extend(all.map(|(p, c)| (CellRef { row: i, ..*p }, shown(c))));
                }
                Axis::Cols => {
                    let all = from.cells.iter().filter(|(p, _)| p.col == col);
                    cells.extend(all.map(|(p, c)| (CellRef { col: i, ..*p }, shown(c))));
                }
            }
        }
        self.book.lay_in(g.sheet, cells);
        for c in &mut self.cards {
            for (_, r) in c.places.iter_mut().filter(|p| p.0 == g.sheet) {
                *r = pushed(axis, at, count, *r);
            }
        }
        let written = std::mem::take(&mut self.written);
        self.written = written
            .into_iter()
            .map(|(sheet, cell)| match sheet == g.sheet {
                true => (sheet, pushed(axis, at, count, Rect::cell(cell)).top_left()),
                false => (sheet, cell),
            })
            .collect();
        if let Some((_, shifts)) = self.moved.iter_mut().find(|m| m.0 == g.sheet) {
            shifts.show_again(axis, at, g.lines.clone());
        }
        let (rows, cols) = self.book.extent(g.sheet);
        let whole = match axis {
            Axis::Rows => Rect {
                top: at,
                bottom: at + count - 1,
                left: 0,
                right: cols.max(1) - 1,
            },
            Axis::Cols => Rect {
                top: 0,
                bottom: rows.max(1) - 1,
                left: at,
                right: at + count - 1,
            },
        };
        let card = self.cards.iter_mut().find(|c| c.card == g.card);
        if let Some(place) = card.and_then(|c| c.places.iter_mut().find(|p| p.0 == g.sheet)) {
            place.1 = whole;
        }
    }

    /// Whole rows and columns end with the cells that are used.
    fn trim(&mut self) {
        for c in &mut self.cards {
            for (sheet, r) in &mut c.places {
                let (rows, cols) = self.book.extent(*sheet);
                r.right = r.right.min(cols.max(r.left + 1) - 1);
                r.bottom = r.bottom.min(rows.max(r.top + 1) - 1);
            }
        }
    }
}

/// What the view had in the numbers of the workbook.
struct Stood {
    sel: Selection,
    others: crate::ranges::Others,
    clip: Option<Clip>,
    marks: Vec<Rect>,
}

impl SheetView {
    /// Shows these proposals instead of those before; `None` ends it.
    /// `waiting` was made from the workbook as it is now.
    pub fn set_proposals(&mut self, waiting: Option<Waiting>, cx: &mut Context<Self>) {
        let before = self.proposed.take();
        self.tinted.clear();
        self.book.keep_ops(waiting.is_some());
        if let Some(Waiting {
            book,
            cards,
            moved,
            written,
            gone,
        }) = waiting
        {
            let (places, new) = follow(self.book.sheet_count(), book.sheet_moves());
            let look = before.as_ref().map(|p| p.look).unwrap_or_default();
            // The same one, or the first of those after it that is left.
            let rest = before.as_ref().map(|p| &p.cards[p.at.min(p.cards.len())..]);
            let mut rest = rest.unwrap_or_default().iter();
            let at = rest.find_map(|c| cards.iter().position(|d| d.card == c.card));
            let at = at.unwrap_or(0);
            // The sheet looked at stays, if there still is one of its name.
            let viewing = before.and_then(|p| {
                let (at, seat) = p.viewing?;
                let name = p.book.sheet(at)?.name.clone();
                let is = |i: &&usize| book.sheet(**i).is_some_and(|s| s.name == name);
                let at = *new.iter().find(is)?;
                let mut seat = seat;
                seat.go_to(at);
                Some((at, seat))
            });
            let at = at.min(cards.len().saturating_sub(1));
            let mut new = Box::new(Proposals {
                at,
                seen: self.book.version(),
                book,
                heights: RowHeights::default(),
                cards,
                moved,
                written,
                gone,
                without: None,
                corner: None,
                spots: None,
                places,
                new,
                viewing,
                look,
                stale: false,
                mouse: None,
            });
            new.trim();
            new.show_gone(&self.book, look == ProposedLook::Marked);
            self.proposed = Some(new);
        }
        cx.notify();
    }

    pub fn has_proposals(&self) -> bool {
        self.proposed.is_some()
    }

    /// An edit met a proposal: there have to be new ones, or none.
    pub fn proposals_are_stale(&mut self) -> bool {
        self.follow_edits();
        self.proposed.as_ref().is_some_and(|p| p.stale)
    }

    pub fn proposed_look(&self) -> ProposedLook {
        self.proposed.as_ref().map(|p| p.look).unwrap_or_default()
    }

    pub fn set_proposed_look(&mut self, look: ProposedLook, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.proposed {
            p.look = look;
            if look == ProposedLook::Before {
                p.viewing = None;
            }
            p.show_gone(&self.book, look == ProposedLook::Marked);
            cx.notify();
        }
    }

    /// Does in the second book what was done to the workbook.
    fn follow_edits(&mut self) {
        let Some(p) = &mut self.proposed else { return };
        if p.seen == self.book.version() {
            return;
        }
        p.seen = self.book.version();
        // Who edits sees the sheet that is edited.
        p.viewing = None;
        let ops = self.book.take_ops();
        if p.stale || ops.is_empty() {
            return;
        }
        let targets = ops.iter().flat_map(|op| p.book.workbook().targets(op));
        let targets: Vec<SheetTarget> = targets.collect();
        p.heights = RowHeights::default();
        p.stale = !p.is_plain() || p.meets(&targets) || p.book.apply("", &ops).is_err();
    }

    /// The sheet of the second book that shows now.
    fn proposed_sheet(&self) -> Option<usize> {
        let p = self.proposed.as_ref()?;
        if p.stale || p.look == ProposedLook::Before {
            return None;
        }
        if let Some((at, _)) = &p.viewing {
            return Some(*at);
        }
        let at = (*p.places.get(self.sheet)?)?;
        // While a cell is written the editor has to be on its own sheet, and
        // paper has its own places for the cells.
        let moved = p.shifts(at).is_some();
        let written = self.edit.is_some() && (moved || at != self.sheet);
        (!written && !(moved && self.on_paper())).then_some(at)
    }

    /// Whether the sheet shows with rows or columns that came or went: it
    /// scrolls by those of the second book, or new ones would be passed over.
    pub(crate) fn has_moved_cells(&self) -> bool {
        let shown = self.proposed_sheet().zip(self.proposed.as_ref());
        shown.is_some_and(|(to, p)| p.shifts(to).is_some())
    }

    /// Whether a sheet is looked at that is only proposed.
    pub fn is_viewing_proposed(&self) -> bool {
        self.proposed.as_ref().is_some_and(|p| p.viewing.is_some())
    }

    /// The cells of a frame, with what is proposed.
    pub(crate) fn frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        timed("sheet follows", || self.follow_edits());
        timed("sheet frame", || self.shown_frame(bounds, window))
    }

    fn shown_frame(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Vec<Draw> {
        self.tinted.clear();
        self.struck.clear();
        self.unreal.clear();
        if let Some(p) = &mut self.proposed {
            p.spots = None;
        }
        let Some(to) = self.proposed_sheet() else {
            return self.grid_frame(bounds, window);
        };
        let viewing = self.is_viewing_proposed();
        let draws = self.lend(to, |v| v.grid_frame(bounds, window));
        if !viewing {
            self.number_as_here(to);
            // What can be pressed is there in the workbook, too.
            if let Some(l) = self.layout.take() {
                self.buttons = self.find_buttons(&l);
                self.layout = Some(l);
            }
            let real = self.book.sheet(self.sheet).map_or(0, |s| s.drawings.len());
            self.drawings.placed.retain(|d| d.index < real);
        }
        draws
    }

    /// Runs `f` with the second book, on its sheet `to`. It may look and
    /// scroll, not edit.
    fn lend<R>(&mut self, to: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(mut p) = self.proposed.take() else {
            return f(self);
        };
        let home = self.sheet;
        let shifts = p.shifts(to).filter(|_| p.viewing.is_none()).cloned();
        let stood = shifts.as_ref().map(|s| self.go_over(s, &p));
        // The window's zoom and bars are those of the workbook.
        if p.viewing.is_none()
            && let Some(screen) = self.book.sheet(home).map(|s| s.screen.clone())
            && let Some(mine) = p.book.screen_mut(to)
        {
            *mine = screen;
        }
        std::mem::swap(&mut self.book, &mut p.book);
        match &mut p.viewing {
            Some((_, seat)) => self.swap_with(seat),
            None => {
                std::mem::swap(&mut self.heights, &mut p.heights);
                self.sheet = to;
            }
        }
        self.lent = Some((p, home));
        let r = f(self);
        let Some((mut p, home)) = self.lent.take() else {
            return r;
        };
        std::mem::swap(&mut self.book, &mut p.book);
        match &mut p.viewing {
            Some((_, seat)) => self.swap_with(seat),
            None => {
                std::mem::swap(&mut self.heights, &mut p.heights);
                self.sheet = home;
            }
        }
        if let (Some(shifts), Some(stood)) = (shifts, stood) {
            self.come_back(&shifts, stood, &mut p);
        }
        self.proposed = Some(p);
        r
    }

    /// The selection and the corner in the numbers of the second book.
    fn go_over(&mut self, shifts: &Shifts, p: &Proposals) -> Stood {
        let corner = [self.top, self.left];
        let marks = std::mem::take(&mut self.marks);
        let stood = Stood {
            sel: self.sel,
            clip: self.clip.take(),
            others: std::mem::take(&mut self.others),
            marks,
        };
        let others: Vec<Rect> = stood
            .others
            .list_of(self.sheet, stood.sel)
            .iter()
            .map(|r| {
                let last = CellRef {
                    row: r.bottom,
                    col: r.right,
                };
                Rect::spanning(shifts.cell_now(r.top_left()), shifts.cell_now(last))
            })
            .collect();
        self.sel = Selection {
            active: shifts.cell_now(stood.sel.active),
            anchor: shifts.cell_now(stood.sel.anchor),
            corner: shifts.cell_now(stood.sel.corner),
        };
        if !others.is_empty() {
            self.select_too(others);
        }
        let known = p.corner.filter(|c| c.0 == corner).map(|c| c.1);
        [self.top, self.left] = known.unwrap_or_else(|| {
            [
                shifts.near(Axis::Rows, corner[0]),
                shifts.near(Axis::Cols, corner[1]),
            ]
        });
        self.reveal = self.reveal.map(|row| shifts.near(Axis::Rows, row));
        stood
    }

    fn come_back(&mut self, shifts: &Shifts, stood: Stood, p: &mut Proposals) {
        let there = [self.top, self.left];
        let here = [
            shifts.near_before(Axis::Rows, there[0]),
            shifts.near_before(Axis::Cols, there[1]),
        ];
        p.corner = Some((here, there));
        [self.top, self.left] = here;
        self.reveal = self.reveal.map(|row| shifts.near_before(Axis::Rows, row));
        (self.sel, self.others) = (stood.sel, stood.others);
        (self.clip, self.marks) = (stood.clip, stood.marks);
    }

    /// Gives the layout of a frame of the second book the numbers that its
    /// rows and columns have in the workbook. New ones have none.
    fn number_as_here(&mut self, to: usize) {
        let shifts = self.proposed.as_ref().and_then(|p| p.shifts(to)).cloned();
        let (Some(shifts), Some(mut l)) = (shifts, self.layout.take()) else {
            return;
        };
        let spots = self.proposed.as_ref().map(|p| p.spots_on(to, &l));
        if let Some(p) = &mut self.proposed {
            p.spots = spots;
        }
        let clip = l.cells_clip();
        let size = l.bounds.size;
        let (wide, high) = (f32::from(size.width), f32::from(size.height));
        let origin = l.bounds.origin;
        let abs = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(origin + point(px(x), px(y)), gpui::size(px(w), px(h)))
        };
        let mut unreal = Vec::new();
        let mut keep = |axis: Axis, lines: &mut Vec<(u32, f32, f32)>, fixed: &mut usize| {
            let was = *fixed;
            let mut out = Vec::with_capacity(lines.len());
            for (i, (line, from, long)) in lines.drain(..).enumerate() {
                match shifts.before(axis, line).0 {
                    Some(old) => out.push((old, from, long)),
                    None => {
                        *fixed -= usize::from(i < was);
                        unreal.push(match axis {
                            Axis::Rows => abs(0., from, wide, long),
                            Axis::Cols => abs(from, 0., long, high),
                        });
                    }
                }
            }
            *lines = out;
        };
        let (mut rows, mut cols) = (std::mem::take(&mut l.rows), std::mem::take(&mut l.cols));
        let (mut fixed_cols, mut fixed_rows) = l.fixed;
        keep(Axis::Rows, &mut rows, &mut fixed_rows);
        keep(Axis::Cols, &mut cols, &mut fixed_cols);
        (l.rows, l.cols, l.fixed) = (rows, cols, (fixed_cols, fixed_rows));
        let near = |(col, row): (u32, u32)| {
            (
                shifts.near_before(Axis::Cols, col),
                shifts.near_before(Axis::Rows, row),
            )
        };
        (l.from, l.first) = (near(l.from), near(l.first));
        unreal.retain(|b: &Bounds<Pixels>| b.intersects(&clip));
        self.unreal = unreal;
        let tinted = std::mem::take(&mut self.tinted);
        self.tinted = tinted
            .into_iter()
            .filter_map(|at| shifts.cell_before(at))
            .collect();
        self.layout = Some(l);
    }

    /// What a row or column is called in the headings.
    pub(crate) fn line_name(&self, axis: Axis, line: u32) -> String {
        let marked = self.lent.as_ref().map(|(p, _)| p);
        let marked = marked.filter(|p| p.look == ProposedLook::Marked && p.viewing.is_none());
        let line = match marked.and_then(|p| p.shifts(self.sheet)) {
            // The numbers of now, which the name box and formulas have.
            Some(shifts) => match shifts.before(axis, line).0 {
                Some(line) => line,
                None => return "+".to_owned(),
            },
            None => line,
        };
        match axis {
            Axis::Rows => (line + 1).to_string(),
            Axis::Cols => ed_formula::column_name(line),
        }
    }

    /// Notes which cells in view are not as in the workbook.
    pub(crate) fn find_tinted(&mut self, l: &Layout) {
        self.tinted.clear();
        self.struck.clear();
        let Some((p, home)) = &self.lent else { return };
        if p.look != ProposedLook::Marked || p.viewing.is_some() {
            return;
        }
        let shifts = p.shifts(self.sheet);
        let (rows_used, cols_used) = self.book.extent(self.sheet);
        for (row, ..) in &l.rows {
            for (col, ..) in &l.cols {
                let at = CellRef {
                    row: *row,
                    col: *col,
                };
                if let Some(shifts) = shifts {
                    let new = self.book.cell(self.sheet, at);
                    if shifts.is_gone(at) {
                        if at.row < rows_used && at.col < cols_used {
                            self.struck.push(at);
                        }
                        continue;
                    }
                    let same = match shifts.cell_before(at) {
                        // A new line is marked as far as the sheet is used.
                        None => at.row >= rows_used || at.col >= cols_used,
                        Some(was) => match (p.book.cell(*home, was), new) {
                            (None, None) => true,
                            // A formula that only follows its cells is the
                            // same one.
                            (Some(a), Some(b)) => {
                                let set = p.written.contains(&(self.sheet, at));
                                a.value == b.value
                                    && a.style == b.style
                                    && (!set || a.formula == b.formula)
                            }
                            _ => false,
                        },
                    };
                    if !same {
                        self.tinted.push(at);
                    }
                    continue;
                }
                let now = p.book.cell(*home, at);
                let new = self.book.cell(self.sheet, at);
                let same = match (now, new) {
                    (None, None) => true,
                    (Some(a), Some(b)) => {
                        a.value == b.value && a.formula == b.formula && a.style == b.style
                    }
                    _ => false,
                };
                if !same {
                    self.tinted.push(at);
                }
            }
        }
    }

    pub(crate) fn scroll_proposed(
        &mut self,
        pos: Point<Pixels>,
        delta: Point<Pixels>,
        across: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(to) = self.proposed_sheet() {
            self.lend(to, |v| v.scroll_at(pos, delta, across, cx));
        }
        cx.notify();
    }

    /// What waits, in the order of the sheets, and which one is looked at.
    pub fn proposed_cards(&self) -> (&[ProposedCells], usize) {
        match &self.proposed {
            Some(p) => (&p.cards, p.at),
            None => (&[], 0),
        }
    }

    /// Goes to the cells of a proposal. False when it has none.
    pub fn go_to_proposal(&mut self, card: u64, cx: &mut Context<Self>) -> bool {
        let Some(p) = &self.proposed else {
            return false;
        };
        let Some(at) = p.cards.iter().position(|c| c.card == card) else {
            return false;
        };
        let place = p.cards[at].places.first().copied();
        if let Some(p) = &mut self.proposed {
            p.at = at;
            cx.notify();
        }
        let Some((sheet, rect)) = place else {
            self.leave_proposed();
            return false;
        };
        let Some(p) = &self.proposed else {
            return false;
        };
        if p.new.contains(&sheet) {
            self.view_proposed(sheet, cx);
            return true;
        }
        let Some(home) = p.places.iter().position(|s| *s == Some(sheet)) else {
            return false;
        };
        let shifts = p.shifts(sheet).cloned();
        if let Some(p) = &mut self.proposed {
            p.viewing = None;
        }
        self.set_sheet(home, cx);
        let Some(shifts) = shifts else {
            self.select(rect, cx);
            return true;
        };
        let last = CellRef {
            row: rect.bottom,
            col: rect.right,
        };
        let ends = (
            shifts.cell_before(rect.top_left()),
            shifts.cell_before(last),
        );
        // What is new cannot be selected yet, only seen.
        if let (Some(first), Some(last)) = ends {
            self.select(Rect::spanning(first, last), cx);
        }
        if let Some(to) = self.proposed_sheet().filter(|to| *to == sheet) {
            self.lend(to, |v| v.scroll_to(rect.top_left()));
        }
        cx.notify();
        true
    }

    /// Shows a sheet that is only proposed.
    pub(crate) fn view_proposed(&mut self, sheet: usize, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let mut seat = Box::new(self.new_seat());
        seat.go_to(sheet);
        if let Some(p) = &mut self.proposed {
            if p.look == ProposedLook::Before {
                p.look = ProposedLook::Marked;
            }
            p.viewing = Some((sheet, seat));
        }
        cx.notify();
    }

    pub(crate) fn leave_proposed(&mut self) {
        if let Some(p) = &mut self.proposed {
            p.viewing = None;
        }
    }

    /// The proposals whose cells are in view, with the place of these in the
    /// window. One of a sheet that is shown and has no cells of its own, as
    /// one with a chart, is at its corner.
    pub fn proposal_spots(&self) -> Vec<(u64, Bounds<Pixels>)> {
        let Some(p) = self.proposed.as_ref().filter(|p| !p.stale) else {
            return Vec::new();
        };
        let (sheet, layout) = match &p.viewing {
            Some((at, seat)) => (Some(*at), seat.layout()),
            None => (
                p.places.get(self.sheet).copied().flatten(),
                self.layout.as_ref(),
            ),
        };
        let (Some(sheet), Some(l)) = (sheet, layout) else {
            return Vec::new();
        };
        if p.look == ProposedLook::Before {
            return Vec::new();
        }
        if p.viewing.is_none() && p.shifts(sheet).is_some() {
            return p.spots.clone().unwrap_or_default();
        }
        p.spots_on(sheet, l)
    }

    /// What becomes of a sheet of the workbook, when that is a proposal: its
    /// new name, or `None` when it would go.
    pub(crate) fn proposed_fate(&self, sheet: usize) -> Option<Option<String>> {
        let p = self.proposed.as_ref().filter(|p| !p.stale)?;
        if p.look == ProposedLook::Before {
            return None;
        }
        let Some(at) = *p.places.get(sheet)? else {
            return Some(None);
        };
        let new = &p.book.sheet(at)?.name;
        let same = self.book.sheet(sheet).is_some_and(|s| s.name == *new);
        (!same).then(|| Some(new.clone()))
    }

    /// Notes the changed cell the mouse is on.
    pub(crate) fn hover_proposed(&mut self, pos: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.proposed.is_none() {
            return;
        }
        let at = pos.and_then(|pos| match self.hit(pos) {
            Hit::Cell(at) => Some(at).filter(|at| self.tinted.contains(at)),
            _ => None,
        });
        if let Some(p) = self.proposed.as_mut().filter(|p| p.mouse != at) {
            p.mouse = at;
            cx.notify();
        }
    }

    /// What a changed cell has now, while the mouse is on it.
    pub(crate) fn render_before(&self) -> Option<impl IntoElement + use<>> {
        let at = self.proposed.as_ref()?.mouse?;
        if self.menu.is_some() || self.form.is_some() || !self.tinted.contains(&at) {
            return None;
        }
        let b = self.shown_bounds(self.layout.as_ref()?, at)?;
        let now = self.book.edit_text(self.sheet, at);
        let now = match now.trim().is_empty() {
            true => "(empty)".to_owned(),
            false => now,
        };
        let pos = b.bottom_left() + point(px(0.), px(4.));
        Some(crate::validate_form::card(pos, "Now".to_owned(), now))
    }

    /// Tabs of the sheets that are only proposed.
    pub(crate) fn render_proposed_tabs(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let Some(p) = self.proposed.as_ref().filter(|p| !p.stale) else {
            return Vec::new();
        };
        let viewed = p.viewing.as_ref().map(|v| v.0);
        let tab = |i: &usize| {
            let i = *i;
            let name = p.book.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
            div()
                .id(("proposed-tab", i))
                .flex()
                .flex_none()
                .items_center()
                .h_full()
                .px_3()
                .border_b_2()
                .border_color(rgb(theme::PENDING_BORDER))
                .text_color(rgb(theme::PENDING_TEXT))
                .bg(rgb(match viewed == Some(i) {
                    true => theme::SURFACE,
                    false => theme::PENDING_FILL,
                }))
                .cursor_pointer()
                .child(SharedString::from(format!("{name} (proposed)")))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, _, cx| v.view_proposed(i, cx)),
                )
                .into_any_element()
        };
        p.new.iter().map(tab).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_are_followed_through_what_came_and_went() {
        let moves = [SheetMove::Added(2), SheetMove::Added(0)];
        let (places, new) = follow(2, &moves);
        assert_eq!((places, new), (vec![Some(1), Some(2)], vec![0, 3]));
        let moves = [
            SheetMove::Removed(0),
            SheetMove::Moved { from: 1, to: 0 },
            SheetMove::Added(9),
        ];
        let (places, new) = follow(3, &moves);
        assert_eq!((places, new), (vec![None, Some(1), Some(0)], vec![2]));
    }
}
