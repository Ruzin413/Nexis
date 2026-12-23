//! Headers and footers typed on the page, in the Page Layout view.

use std::sync::Arc;

use ed_model::sheet::header::{PicturePlace, Section, join, split};
use ed_model::sheet::{HeaderFooter, HeaderPicture, HeaderTexts, PageSetup, SheetViewKind};
use ed_model::sheet_ops::Axis;
use gpui::{
    Anchor, Bounds, Context, Entity, Focusable, IntoElement, MouseDownEvent, Pixels, Subscription,
    Window, anchored, deferred, div, point, prelude::*, px,
};

pub use ed_model::sheet::header::Pages as HeaderPages;

use crate::field::{Field, FieldEvent};
use crate::page_layout::{coded, readable};
use crate::view::{SheetView, short_message};

/// Whole headers to choose from: left, center and right.
pub const HEADER_PRESETS: [(&str, [&str; 3]); 8] = [
    ("Nothing", ["", "", ""]),
    ("Page 1", ["", "Page &P", ""]),
    ("Page 1 of 9", ["", "Page &P of &N", ""]),
    ("Name of the sheet", ["", "&A", ""]),
    ("Name of the file", ["", "&F", ""]),
    ("Folder and file", ["", "&Z&F", ""]),
    ("Sheet, and page at the right", ["&A", "", "Page &P"]),
    ("Date, file and page", ["&D", "&F", "Page &P"]),
];

/// Smallest box to type in, in pixels of the screen.
const LEAST: (f32, f32) = (150.0, 24.0);
/// Most of a picture in a header, in points.
const PICTURE: f64 = 54.0;

/// A part of a header or footer that is being typed.
pub(crate) struct Typing {
    /// The page it is typed on, down and across.
    at: (usize, usize),
    footer: bool,
    section: usize,
    which: HeaderPages,
    field: Entity<Field>,
    was: String,
    _events: Subscription,
}

/// What the ribbon shows while a header is typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderTyping {
    pub footer: bool,
    pub which: HeaderPages,
    pub first_page: bool,
    pub even_and_odd: bool,
    pub scales: bool,
    pub aligned: bool,
}

/// What of the headers can be turned on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderOption {
    FirstPage,
    EvenAndOdd,
    ScaleWithSheet,
    AlignWithMargins,
}

fn texts(h: &HeaderFooter, which: HeaderPages) -> HeaderTexts {
    let texts = match which {
        HeaderPages::Odd => Some(&h.odd),
        HeaderPages::Even => h.even.as_ref(),
        HeaderPages::First => h.first.as_ref(),
    };
    texts.cloned().unwrap_or_default()
}

fn texts_mut(h: &mut HeaderFooter, which: HeaderPages) -> &mut HeaderTexts {
    match which {
        HeaderPages::Odd => &mut h.odd,
        HeaderPages::Even => h.even.get_or_insert_default(),
        HeaderPages::First => h.first.get_or_insert_default(),
    }
}

fn part(t: &HeaderTexts, footer: bool) -> &str {
    if footer { &t.footer } else { &t.header }
}

fn part_mut(t: &mut HeaderTexts, footer: bool) -> &mut String {
    if footer { &mut t.footer } else { &mut t.header }
}

/// The boxes of a header or footer on the paper, in pixels at 100%: left,
/// top, width and height.
pub(crate) fn boxes(page: &PageSetup, footer: bool) -> [(f32, f32, f32, f32); 3] {
    let (w, h) = page.page_size();
    let (w, h) = (w * 96.0 / 72.0, h * 96.0 / 72.0);
    let m = &page.margins;
    let (left, right) = match page.header.align_with_margins {
        true => (m.left, m.right),
        false => (0.7, 0.7),
    };
    let wide = ((w - (left + right) * 96.0) / 3.0).max(1.0);
    let (top, bottom) = match footer {
        false => (m.header * 96.0, m.top * 96.0),
        true => (h - m.bottom * 96.0, h - m.footer * 96.0),
    };
    // Cells that reach into the margin leave a line at least.
    let least = f64::from(LEAST.1);
    let (top, bottom) = match footer {
        false => (top, bottom.max(top + least)),
        true => (top.min(bottom - least), bottom),
    };
    [0.0, 1.0, 2.0].map(|i| {
        let x = left * 96.0 + i * wide;
        (x as f32, top as f32, wide as f32, (bottom - top) as f32)
    })
}

