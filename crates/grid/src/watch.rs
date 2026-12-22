//! The Watch Window: cells that stay in sight wherever one works, with
//! their values as they change.

use ed_model::sheet::CellRef;
use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb};

use crate::book::Book;
use crate::nav::{Rect, cell_name};
use crate::view::{SheetView, theme};

/// Cells watched at once.
const MOST: usize = 100;

#[derive(Default)]
pub(crate) struct Watches {
    pub open: bool,
    cells: Vec<(usize, CellRef)>,
    /// Counts what moves cells: watched cells move along.
    seen: u64,
}

/// A watched cell as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    pub place: String,
    pub value: String,
    pub formula: String,
}

impl Book {
    /// What the Watch Window says of a cell.
    pub fn watched(&self, sheet: usize, at: CellRef) -> Option<Watched> {
        let s = self.sheet(sheet)?;
        let name = self.name_of(sheet, Rect::cell(at));
        let name = name.map(|n| format!(" ({n})")).unwrap_or_default();
        let formula = s.cells.get(&at).and_then(|c| c.formula.as_ref());
        Some(Watched {
            place: format!("{} {}{name}", s.name, cell_name(at)),
            value: self.shown(sheet, at).text.unwrap_or_default(),
            formula: formula.map(|f| format!("={f}")).unwrap_or_default(),
        })
    }
}

impl SheetView {
    pub fn shows_watches(&self) -> bool {
        self.watches.open
    }

    /// Opens the window with the selected cells in it, or closes it.
    pub fn toggle_watches(&mut self, cx: &mut Context<Self>) {
        self.watches.open = !self.watches.open;
        if self.watches.open && self.watches.cells.is_empty() {
            self.watch_selection(cx);
        }
        cx.notify();
    }

    /// Watches the selected cells that have something in them.
    pub fn watch_selection(&mut self, cx: &mut Context<Self>) {
        let r = self.rect();
        let cells = self.book.cells_in(self.sheet, r);
        let filled = cells.filter(|(_, c)| crate::nav::has_content(c));
        let mut new: Vec<_> = filled.take(MOST).map(|(at, _)| (self.sheet, *at)).collect();
        if new.is_empty() {
            new.push((self.sheet, self.sel.active));
        }
        for cell in new {
            if !self.watches.cells.contains(&cell) && self.watches.cells.len() < MOST {
                self.watches.cells.push(cell);
            }
        }
        self.watches.open = true;
        cx.notify();
    }

    /// Drops the watches of sheets that are gone.
    fn live_watches(&mut self) {
        let version = self.book.structure_version();
        if self.watches.seen != version {
            self.watches.seen = version;
            let count = self.book.sheet_count();
            self.watches.cells.retain(|c| c.0 < count);
        }
    }

    pub(crate) fn render_watches(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.watches.open {
            return None;
        }
        self.live_watches();
        let cell = |text: SharedString, width: f32| {
            div()
                .w(px(width))
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(text)
        };
        let lines = self.watches.cells.iter().enumerate();
        let lines = lines.filter_map(|(i, &(sheet, at))| {
            let w = self.book.watched(sheet, at)?;
            Some(
                div()
                    .id(("watch", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(24.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::HEADER_ACTIVE)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.go_to(sheet, Rect::cell(at), cx);
                    }))
                    .child(cell(w.place.into(), 130.))
                    .child(cell(w.value.into(), 90.).font_weight(FontWeight::SEMIBOLD))
                    .child(cell(w.formula.into(), 150.).text_color(rgb(theme::MUTED)))
                    .child(
                        div()
                            .id(("unwatch", i))
                            .px_1()
                            .text_color(rgb(theme::MUTED))
                            .hover(|s| s.text_color(rgb(theme::ERROR)))
                            .child("✕")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                if i < v.watches.cells.len() {
                                    v.watches.cells.remove(i);
                                }
                                cx.notify();
                            })),
                    ),
            )
        });
        let lines: Vec<_> = lines.collect();
        let link = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .px_1()
                .text_color(rgb(theme::EXCEL))
                .cursor_pointer()
                .hover(|s| s.opacity(0.7))
                .child(name)
        };
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(28.))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Watch Window"),
            )
            .child(
                link("watch-add", "Add selected cells")
                    .on_click(cx.listener(|v, _, _, cx| v.watch_selection(cx))),
            )
            .child(
                link("watch-close", "✕").on_click(cx.listener(|v, _, _, cx| v.toggle_watches(cx))),
            );
        Some(
            div()
                .id("watch-window")
                .absolute()
                .right(px(24.))
                .bottom(px(48.))
                .w(px(430.))
                .occlude()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::SURFACE))
                .shadow_lg()
                .text_size(px(12.))
                .child(head)
                .child(
                    div()
                        .id("watch-list")
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .children(lines),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watched_cell_shows_its_value_as_the_sheet_does() {
        let mut b = Book::new();
        let at = |row, col| CellRef { row, col };
        b.enter(0, at(0, 0), "0.25").unwrap();
        b.enter(0, at(0, 1), "=A1*2").unwrap();
        b.define_name("Double", 0, Rect::cell(at(0, 1))).unwrap();
        b.format_range(0, Rect::cell(at(0, 1)), "Percent", |s| {
            s.number_format = "0%".into();
        })
        .unwrap();
        let w = b.watched(0, at(0, 1)).unwrap();
        assert_eq!(
            (w.place.as_str(), w.value.as_str(), w.formula.as_str()),
            ("Sheet1 B1 (Double)", "50%", "=A1*2")
        );
        assert_eq!(b.watched(3, at(0, 0)), None);
    }
}
