//! What a page has besides its text: its colour, the lines around it and
//! the words behind it.

use ed_model::doc::{
    BorderLine, BorderPages, Container, HeaderKind, PageBorder, PageBorders, PageSetup, Watermark,
};
use ed_render::{Color, Item, PathCmd, Point, Rect};
use ed_shapes::{Dash, dashes, see_through};
use ed_text::{RunStyle, Shaper, StyledRun};

use super::DocEditor;
use super::core::Core;
use super::objects_paint::rgb;
use super::setup::SetupScope;

/// The size at which a watermark is shaped, in pixels.
const SHAPED: f32 = 100.0;
/// Pixels to a point.
const PT: f32 = 4.0 / 3.0;

/// The lines a border is made of, from the outside in: how far each is from
/// the outer edge, and how wide.
fn strokes(b: &PageBorder) -> Vec<(f32, f32)> {
    let w = f32::from(b.width) / 8.0 * PT;
    let thin = (w / 3.0).max(1.0);
    match b.line {
        BorderLine::Double | BorderLine::DoubleWave => vec![(0.0, w), (2.0 * w, w)],
        BorderLine::Triple => vec![(0.0, w), (2.0 * w, w), (4.0 * w, w)],
        BorderLine::ThinThick => vec![(0.0, thin), (2.0 * thin, w)],
        BorderLine::ThickThin => vec![(0.0, w), (w + thin, thin)],
        BorderLine::Thick => vec![(0.0, 2.0 * w)],
        _ => vec![(0.0, w)],
    }
}

pub(super) fn thickness(b: &PageBorder) -> f32 {
    strokes(b).last().map_or(0.0, |(at, w)| at + w)
}

/// The dashes of a line.
fn dash(line: BorderLine) -> Dash {
    match line {
        BorderLine::Dotted => Dash::SysDot,
        BorderLine::Dashed => Dash::Dash,
        BorderLine::DotDash => Dash::DashDot,
        BorderLine::DotDotDash => Dash::LongDashDotDot,
        _ => Dash::Solid,
    }
}

/// A wave from one point to another, for lines that run along an axis.
fn wave(from: Point, to: Point, width: f32) -> Vec<PathCmd> {
    let length = (to.x - from.x).hypot(to.y - from.y);
    let count = (length / (width * 4.0).max(4.0))
        .round()
        .clamp(1.0, 2_000.0);
    let (dx, dy) = ((to.x - from.x) / count, (to.y - from.y) / count);
    let mut out = vec![PathCmd::MoveTo(from)];
    for i in 0..count as usize {
        let at = |t: f32, side: f32| {
            let t = i as f32 + t;
            Point::new(from.x + dx * t - dy * side, from.y + dy * t + dx * side)
        };
        out.push(PathCmd::QuadTo(at(0.25, 0.5), at(0.5, 0.0)));
        out.push(PathCmd::QuadTo(at(0.75, -0.5), at(1.0, 0.0)));
    }
    out
}

/// Draws the border whose outer edge is `outer`; a side without a line ends
/// the others there.
pub(crate) fn draw_border(borders: &PageBorders, outer: Rect, out: &mut Vec<Item>) {
    let sides = borders.sides();
    for (i, side) in sides.iter().enumerate() {
        let Some(b) = side else { continue };
        let color = rgb(b.color.unwrap_or(0));
        let lines = strokes(b);
        for (n, (at, w)) in lines.iter().enumerate() {
            // Where the same line of the sides next to it is.
            let beside = |k: usize| match &sides[k] {
                Some(b) => strokes(b).get(n).map_or(0.0, |s| s.0),
                None => 0.0,
            };
            let (left, top) = (outer.x, outer.y);
            let (right, bottom) = (outer.x + outer.w, outer.y + outer.h);
            let mid = at + w / 2.0;
            let (from, to) = match i {
                0 => (
                    Point::new(left + beside(1), top + mid),
                    Point::new(right - beside(3), top + mid),
                ),
                1 => (
                    Point::new(left + mid, top + beside(0)),
                    Point::new(left + mid, bottom - beside(2)),
                ),
                2 => (
                    Point::new(left + beside(1), bottom - mid),
                    Point::new(right - beside(3), bottom - mid),
                ),
                _ => (
                    Point::new(right - mid, top + beside(0)),
                    Point::new(right - mid, bottom - beside(2)),
                ),
            };
            let straight = vec![PathCmd::MoveTo(from), PathCmd::LineTo(to)];
            let cmds = match b.line {
                BorderLine::Wave | BorderLine::DoubleWave => wave(from, to, *w),
                line => match dash(line) {
                    Dash::Solid => straight,
                    d => dashes(&straight, d.pattern(), w.max(0.75), false),
                },
            };
            out.push(Item::Path {
                cmds,
                color,
                stroke: Some(w.max(0.5)),
            });
        }
        if b.shadow && matches!(i, 2 | 3) {
            let w = (thickness(b) * 1.5).max(2.0);
            let rect = match i {
                2 => Rect::new(outer.x + w, outer.y + outer.h, outer.w, w),
                _ => Rect::new(outer.x + outer.w, outer.y + w, w, outer.h - w),
            };
            out.push(Item::Rect { rect, color });
        }
    }
}

