//! What is proposed and not accepted yet, on the sheet.
//!
//! The workbook never has any of it. A second book has the proposals in it,
//! calculated, and the cells of a frame are drawn from that one, while every
//! command, saving, printing, copying and searching go on with the workbook.
//! What is edited beside the proposals is done in the second book as well;
//! an edit of something proposed makes it stale, and the workbook itself
//! shows until there is a new one.

use gpui::{
    Bounds, Context, IntoElement, MouseButton, ParentElement, Pixels, Point, SharedString, Styled,
    Window, div, point, prelude::*, px, rgb,
};

use ed_model::sheet::CellRef;
use ed_model::sheet_ops::SheetTarget;
use ed_model::suggest::Inspect;

use crate::book::{Book, SheetMove};
use crate::nav::Rect;
use crate::paint::{Draw, Layout, RowHeights};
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

/// A book with the proposals accepted in it.
pub struct Waiting {
    pub book: Book,
    pub cards: Vec<ProposedCells>,
    /// Sheets of it whose cells stand elsewhere than now: these show as they
    /// are until the change is accepted.
    pub moved: Vec<usize>,
}

pub(crate) struct Proposals {
    /// While a frame is drawn, the workbook itself.
    book: Book,
    heights: RowHeights,
    cards: Vec<ProposedCells>,
    moved: Vec<usize>,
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

    /// Whether an operation meets a cell that is proposed.
    fn meets(&self, targets: &[SheetTarget]) -> bool {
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

impl SheetView {
    /// Shows these proposals instead of those before; `None` ends it.
    /// `waiting` was made from the workbook as it is now.
    pub fn set_proposals(&mut self, waiting: Option<Waiting>, cx: &mut Context<Self>) {
        let before = self.proposed.take();
        self.tinted.clear();
        self.book.keep_ops(waiting.is_some());
        if let Some(Waiting { book, cards, moved }) = waiting {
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
            self.proposed = Some(Box::new(Proposals {
                at,
                seen: self.book.version(),
                book,
                heights: RowHeights::default(),
                cards,
                moved,
                places,
                new,
                viewing,
                look,
                stale: false,
                mouse: None,
            }));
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
        // While a cell is written the editor has to be on its own sheet.
        let written = self.edit.is_some() && at != self.sheet;
        (!p.moved.contains(&at) && !written).then_some(at)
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
        let Some(to) = self.proposed_sheet() else {
            return self.grid_frame(bounds, window);
        };
        let viewing = self.is_viewing_proposed();
        let draws = self.lend(to, |v| v.grid_frame(bounds, window));
        if !viewing {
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
        self.proposed = Some(p);
        r
    }

    /// Notes which cells in view are not as in the workbook.
    pub(crate) fn find_tinted(&mut self, l: &Layout) {
        self.tinted.clear();
        let Some((p, home)) = &self.lent else { return };
        if p.look != ProposedLook::Marked || p.viewing.is_some() {
            return;
        }
        for (row, ..) in &l.rows {
            for (col, ..) in &l.cols {
                let at = CellRef {
                    row: *row,
                    col: *col,
                };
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
        if let Some(p) = &mut self.proposed {
            p.viewing = None;
        }
        self.set_sheet(home, cx);
        self.select(rect, cx);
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
        let clip = l.cells_clip();
        let spot = |c: &ProposedCells| {
            let here = c.places.iter().filter(|p| p.0 == sheet);
            let bounds = here.filter_map(|p| Some(l.rect_bounds(p.1)?.intersect(&clip)));
            let bounds = bounds.filter(|b| b.size.width > px(1.) && b.size.height > px(1.));
            Some((c.card, bounds.reduce(|a, b| a.union(&b))?))
        };
        p.cards.iter().filter_map(spot).collect()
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
