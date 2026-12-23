//! The theme of the workbook: another one, colors, fonts or effects, and how
//! they look before one is chosen.

use std::sync::Arc;

use ed_model::doc;
use ed_model::sheet_ops::SheetOp;
use ed_render::Color;
use gpui::Context;

use crate::book::{Book, BookError};
use crate::view::SheetView;

impl Book {
    /// Gives the workbook another theme, as one step to undo. What cells
    /// have from the old one changes with it.
    pub fn set_design(&mut self, label: &str, design: doc::Theme) -> Result<(), BookError> {
        self.try_design(None);
        if *self.workbook().design() == design {
            return Ok(());
        }
        let new = Box::new(self.workbook().designed(design));
        Ok(self.apply(label, &[SheetOp::SetDesign(new)])?)
    }

    /// The colors of the theme for charts.
    pub fn chart_theme(&self) -> ed_chart::Theme {
        let c = self.object_theme().colors.map(|c| Color((c << 8) | 0xFF));
        ed_chart::Theme {
            dark1: c[0],
            light1: c[1],
            dark2: c[2],
            light2: c[3],
            accents: [c[4], c[5], c[6], c[7], c[8], c[9]],
            link: c[10],
            followed_link: c[11],
        }
    }
}

impl SheetView {
    /// Another theme, made from the one that is there.
    pub fn set_design(
        &mut self,
        label: &str,
        change: impl FnOnce(&doc::Theme) -> doc::Theme,
        cx: &mut Context<Self>,
    ) {
        if !self.finish_edit(cx) {
            return;
        }
        self.book.try_design(None);
        let new = change(&self.book.workbook().design());
        if let Err(e) = self.book.set_design(label, new) {
            self.say(&crate::view::short_message(&e), cx);
        }
        self.follow_design();
        self.after_book_change(cx);
    }

    /// Shows the workbook in another theme without changing it; `None` ends
    /// that.
    pub fn try_design(
        &mut self,
        change: Option<impl FnOnce(&doc::Theme) -> doc::Theme>,
        cx: &mut Context<Self>,
    ) {
        self.book.try_design(None);
        if let Some(change) = change {
            let new = change(&self.book.workbook().design());
            self.book.try_design(Some(new));
        }
        self.follow_design();
        self.heights = Default::default();
        cx.notify();
    }

    /// Forgets what was drawn in another theme.
    pub(crate) fn follow_design(&mut self) {
        let now = self.book.workbook().design.clone();
        let same = match (&now, &self.paged.design) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            self.paged.design = now;
            self.drawings.charts.clear();
            self.drawings.objects.forget();
            self.forget_headers();
        }
    }
}