impl<S: Shaper> Core<S> {
    /// The colour of the paper on the screen.
    pub(crate) fn paper_color(&self) -> Color {
        self.doc.page.background.map_or(rgb(0xFF_FFFF), rgb)
    }

    /// The setup of the section that page `p` belongs to.
    fn setup_of(&self, p: usize) -> &PageSetup {
        let section = self.part_of_page(p).section;
        self.doc.section_page(section).unwrap_or(&self.doc.page)
    }

    /// The lines around page `p`, whose paper is `paper`.
    pub(crate) fn paint_page_borders(&self, p: usize, paper: Rect, out: &mut Vec<Item>) {
        let setup = self.setup_of(p);
        let b = &setup.borders;
        let first = self.part_of_page(p).paper.first == p;
        let shows = match b.pages {
            BorderPages::All => true,
            BorderPages::First => first,
            BorderPages::AllButFirst => !first,
        };
        if b.is_empty() || !shows {
            return;
        }
        let space = b
            .sides()
            .map(|s| s.map_or(0.0, |s| f32::from(s.space) * PT));
        let [top, left, bottom, right] = space;
        let outer = if b.from_edge {
            Rect::new(
                paper.x + left,
                paper.y + top,
                paper.w - left - right,
                paper.h - top - bottom,
            )
        } else {
            // Around the text with the header and footer, as Word has it.
            let sheet = self.page_sheet(p);
            let px = |twips: i32| twips as f32 / 15.0;
            let start = self.page_top(p);
            let mut from = (sheet.pages.text_top(p) - start) as f32;
            let mut to = (sheet.pages.text_bottom(p) - start) as f32;
            if self.header_at(p, HeaderKind::Header).is_some() {
                from = from.min(px(setup.header));
            }
            if self.header_at(p, HeaderKind::Footer).is_some() {
                to = to.max(paper.h - px(setup.footer));
            }
            let thick = b.sides().map(|s| s.map_or(0.0, |s| thickness(&s)));
            let x = sheet.left - left - thick[1];
            let y = paper.y + from - top - thick[0];
            Rect::new(
                x,
                y,
                sheet.left + sheet.column + right + thick[3] - x,
                paper.y + to + bottom + thick[2] - y,
            )
        };
        if outer.w > 0.0 && outer.h > 0.0 {
            draw_border(b, outer, out);
        }
    }

