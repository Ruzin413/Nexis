//! Other ways to show the text than as sheets of paper: as wide as the
//! window, without headers and margins, or as screens to read.

use ed_model::doc::{Columns, Doc, PageBorders, PageSetup, Section, SectionStart, Twips};
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::pages::Part;
use super::para::Pages;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageView {
    /// Sheets of paper, as printed.
    #[default]
    Print,
    /// One page without end, as wide as the window.
    Web,
    /// The lines as printed, without paper, headers and notes.
    Draft,
    /// Screens with columns, only to read.
    Read,
    /// Headings and text as far in as their level: see `view_outline`.
    Outline,
}

/// How the text is shown and the room there is for it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Showing {
    pub kind: PageView,
    /// Width of the window in pixels of the page.
    pub width: f32,
    /// Pages the document had as paper.
    pub sheets: usize,
    /// See [`DocEditor::set_further_part`].
    pub further: bool,
}

/// Pixels between the text and the edges of the window.
const EDGE: f32 = 32.0;
const READ_EDGE: f32 = 48.0;
/// A column to read is at least so wide, and at most half as wide again.
const READ_COLUMN: f32 = 440.0;

fn to_twips(px: f32) -> Twips {
    (px * 15.0) as Twips
}

/// The paper that fills a window of `width` and `height`, with as many
/// columns as are easy to read.
fn screen(width: f32, height: f32) -> PageSetup {
    let (width, height) = (width.clamp(200.0, 10_000.0), height.clamp(200.0, 10_000.0));
    let room = width - 2.0 * READ_EDGE;
    let count = ((room / READ_COLUMN) as u8).clamp(1, 2);
    let most = f32::from(count) * READ_COLUMN * 1.5;
    let side = to_twips(READ_EDGE + (room - most).max(0.0) / 2.0);
    let edge = to_twips(READ_EDGE.min(height / 8.0));
    PageSetup {
        width: to_twips(width),
        height: to_twips(height),
        top: edge,
        bottom: edge,
        left: side,
        right: side,
        columns: Columns::equal(count, to_twips(READ_EDGE)),
        start: SectionStart::NextPage,
        borders: PageBorders::default(),
        ..PageSetup::a4()
    }
}

/// The width of the text on the widest paper of the document.
fn printed_width(doc: &Doc) -> f32 {
    let setups = doc.sections().into_iter().filter_map(|s| {
        let p = doc.section_page(s)?;
        let first = p.columns.layout(p.text_width()).first().map(|c| c.width);
        Some(first.unwrap_or(p.text_width()) as f32 / 15.0)
    });
    setups.fold(96.0, f32::max)
}

impl<S: Shaper> Core<S> {
    /// Whether the text is on sheets of paper.
    pub(crate) fn on_paper(&self) -> bool {
        self.view.kind == PageView::Print
    }

    /// The one part of a document that is not shown as paper.
    pub(crate) fn view_part(&mut self) -> Option<Part> {
        let width = self.view.width.max(200.0);
        let (left, column, width) = match self.view.kind {
            PageView::Print => return None,
            PageView::Web | PageView::Outline => (EDGE, width - 2.0 * EDGE, width),
            PageView::Draft => {
                let column = printed_width(&self.doc);
                (EDGE, column, width.max(column + 2.0 * EDGE))
            }
            PageView::Read => {
                let paper = screen(width, self.view_height);
                let wide = paper.width as f32 / 15.0;
                let none = [[None; 3]; 2];
                let mut part = self.read_part(Section::Last, &paper, usize::MAX, none, false, wide);
                for p in [&mut part.sheet.pages, &mut part.paper] {
                    (p.gap, p.start) = (0.0, 0.0);
                }
                return Some(part);
            }
        };
        let mut part = Part::endless(left, column);
        part.sheet.width = width;
        for p in [&mut part.sheet.pages, &mut part.paper] {
            *p = Pages {
                top: f64::from(EDGE) / 2.0,
                bottom: f64::from(EDGE),
                ..Pages::ENDLESS
            };
        }
        Some(part)
    }

    /// Shows paper from now on, for what is only there.
    pub(crate) fn show_on_paper(&mut self) {
        if !self.on_paper() {
            let kind = std::mem::take(&mut self.view.kind);
            self.view_changed(kind);
        }
    }

    /// Lays out everything in another way after `kind` began or ended.
    fn view_changed(&mut self, kind: PageView) {
        if kind == PageView::Outline {
            self.in_body(|c| c.lay_out_folded());
        }
        self.set_page();
    }

    /// Runs `f` with the text on paper.
    pub(crate) fn on_sheets<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        if self.on_paper() {
            return f(self);
        }
        let kind = std::mem::take(&mut self.view.kind);
        self.view_changed(kind);
        let r = f(self);
        self.view.kind = kind;
        self.view_changed(kind);
        r
    }
}

impl<S: Shaper> DocEditor<S> {
    pub fn page_view(&self) -> PageView {
        self.core.view.kind
    }