/// The section of a header or footer at a point of the paper.
fn section_at(page: &PageSetup, (x, y): (f32, f32)) -> Option<(bool, usize)> {
    let (_, h) = page.page_size();
    let h = (h * 96.0 / 72.0) as f32;
    let m = &page.margins;
    let footer = match y {
        y if y < (m.top * 96.0) as f32 => false,
        y if y > h - (m.bottom * 96.0) as f32 => true,
        _ => return None,
    };
    let boxes = boxes(page, footer);
    let i = boxes.iter().position(|b| x < b.0 + b.2);
    Some((footer, i.unwrap_or(2)))
}

impl SheetView {
    /// What headers say about the file.
    pub fn set_page_about(&mut self, about: crate::pages_draw::PageAbout, cx: &mut Context<Self>) {
        if self.paged.paper.about != about {
            self.paged.paper.about = about;
            self.forget_headers();
            cx.notify();
        }
    }

    /// Which header a page has: those of the first page and of even ones may
    /// differ.
    fn pages_of(&self, at: (usize, usize)) -> HeaderPages {
        let Some(page) = self.page_setup() else {
            return HeaderPages::Odd;
        };
        let index = self.paper_index(at).unwrap_or(0);
        let number = page.first_page.map_or(1, i64::from) + index as i64;
        page.header.on_page(index, number).1
    }

    /// Goes on typing in a part of the header or footer of a page.
    pub(crate) fn type_header(
        &mut self,
        at: (usize, usize),
        footer: bool,
        section: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.page_setup() else {
            return;
        };
        let which = self.pages_of(at);
        let texts = texts(&page.header, which);
        let was = split(part(&texts, footer))[section.min(2)].clone();
        let field = cx.new(|cx| Field::with_lines(&readable(&was), "", cx));
        let events = cx.subscribe(&field, |view, _, e: &FieldEvent, cx| match e {
            FieldEvent::Escape => {
                view.paged.paper.typing = None;
                view.focus_next = Some(view.focus.clone());
                cx.notify();
            }
            FieldEvent::Tab { back } => view.next_header(*back, cx),
            _ => cx.notify(),
        });
        field.update(cx, |f, cx| f.move_to_end(cx));
        self.focus_next = Some(field.focus_handle(cx));
        self.paged.paper.typing = Some(Typing {
            at,
            footer,
            section: section.min(2),
            which,
            field,
            was,
            _events: events,
        });
        cx.notify();
    }

    /// From one part to the next; after the last one the footer follows.
    fn next_header(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(t) = &self.paged.paper.typing else {
            return;
        };
        let (at, footer) = (t.at, t.footer);
        let i = usize::from(footer) * 3 + t.section;
        let next = if back { (i + 5) % 6 } else { (i + 1) % 6 };
        if self.finish_header(cx) {
            self.show_header(at, next >= 3);
            self.type_header(at, next >= 3, next % 3, cx);
        }
    }

    /// Scrolls to the header or footer of a page.
    fn show_header(&mut self, at: (usize, usize), footer: bool) {
        self.show_on_paper(Axis::Rows, at.0, footer);
        self.show_on_paper(Axis::Cols, at.1, false);
    }

    /// Enters what was typed into a header. `false` when it is too long.
    pub(crate) fn finish_header(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.paged.paper.typing.take() else {
            return true;
        };
        let text = coded(t.field.read(cx).text());
        self.focus_next = Some(self.focus.clone());
        cx.notify();
        if text == t.was {
            return true;
        }
        let Some(page) = self.page_setup() else {
            return true;
        };
        let mut new = texts(&page.header, t.which);
        let mut parts = split(part(&new, t.footer));
        parts[t.section] = text;
        *part_mut(&mut new, t.footer) = join(&parts);
        if !new.fits() {
            self.message = Some("A header or footer takes 255 letters. Make it shorter".into());
            self.focus_next = Some(t.field.focus_handle(cx));
            self.paged.paper.typing = Some(t);
            return false;
        }
        self.set_headers(cx, |h| *texts_mut(h, t.which) = new);
        true
    }