    /// The words behind page `p`, which are in the text of its header.
    pub(crate) fn paint_watermark(&mut self, p: usize, paper: Rect, out: &mut Vec<Item>) {
        let Some(place) = self.header_at(p, HeaderKind::Header) else {
            return;
        };
        let story = Container::Header(place);
        let marks = self.doc.watermarks().into_iter();
        let here = marks.filter(|(at, _)| self.doc.story(at.block) == Some(story));
        let here: Vec<Watermark> = here.map(|(_, w)| w.clone()).collect();
        if here.is_empty() {
            return;
        }
        let setup = *self.setup_of(p);
        let px = |twips: i32| twips as f32 / 15.0;
        let (left, top) = (px(setup.left + setup.gutter), px(setup.top.abs()));
        let center = Point::new(
            paper.x + (left + paper.w - px(setup.right)) / 2.0,
            paper.y + (top + paper.h - px(setup.bottom.abs())) / 2.0,
        );
        for w in here {
            let (width, height) = w.extent(&setup);
            let (width, height) = (width as f32 * PT, height as f32 * PT);
            let frame = Rect::new(
                center.x - width / 2.0,
                center.y - height / 2.0,
                width,
                height,
            );
            let color = see_through(w.color, if w.faded { 0.5 } else { 1.0 });
            let letters = self
                .stretched(&w, frame)
                .into_iter()
                .map(|cmds| Item::Path {
                    cmds,
                    color,
                    stroke: None,
                });
            let items: Vec<Item> = letters.collect();
            if w.diagonal {
                out.push(Item::Rotated {
                    center,
                    degrees: -45.0,
                    flip_h: false,
                    flip_v: false,
                    items,
                });
            } else {
                out.extend(items);
            }
        }
    }

    /// The letters of a watermark, stretched to `frame`. Measured in Word:
    /// from the start of the first letter to the end of the last it is as
    /// wide, and an em is as high, which ends as deep as the font goes.
    fn stretched(&mut self, w: &Watermark, frame: Rect) -> Vec<Vec<PathCmd>> {
        let style = RunStyle {
            family: self.fonts.get(&self.shaper, &w.font).family,
            ..RunStyle::new(SHAPED)
        };
        let len = w.text.len();
        let shaped = self.shaper.shape_runs(&w.text, &[StyledRun { len, style }]);
        let (sx, sy) = (frame.w / shaped.width.max(1.0), frame.h / SHAPED);
        let top = shaped.descent - SHAPED;
        let letters = shaped.glyphs.iter().map(|g| {
            let to_frame = |p: Point| {
                let (x, y) = (p.x + g.x, p.y + g.y - top);
                Point::new(frame.x + x * sx, frame.y + y * sy)
            };
            let cmds = self.shaper.outline(g.font, g.id, SHAPED).into_iter();
            cmds.map(|c| c.map(to_frame)).collect::<Vec<PathCmd>>()
        });
        letters.filter(|c| !c.is_empty()).collect()
    }
}

impl<S: Shaper> DocEditor<S> {
    /// The words behind every page, if there are some.
    pub fn watermark(&self) -> Option<&Watermark> {
        self.core.doc.watermark()
    }

    /// Puts words behind every page, or takes them away.
    pub fn set_watermark(&mut self, new: Option<&Watermark>) -> bool {
        if self.watermark() == new {
            return false;
        }
        self.close_header();
        let ops = self.core.doc.set_watermark(new);
        let label = if new.is_some() {
            "Watermark"
        } else {
            "Remove watermark"
        };
        !ops.is_empty() && self.apply_ops(label, ops).is_ok()
    }

    /// The colour of the paper on the screen; `None` for white.
    pub fn page_color(&self) -> Option<u32> {
        self.core.doc.page.background
    }

    pub fn set_page_color(&mut self, color: Option<u32>) -> bool {
        if self.page_color() == color {
            return false;
        }
        self.change_page_setup(SetupScope::WholeDocument, |p| PageSetup {
            background: color,
            ..*p
        })
    }

    pub fn page_borders(&self) -> PageBorders {
        self.page_setup().borders
    }

    pub fn set_page_borders(&mut self, scope: SetupScope, borders: PageBorders) -> bool {
        borders.is_valid() && self.change_page_setup(scope, |p| PageSetup { borders, ..*p })
    }
}

#[cfg(test)]
mod tests {
    use ed_model::doc::{Block, Doc, ParaFormat, Paragraph};
    use ed_render::path_bounds;
    use ed_text::FakeShaper;

    use super::*;

    fn editor() -> DocEditor<FakeShaper> {
        let mut doc = Doc::new();
        let p = Paragraph::new("Text", ParaFormat::default());
        doc.append(Container::Body, Block::Paragraph(p)).unwrap();
        let mut e = DocEditor::new(FakeShaper, doc);
        e.set_viewport(1200.0);
        e
    }

