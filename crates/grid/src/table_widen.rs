//! Columns that grow so that numbers in a newly chosen format are not `####`.

use std::collections::{BTreeMap, HashMap};

use ed_model::sheet::Turn;
use gpui::Context;

use crate::book::BookError;
use crate::fonts;
use crate::format::Align;
use crate::nav::Rect;
use crate::paint::PAD;
use crate::view::SheetView;

/// More cells than these are not measured.
const MOST_CELLS: usize = 20_000;

impl SheetView {
    /// Changes how the numbers of the selection are written, and widens the
    /// columns that would show `####`: one undo step.
    pub(crate) fn formatting_numbers(
        &mut self,
        label: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut crate::book::Book, usize, &[Rect]) -> Result<(), BookError>,
    ) {
        let ranges = self.rects();
        let mut before = None;
        self.formatting(cx, |book, sheet, _| {
            before = Some(book.steps());
            f(book, sheet, &ranges)
        });
        if let Some(before) = before {
            self.widen(&ranges, before, label, cx);
        }
    }

    /// Widens the columns of `ranges` whose numbers do not fit, as part of
    /// what was done since there were `before` steps to undo.
    pub(crate) fn widen(
        &mut self,
        ranges: &[Rect],
        before: usize,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        if self.book.steps() <= before {
            return;
        }
        let wide = self.columns_too_narrow(ranges, cx);
        if wide.is_empty() {
            return;
        }
        for (col, px) in wide {
            // A protected sheet keeps its widths.
            let width = Some(fonts::width(px, self.digit()).min(255.0));
            if self.book.set_col_width(self.sheet, col, width).is_err() {
                break;
            }
        }
        self.book.join_steps(before, label);
        self.after_book_change(cx);
    }

    fn columns_too_narrow(&self, ranges: &[Rect], cx: &gpui::App) -> BTreeMap<u32, f32> {
        let system = cx.text_system();
        let mut widths = HashMap::new();
        let mut wide = BTreeMap::new();
        let cells = ranges
            .iter()
            .flat_map(|r| self.book.cells_in(self.sheet, *r).map(|(at, _)| *at));
        for at in cells.take(MOST_CELLS) {
            let shown = self.book.shown(self.sheet, at);
            let Some(text) = shown.text.filter(|_| shown.general.is_none()) else {
                continue;
            };
            let style = self.book.cell_style(self.sheet, at);
            let level = style.turn == Turn::Level && !style.shrink;
            if shown.align != Align::Right || !level || self.book.merge_at(self.sheet, at).is_some()
            {
                continue;
            }
            let (font, size) = self.font_in(system, style).parts();
            let id = system.resolve_font(&font);
            let text = text.chars().map(|c| {
                *widths
                    .entry((id, size.to_bits(), c))
                    .or_insert_with(|| f32::from(system.layout_width(id, gpui::px(size), c)))
            });
            let gap = shown.gap.map_or(0.0, |_| size / 3.0);
            let indent = crate::paint::indent_px(style);
            let need = text.sum::<f32>() + gap + indent + 2.0 * PAD + 2.0;
            let has = wide.get(&at.col).copied().unwrap_or(self.col_px(at.col));
            if need > has {
                wide.insert(at.col, need);
            }
        }
        wide
    }
}