    /// Shows the document in another way; what is at the top stays there.
    pub fn set_page_view(&mut self, kind: PageView) {
        if self.core.view.kind == kind {
            return;
        }
        self.close_header();
        self.end_trial();
        self.core.sync();
        if self.core.on_paper() {
            self.core.view.sheets = self.core.pages_total();
        }
        let outline = self.core.in_outline() || kind == PageView::Outline;
        self.core.view.kind = kind;
        self.core.scroll_off = 0.0;
        if outline {
            self.outline_changed();
        }
        self.core.set_page();
        self.core.place_endnotes(false);
        // At the top with the space above the text.
        let top = self.core.scroll_item == 0;
        self.core.scroll_by(if top { -500.0 } else { -8.0 });
    }

    /// Tells how wide the window is, in pixels of the page. Only some ways
    /// to show the text go by that.
    pub fn set_view_width(&mut self, width: f32) {
        let old = std::mem::replace(&mut self.core.view.width, width);
        let goes_by_it = matches!(
            self.core.view.kind,
            PageView::Web | PageView::Outline | PageView::Read
        );
        if goes_by_it && (old - width).abs() > 0.5 {
            self.core.set_page();
        }
    }

    /// Goes to the next screen or the one before.
    pub fn turn_page(&mut self, forward: bool) {
        self.core.settle();
        let c = &self.core;
        let top = c.view_top();
        // Halfway down a screen is still on it.
        let now = c.page_of(top + 1.0);
        let next = match forward {
            true => (now + 1).min(c.pages_total() - 1),
            false if top > c.page_top(now) + 1.0 => now,
            false => now.saturating_sub(1),
        };
        self.core.scroll_by(self.core.page_top(next) - top);
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{PAGE_BREAK, Pos};

    use super::super::columns_tests::text;
    use super::*;

    #[test]
    fn web_is_as_wide_as_the_window_and_draft_as_the_paper() {
        let mut e = text(300);
        e.set_viewport(600.0);
        e.lay_out_all();
        let pages = e.page_info().1;
        assert!(pages > 3);
        e.set_view_width(1200.0);
        e.set_page_view(PageView::Web);
        assert_eq!(e.page_width(), 1200.0);
        assert_eq!(e.core.sheet(0).column, 1200.0 - 64.0);
        e.set_view_width(700.0);
        assert_eq!(e.core.sheet(0).column, 700.0 - 64.0);
        // As many pages as printed, also while they are not shown.
        assert_eq!(e.page_info().1, pages);
        e.lay_out_all();
        let last = e.core.items.len() - 1;
        let end = e.core.item_top(last) + e.core.heights.get(last);
        assert!((e.content_height() - end - 32.0).abs() < 0.01);
        e.set_page_view(PageView::Draft);
        // A4 with margins of an inch.
        assert!((e.core.sheet(0).column - 9026.0 / 15.0).abs() < 0.1);
        e.set_page_view(PageView::Print);
        e.lay_out_all();
        assert_eq!(e.page_info().1, pages);
    }

    #[test]
    fn a_page_break_does_not_move_the_text_without_pages() {
        let mut e = text(4);
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[1], 0), Pos::new(b[1], 0));
        e.insert_text(&PAGE_BREAK.to_string(), "Typing");
        e.set_view_width(900.0);
        e.set_page_view(PageView::Web);
        e.lay_out_all();
        // The break leaves a line of its own, and what follows is below: three
        // lines, and the space after each of the two paragraphs.
        let first = e.core.heights.get(0);
        let line = f64::from(e.core.layouts[&b[0]].lines[0].height);
        let down = e.core.item_top(2) - e.core.item_top(0);
        assert!((down - 2.0 * first - line).abs() < 0.5, "{down}");
    }

    #[test]
    fn reading_goes_from_screen_to_screen_and_changes_nothing() {
        let mut e = text(400);
        e.set_viewport(700.0);
        e.set_view_width(1300.0);
        e.set_page_view(PageView::Read);
        e.lay_out_all();
        // Two columns, and one in a narrow window.
        assert_eq!(e.core.parts[0].lanes.len(), 2);
        assert_eq!(e.scroll_offset(), 0.0);
        e.turn_page(true);
        assert!((e.scroll_offset() - 700.0).abs() < 1.0);
        e.turn_page(true);
        e.turn_page(false);
        assert!((e.scroll_offset() - 700.0).abs() < 1.0);
        let before = e.changes();
        e.insert_text("x", "Typing");
        assert_eq!(e.changes(), before);
        assert!(!e.can_edit());
        e.set_view_width(600.0);
        assert_eq!(e.core.parts[0].lanes.len(), 1);
        e.set_page_view(PageView::Print);
        e.insert_text("x", "Typing");
        assert_eq!(e.changes(), before + 1);
    }

    #[test]
    fn contents_show_the_pages_of_the_paper_in_every_view() {
        let mut e = text(300);
        e.lay_out_all();
        let paper = e.core.page_labels();
        e.set_view_width(1000.0);
        e.set_page_view(PageView::Web);
        assert_eq!(e.core.page_labels(), paper);
        assert_eq!(e.page_view(), PageView::Web);
    }
}