    fn page(e: &mut DocEditor<FakeShaper>) -> super::super::PageBox {
        e.page_list().swap_remove(0)
    }

    fn lines(e: &mut DocEditor<FakeShaper>) -> Vec<(Rect, f32)> {
        let items = e.display_list().items;
        let paths = items.iter().filter_map(|i| match i {
            Item::Path {
                cmds,
                stroke: Some(w),
                ..
            } => Some((path_bounds(cmds)?, *w)),
            _ => None,
        });
        paths.collect()
    }

    #[test]
    fn a_border_stands_at_its_distance_from_the_edge() {
        let mut e = editor();
        let page = page(&mut e);
        let double = PageBorder {
            line: BorderLine::Double,
            width: 6,
            space: 24,
            ..PageBorder::default()
        };
        assert!(e.set_page_borders(SetupScope::WholeDocument, PageBorders::boxed(double)));
        let all = lines(&mut e);
        // Two lines on every side, 0.75 pt wide with as much between them.
        assert_eq!(all.len(), 8);
        assert!(all.iter().all(|l| (l.1 - 1.0).abs() < 1e-4));
        let top = all.iter().map(|l| l.0.y).fold(f32::MAX, f32::min);
        let left = all.iter().map(|l| l.0.x).fold(f32::MAX, f32::min);
        let paper_top = page.y as f32 - e.scroll_offset() as f32;
        // The first line of the left side reaches up to the outer edge.
        assert!((top - paper_top - 32.0).abs() < 0.01, "{top}");
        assert!((left - page.x - 32.0).abs() < 0.01, "{left}");
        assert!(e.undo());
        assert!(lines(&mut e).is_empty());
    }

    #[test]
    fn a_watermark_is_in_the_middle_of_the_text() {
        let mut e = editor();
        let mark = Watermark {
            diagonal: false,
            ..Watermark::new("DRAFT")
        };
        assert!(e.set_watermark(Some(&mark)));
        assert!(!e.set_watermark(Some(&mark)));
        let grey = see_through(0xC0_C0C0, 0.5);
        let items = e.display_list().items;
        let letters: Vec<Rect> = items
            .iter()
            .filter_map(|i| match i {
                Item::Path { cmds, color, .. } if *color == grey => path_bounds(cmds),
                _ => None,
            })
            .collect();
        assert_eq!(letters.len(), 5);
        let left = letters[0].x;
        let right = letters[4].x + letters[4].w;
        let page = page(&mut e);
        let setup = e.page_setup();
        let margins = (setup.left as f32 / 15.0, setup.right as f32 / 15.0);
        // Straight, it is as wide as the text. The room beside a letter
        // counts: here a fifth of the last one.
        let width = page.width - margins.0 - margins.1;
        assert!((left - page.x - margins.0).abs() < 0.5, "{left}");
        assert!((left + width * 0.96 - right).abs() < 0.5, "{right}");
        // Word takes a letter for a third as wide as an em is high. The
        // letters here are 0.7 em high and stand 0.2 em above the end.
        let em = width / (5.0 / 3.0);
        let middle = setup.top as f32 / 15.0
            + (page.height - (setup.top + setup.bottom) as f32 / 15.0) / 2.0;
        let paper_top = page.y as f32 - e.scroll_offset() as f32;
        assert!((letters[0].h - 0.7 * em).abs() < 0.5, "{:?}", letters[0]);
        let bottom = letters[0].y + letters[0].h - paper_top;
        assert!((bottom - middle - 0.3 * em).abs() < 0.5, "{bottom}");
        assert!(e.undo());
        assert!(e.watermark().is_none());
    }

    #[test]
    fn paper_has_its_colour_on_the_screen_only() {
        let mut e = editor();
        assert!(e.set_page_color(Some(0xFF_F2CC)));
        let has = |items: &[Item]| {
            let paint = rgb(0xFF_F2CC);
            items
                .iter()
                .any(|i| matches!(i, Item::Rect { color, .. } if *color == paint))
        };
        assert!(has(&e.display_list().items));
        let page = page(&mut e);
        assert!(!has(&e.print_page(&page).items));
        assert!(e.undo());
        assert!(!has(&e.display_list().items));
    }
}