    fn set_headers(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut HeaderFooter)) {
        let label = "Header and footer";
        let set = self
            .book
            .set_page_setup(self.sheet, label, |p| change(&mut p.header));
        self.message = set.err().map(|e| short_message(&e));
        self.after_book_change(cx);
    }

    /// Opens the header of the page with the active cell, in the Page Layout
    /// view.
    pub fn open_page_header(&mut self, footer: bool, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        if !self.on_paper() {
            self.set_page_view(SheetViewKind::PageLayout, cx);
        }
        if !self.on_paper() {
            return self.open_header_footer(cx);
        }
        let at = self.page_with(self.sel.active);
        self.show_header(at, footer);
        self.type_header(at, footer, 1, cx);
    }

    /// The other end of the page whose header is typed.
    pub fn go_to_header(&mut self, footer: bool, cx: &mut Context<Self>) {
        let Some(t) = &self.paged.paper.typing else {
            return self.open_page_header(footer, cx);
        };
        let (at, section) = (t.at, t.section);
        if self.finish_header(cx) {
            self.show_header(at, footer);
            self.type_header(at, footer, section, cx);
        }
    }

    pub fn close_header(&mut self, cx: &mut Context<Self>) {
        self.finish_header(cx);
    }

    pub fn header_typing(&self) -> Option<HeaderTyping> {
        let t = self.paged.paper.typing.as_ref()?;
        let h = &self.page_setup()?.header;
        Some(HeaderTyping {
            footer: t.footer,
            which: t.which,
            first_page: h.first.is_some(),
            even_and_odd: h.even.is_some(),
            scales: h.scale_with_sheet,
            aligned: h.align_with_margins,
        })
    }

    /// Puts a field such as `&P` where the caret is.
    pub fn put_into_header(&mut self, code: &str, cx: &mut Context<Self>) {
        if self.paged.paper.typing.is_none() {
            self.open_page_header(false, cx);
        }
        let Some(t) = &self.paged.paper.typing else {
            return;
        };
        t.field.update(cx, |f, cx| f.insert(&readable(code), cx));
        self.focus_next = Some(t.field.focus_handle(cx));
        cx.notify();
    }

    /// A whole header, or footer, of [`HEADER_PRESETS`].
    pub fn set_header_preset(&mut self, preset: usize, cx: &mut Context<Self>) {
        let (Some((_, parts)), Some(t)) =
            (HEADER_PRESETS.get(preset), self.paged.paper.typing.take())
        else {
            return;
        };
        let text = join(&parts.map(str::to_owned));
        self.set_headers(cx, |h| {
            *part_mut(texts_mut(h, t.which), t.footer) = text;
        });
        self.type_header(t.at, t.footer, t.section, cx);
    }

    pub fn set_header_option(&mut self, what: HeaderOption, on: bool, cx: &mut Context<Self>) {
        let again = self.paged.paper.typing.as_ref();
        let again = again.map(|t| (t.at, t.footer, t.section));
        if !self.finish_header(cx) {
            return;
        }
        self.set_headers(cx, |h| match what {
            HeaderOption::FirstPage => h.first = on.then(HeaderTexts::default),
            // Even pages go on with what they had.
            HeaderOption::EvenAndOdd => h.even = on.then(|| h.odd.clone()),
            HeaderOption::ScaleWithSheet => h.scale_with_sheet = on,
            HeaderOption::AlignWithMargins => h.align_with_margins = on,
        });
        if let Some((at, footer, section)) = again {
            self.type_header(at, footer, section, cx);
        }
    }

    /// Puts a picture where the caret is; `size` is in points. Each part has
    /// one at most.
    pub fn put_header_picture(
        &mut self,
        data: Arc<[u8]>,
        size: (f64, f64),
        cx: &mut Context<Self>,
    ) {
        let Some(t) = &self.paged.paper.typing else {
            return;
        };
        let place = PicturePlace {
            pages: t.which,
            footer: t.footer,
            section: Section::ALL[t.section],
        };
        let shrink = (PICTURE / size.1.max(1.0)).min(1.0);
        let has = t.field.read(cx).text().contains("[Picture]");
        if !has {
            t.field.update(cx, |f, cx| f.insert("[Picture]", cx));
        }
        let (at, footer, section) = (t.at, t.footer, t.section);
        let picture = HeaderPicture {
            name: "Picture".into(),
            data,
            width: size.0 * shrink,
            height: size.1 * shrink,
        };
        if self.finish_header(cx) {
            self.set_headers(cx, |h| {
                h.pictures.insert(place, picture);
            });
            self.type_header(at, footer, section, cx);
        }
    }

    /// A press on the margins of a page: opens the header or footer there.
    pub(crate) fn press_paper(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let spot = self
            .paper_at(e.position)
            .and_then(|(bands, at)| Some((bands, section_at(self.page_setup()?, at)?)));
        let Some((bands, (footer, section))) = spot else {
            return !self.finish_header(cx);
        };
        let Some(at) = self.pages_at(bands) else {
            return false;
        };
        // Also ends another header that is open.
        if self.finish_edit(cx) {
            self.type_header(at, footer, section, cx);
        }
        true
    }

    /// Where the box is that is typed in.
    fn header_box(&self) -> Option<Bounds<Pixels>> {
        let t = self.paged.paper.typing.as_ref()?;
        let place = boxes(self.page_setup()?, t.footer)[t.section];
        self.on_paper_of(t.at.0, t.at.1, place)
    }

    pub(crate) fn render_header(&self, _: &Window) -> Option<impl IntoElement + use<>> {
        let t = self.paged.paper.typing.as_ref()?;
        let b = self.header_box()?;
        let zoom = self.own_zoom();
        let (_, points) = self.book.default_font();
        let size = (points as f32 * 96.0 / 72.0 * zoom).clamp(10.0, 48.0);
        let wide = b.size.width.max(px(LEAST.0));
        let field = div()
            .w(wide)
            .min_h(b.size.height.max(px(LEAST.1)))
            .occlude()
            .text_size(px(size))
            .line_height(px((size * 1.25).round()))
            .child(t.field.clone());
        // Longer texts grow into the page, a footer up and a header down.
        let (corner, at) = match t.footer {
            true => (Anchor::BottomLeft, b.bottom_left()),
            false => (Anchor::TopLeft, b.origin),
        };
        let at = at - point((wide - b.size.width) / 2.0, px(0.));
        let field = anchored().anchor(corner).position(at).child(field);
        Some(deferred(field))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed_model::sheet::Paper;

    fn page() -> PageSetup {
        PageSetup {
            paper: Paper::numbered(1),
            ..PageSetup::default()
        }
    }

    #[test]
    fn a_press_finds_its_part_of_the_header() {
        // Letter: 816 by 1056 pixels, margins 0.7 and 0.75 inches.
        let p = page();
        assert_eq!(section_at(&p, (100.0, 40.0)), Some((false, 0)));
        assert_eq!(section_at(&p, (408.0, 5.0)), Some((false, 1)));
        assert_eq!(section_at(&p, (810.0, 71.0)), Some((false, 2)));
        assert_eq!(section_at(&p, (408.0, 73.0)), None);
        assert_eq!(section_at(&p, (10.0, 1050.0)), Some((true, 0)));
        let [left, middle, right] = boxes(&p, false);
        assert!((left.0 - 67.2).abs() < 0.01 && (left.1 - 28.8).abs() < 0.01);
        assert!((right.0 + right.2 - (816.0 - 67.2)).abs() < 0.01);
        assert!((middle.0 + middle.2 / 2.0 - 408.0).abs() < 0.01);
    }

    #[test]
    fn a_header_keeps_room_for_a_line_without_a_margin() {
        let mut p = page();
        p.margins.top = 0.0;
        p.margins.bottom = 0.0;
        assert!(boxes(&p, false).iter().all(|b| b.3 >= 24.0));
        let [_, b, _] = boxes(&p, true);
        assert!(b.3 >= 24.0 && b.1 + b.3 <= 1056.0);
    }
}
