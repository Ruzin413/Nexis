//! Lines around paragraphs and the colour behind them.
//!
//! The lines stand outside the text: beside it in the indents, above and
//! below it in room of their own. Neighbours with the same lines and edges
//! are in one box.

use std::sync::Arc;

use ed_model::doc::{
    BlockId, BorderSide, Color, PageBorder, PageBorders, ParaBorders, ParaFormat, ParaProp,
};
use ed_render::{Item, Rect};
use ed_text::Shaper;

use super::DocEditor;
use super::core::Core;
use super::objects_page::{draw_border, thickness};
use super::objects_paint::rgb;
use super::paint::Layers;
use super::para::{Geometry, Pages, ParaLayout};

/// Pixels to a point.
const PT: f32 = 4.0 / 3.0;
/// The colour and the lines at the sides end this far outside the text, a
/// line by its distance more. Measured in Word: half a millimetre.
const EDGE: f32 = 1.42 * PT;

fn space(b: &PageBorder) -> f32 {
    f32::from(b.space) * PT
}

impl Geometry {
    /// Whether there are lines around the paragraph or a colour behind it.
    pub(crate) fn is_framed(&self) -> bool {
        self.borders.is_some() || self.shading.is_some()
    }

    pub(crate) fn set_frame(&mut self, borders: Option<ParaBorders>, shading: Option<Color>) {
        let shows = |b: &ParaBorders| b.lines().iter().any(Option::is_some);
        self.borders = borders.filter(shows).map(|b| b.lines());
        self.shading = shading.filter(|c| *c != Color::Auto);
    }

    /// Left and right edge: a first line that hangs out is inside.
    fn edges(&self) -> (f32, f32) {
        (self.left + self.first.min(0.0), self.right)
    }

    /// Whether it is in one box with a neighbour.
    fn joins(&self, other: &Geometry) -> bool {
        let same = match (&self.borders, &other.borders) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.shading.is_some() && other.shading.is_some(),
            _ => false,
        };
        same && self.edges() == other.edges()
    }

    /// The room for the lines above and below the text.
    fn room(&self, [above, below]: [bool; 2]) -> (f32, f32) {
        let Some([top, _, bottom, _, between]) = &self.borders else {
            return (0.0, 0.0);
        };
        let room = |b: &Option<PageBorder>, spaces: f32| {
            b.as_ref().map_or(0.0, |b| thickness(b) + spaces * space(b))
        };
        let above = match above {
            true => room(between, 2.0),
            false => room(top, 1.0),
        };
        (above, if below { 0.0 } else { room(bottom, 1.0) })
    }
}

impl<S: Shaper> Core<S> {
    /// Which neighbours the paragraph is in one box with, and the room that
    /// its lines need above and below the text.
    pub(crate) fn frame_between(
        &self,
        g: &Geometry,
        beside: [Option<BlockId>; 2],
    ) -> ([bool; 2], (f32, f32)) {
        if !g.is_framed() {
            return Default::default();
        }
        let joins = beside.map(|id| {
            id.is_some_and(|id| match self.layouts.get(&id) {
                Some(l) => !l.unseen && g.joins(&l.geometry),
                None => self.doc.paragraph(id).is_some_and(|p| {
                    let format = self.markup.para_format(&p.format);
                    let format = super::runs::resolve_para(&self.doc, format, None);
                    g.joins(&Geometry::of(&format))
                }),
            })
        });
        (joins, g.room(joins))
    }

    /// Paints the lines and the colour of a paragraph whose column starts at
    /// `ox` and whose top is at absolute `oy`.
    pub(crate) fn paint_frame(
        &self,
        id: BlockId,
        l: &ParaLayout,
        (ox, oy): (f32, f64),
        view_top: f64,
        out: &mut Layers,
    ) {
        let g = &l.geometry;
        if !g.is_framed() || l.lines.is_empty() {
            return;
        }
        // In a cell there are no pages.
        let item = self.item_of(id).filter(|i| self.items[*i].id == id);
        let pages = item.map_or(Pages::ENDLESS, |i| {
            self.parts[self.part_index(i)].sheet.pages
        });
        let page_of = |k: usize| pages.page_of(oy + f64::from(l.lines[k].top) + 1e-3);
        let [top, left, bottom, right, between] = g.borders.unwrap_or_default();
        let outer = |b: &Option<PageBorder>| b.as_ref().map_or(0.0, |b| space(b) + thickness(b));
        let (from, to) = g.edges();
        let x0 = ox + from - EDGE - outer(&left);
        let x1 = ox + l.wrap_width - to + EDGE + outer(&right);
        let (seen, end) = self.seen(view_top);
        let n = l.lines.len();
        let mut k = 0;
        while k < n {
            let page = page_of(k);
            let after = (k..n).find(|j| page_of(*j) != page).unwrap_or(n);
            let (first, last) = (k == 0, after == n);
            let mut y0 = oy + f64::from(l.lines[k].top);
            let line = &l.lines[after - 1];
            let mut y1 = oy + f64::from(line.top + line.height);
            k = after;
            if first {
                y0 = match l.joins[0] {
                    true => (y0 - f64::from(l.lead())).max(match pages.height.is_finite() {
                        true => pages.text_top(page),
                        false => f64::NEG_INFINITY,
                    }),
                    false => y0 - f64::from(l.rise),
                };
            }
            if last {
                y1 += f64::from(match l.joins[1] {
                    true => l.after,
                    false => l.fall,
                });
                if l.joins[1] && pages.height.is_finite() {
                    let text = y1 - f64::from(l.after);
                    y1 = y1.min(pages.text_bottom(page)).max(text);
                }
            }
            if y0 > end || y1 < seen {
                continue;
            }
            let sides = PageBorders {
                top: top.filter(|_| first && !l.joins[0]),
                left,
                bottom: bottom.filter(|_| last && !l.joins[1]),
                right,
                ..PageBorders::default()
            };
            let (top, height) = ((y0 - view_top) as f32, (y1 - y0) as f32);
            let area = Rect::new(x0, top, x1 - x0, height);
            if area.w <= 0.0 {
                continue;
            }
            if let Some(color) = &g.shading {
                let [t, l, b, r] = sides.sides().map(|s| s.as_ref().map_or(0.0, thickness));
                let rect = Rect::new(area.x + l, area.y + t, area.w - l - r, area.h - t - b);
                out.back.push(Item::Rect {
                    rect,
                    color: rgb(self.doc.color_rgb(color)),
                });
            }
            draw_border(&sides, area, &mut out.lines);
            if let Some(line) = between.filter(|_| first && l.joins[0]) {
                let only = PageBorders {
                    top: Some(line),
                    ..PageBorders::default()
                };
                let area = Rect::new(area.x, area.y + space(&line), area.w, area.h);
                draw_border(&only, area, &mut out.lines);
            }
        }
    }
}

/// Lines of the selected paragraphs, as the ribbon has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaLines {
    Top,
    Left,
    Bottom,
    Right,
    /// Between paragraphs in one box.
    Between,
    /// A box around them.
    Outside,
    /// The box and the lines between.
    All,
    None,
}

impl ParaLines {
    /// Top, left, bottom, right and between.
    fn sides(self) -> [bool; 5] {
        use ParaLines as L;
        match self {
            L::Top => [true, false, false, false, false],
            L::Left => [false, true, false, false, false],
            L::Bottom => [false, false, true, false, false],
            L::Right => [false, false, false, true, false],
            L::Between => [false, false, false, false, true],
            L::Outside => [true, true, true, true, false],
            L::All => [true; 5],
            L::None => [false; 5],
        }
    }
}

/// The lines around the selected paragraphs and the colour behind them, the
/// style's included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaFrame {
    /// Top, left, bottom, right and between.
    pub lines: [Option<PageBorder>; 5],
    pub shading: Option<Color>,
}

impl ParaFrame {
    fn of(f: &ParaFormat) -> Self {
        ParaFrame {
            lines: f.borders.as_ref().map_or([None; 5], |b| b.lines()),
            shading: f.shading.clone().filter(|c| *c != Color::Auto),
        }
    }
}

/// Word's line: half a point wide, 1 point above and below the text and 4
/// points beside it.
fn plain_line(side: usize, like: Option<PageBorder>) -> PageBorder {
    PageBorder {
        space: if matches!(side, 1 | 3) { 4 } else { 1 },
        ..like.unwrap_or_default()
    }
}

/// More paragraphs than this are not looked through at every movement.
const MOST: usize = 500;

impl<S: Shaper> DocEditor<S> {
    /// The frame of the first selected paragraph, for the dialog.
    pub fn para_frame(&self) -> ParaFrame {
        let doc = &self.core.doc;
        let first = self.core.selected_paras().first().copied();
        let format = first.and_then(|b| doc.paragraph(b)).map(|p| &p.format);
        format.map_or_else(ParaFrame::default, |f| ParaFrame::of(&doc.resolve_para(f)))
    }

    /// What all selected paragraphs have: which lines, and the colour.
    pub fn para_frame_shared(&self) -> ([bool; 5], Option<u32>) {
        let doc = &self.core.doc;
        let paras = self.core.selected_paras();
        let mut all = paras
            .iter()
            .take(MOST)
            .filter_map(|b| doc.paragraph(*b))
            .map(|p| ParaFrame::of(&doc.resolve_para(&p.format)));
        let Some(first) = all.next() else {
            return Default::default();
        };
        let mut lines = first.lines.map(|l| l.is_some());
        let mut shading = first.shading;
        for f in all {
            for (on, line) in lines.iter_mut().zip(f.lines) {
                *on &= line.is_some();
            }
            if shading != f.shading {
                shading = None;
            }
        }
        (lines, shading.map(|c| doc.color_rgb(&c)))
    }

    /// Changes the frame of every selected paragraph, as one undo step.
    fn change_frames(&mut self, label: &str, change: impl Fn(&mut ParaFrame)) -> bool {
        let doc = &self.core.doc;
        let mut ops = Vec::new();
        for id in self.core.selected_paras() {
            let Some(p) = doc.paragraph(id) else { continue };
            let old = ParaFrame::of(&doc.resolve_para(&p.format));
            let mut new = old.clone();
            change(&mut new);
            if new == old {
                continue;
            }
            // Only what the style does not say already.
            let mut bare = p.format.clone();
            (bare.borders, bare.shading) = (None, None);
            let style = ParaFrame::of(&doc.resolve_para(&bare));
            let side = |i: usize| match (new.lines[i], style.lines[i]) {
                (line, from) if line == from => None,
                (Some(line), _) => Some(BorderSide::Line(line)),
                (None, _) => Some(BorderSide::None),
            };
            let borders = ParaBorders {
                top: side(0),
                left: side(1),
                bottom: side(2),
                right: side(3),
                between: side(4),
            };
            let shading = match new.shading == style.shading {
                true => None,
                false => Some(new.shading.clone().unwrap_or(Color::Auto)),
            };
            let mut props = Vec::new();
            if new.lines != old.lines {
                let some = borders != ParaBorders::default();
                props.push(ParaProp::Borders(some.then(|| Arc::new(borders))));
            }
            if new.shading != old.shading {
                props.push(ParaProp::Shading(shading));
            }
            ops.extend(self.core.para_ops(vec![id], &props));
        }
        self.apply_ops(label, ops).is_ok()
    }

    /// Gives the selected paragraphs these lines, or takes them away when
    /// all have them. A new line is like one that is there.
    pub fn toggle_para_lines(&mut self, lines: ParaLines) {
        let sides = lines.sides();
        let shared = self.para_frame_shared().0;
        let there = (0..5).all(|i| !sides[i] || shared[i]);
        let add = lines != ParaLines::None && !there;
        self.change_frames("Borders", |f| {
            let like = f.lines.iter().flatten().next().copied();
            for (i, line) in f.lines.iter_mut().enumerate() {
                if lines == ParaLines::None {
                    *line = None;
                } else if sides[i] {
                    let new = || plain_line(i, like);
                    *line = add.then(|| line.unwrap_or_else(new));
                }
            }
        });
    }

    /// The colour behind the selected paragraphs; `None` for none.
    pub fn set_para_shading(&mut self, color: Option<Color>) {
        self.change_frames("Shading", |f| f.shading = color.clone());
    }

    /// The lines around the selected paragraphs and the colour behind them.
    pub fn set_para_frame(&mut self, frame: &ParaFrame) -> bool {
        self.change_frames("Borders and shading", |f| *f = frame.clone())
    }
}

/// The colour of text without one of its own on a shading: white where Word
/// has it white.
pub(crate) fn ink_on(rgb: u32) -> Option<u32> {
    let [r, g, b] = [rgb >> 16, rgb >> 8, rgb].map(|v| v & 255);
    (r * 299 + g * 587 + b * 114 < 60_000).then_some(0xFF_FFFF)
}

#[cfg(test)]
mod tests {
    use ed_model::doc::Pos;

    use super::super::columns_tests::{Ed, text};
    use super::*;

    #[test]
    fn text_is_white_on_the_shadings_word_has_it_white_on() {
        // Read from a PDF of Word.
        for white in [0x303030, 0x363636, 0xC00000, 0x006200] {
            assert_eq!(ink_on(white), Some(0xFFFFFF), "{white:06X}");
        }
        for black in [0x3C3C3C, 0xD00000, 0x006C00, 0xFFFF00] {
            assert_eq!(ink_on(black), None, "{black:06X}");
        }
        let ink = |e: &mut Ed, i: usize| {
            e.lay_out_all();
            let id = e.core.items[i].id;
            e.core.layouts[&id].paints[0].color
        };
        let mut e = text(3);
        e.set_para_shading(Some(Color::Rgb(0x1F3864)));
        assert_eq!((ink(&mut e, 0), ink(&mut e, 1)), (0xFFFFFF, 0));
        e.set_para_shading(Some(Color::Rgb(0xFFFF00)));
        assert_eq!(ink(&mut e, 0), 0);
    }

    /// One point wide and red, `space` points from the text.
    fn line(space: u8) -> BorderSide {
        BorderSide::Line(PageBorder {
            width: 8,
            space,
            color: Some(0xFF0000),
            ..PageBorder::default()
        })
    }

    /// 1 point above and below, 4 at the sides, as Word's button makes it.
    fn boxed() -> ParaBorders {
        ParaBorders {
            left: Some(line(4)),
            right: Some(line(4)),
            ..ParaBorders::boxed(line(1))
        }
    }

    fn give(e: &mut Ed, paras: std::ops::Range<usize>, props: Vec<ParaProp>) {
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[paras.start], 0), Pos::new(b[paras.end - 1], 1));
        e.set_paragraph(props);
    }

    fn borders(b: ParaBorders) -> ParaProp {
        ParaProp::Borders(Some(Arc::new(b)))
    }

    /// The tops of the first lines in points below the first paragraph's,
    /// less the lines between them.
    fn tops(e: &mut Ed) -> Vec<f32> {
        e.lay_out_all();
        let y = |e: &Ed, i: usize| {
            let id = e.core.items[i].id;
            let line = &e.core.layouts[&id].lines[0];
            (e.core.item_top(i) as f32 + line.top, line.height)
        };
        let (start, h) = y(e, 0);
        (0..e.core.items.len())
            .map(|i| ((y(e, i).0 - start - i as f32 * h) / PT * 10.0).round() / 10.0)
            .collect()
    }

    /// The colours behind the text and the lines: left, top, right, bottom in
    /// points from the text's left and top edge.
    type Drawn = Vec<[f32; 4]>;

    fn drawn(e: &mut Ed) -> (Drawn, Drawn) {
        e.set_viewport(20_000.0);
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        let id = e.core.items[0].id;
        let start = e.core.item_top(0) as f32 + e.core.layouts[&id].lines[0].top;
        let (left, top) = (e.core.sheet(0).left, start - e.core.view_top() as f32);
        let at = |x: f32, y: f32| [(x - left) / PT, (y - top) / PT];
        let (mut fills, mut lines) = (Vec::new(), Vec::new());
        for item in e.display_list().items {
            match item {
                Item::Rect { rect, color } if color.0 >> 8 == 0xFFFF00 => {
                    let [a, b] = at(rect.x, rect.y);
                    let [c, d] = at(rect.x + rect.w, rect.y + rect.h);
                    fills.push([a, b, c, d]);
                }
                Item::Path { cmds, color, .. } if color.0 >> 8 == 0xFF0000 => {
                    let p: Vec<[f32; 2]> = cmds
                        .iter()
                        .filter_map(|c| match c {
                            ed_render::PathCmd::MoveTo(p) | ed_render::PathCmd::LineTo(p) => {
                                Some(at(p.x, p.y))
                            }
                            _ => None,
                        })
                        .collect();
                    lines.push([p[0][0], p[0][1], p[1][0], p[1][1]]);
                }
                _ => {}
            }
        }
        for r in fills.iter_mut().chain(&mut lines) {
            *r = r.map(|v| (v * 10.0).round() / 10.0);
        }
        (fills, lines)
    }

    /// All places are from the PDF that Word makes of such paragraphs.
    #[test]
    fn neighbours_with_the_same_lines_are_in_one_box() {
        let mut e = text(4);
        let after = ParaProp::SpaceAfter(Some(160));
        give(&mut e, 0..4, vec![ParaProp::SpaceAfter(Some(0))]);
        give(&mut e, 1..3, vec![borders(boxed()), after]);
        assert_eq!(tops(&mut e), [0.0, 2.0, 10.0, 20.0]);
        let lines = drawn(&mut e).1;
        assert_eq!(lines.len(), 6, "{lines:?}");
        // The line in the middle of its width.
        let xs: Vec<f32> = lines.iter().map(|l| l[0]).collect();
        assert!(xs.contains(&-5.9), "{xs:?}");
        // One that is thicker is another box, right below.
        let mut thick = boxed();
        thick.top = Some(line(2));
        give(&mut e, 2..3, vec![borders(thick)]);
        assert_eq!(tops(&mut e), [0.0, 2.0, 15.0, 25.0]);
        assert_eq!(drawn(&mut e).1.len(), 8);
        // Both boxes taken back, but not the first step: no space after.
        for _ in 0..2 {
            e.undo();
        }
        assert_eq!(tops(&mut e), [0.0; 4]);
        assert!(drawn(&mut e).1.is_empty());
    }

    #[test]
    fn a_line_between_has_room_on_both_sides() {
        let mut e = text(4);
        let between = ParaBorders {
            between: Some(line(1)),
            ..boxed()
        };
        give(&mut e, 0..4, vec![ParaProp::SpaceAfter(Some(0))]);
        let after = ParaProp::SpaceAfter(Some(160));
        give(&mut e, 1..3, vec![borders(between), after]);
        assert_eq!(tops(&mut e), [0.0, 2.0, 13.0, 23.0]);
        assert_eq!(drawn(&mut e).1.len(), 7);
    }

    #[test]
    fn the_buttons_put_lines_on_and_take_them_off() {
        let mut e = text(3);
        let before = e.doc().clone();
        let b = e.doc().body().to_vec();
        e.select_range(Pos::new(b[0], 0), Pos::new(b[1], 2));
        e.toggle_para_lines(ParaLines::Bottom);
        assert_eq!(e.para_frame_shared().0, [false, false, true, false, false]);
        let mut red = e.para_frame();
        red.lines[2] = red.lines[2].map(|l| PageBorder {
            color: Some(0xFF0000),
            ..l
        });
        assert!(e.set_para_frame(&red));
        // The others get the look of the one that is there.
        e.toggle_para_lines(ParaLines::Outside);
        let lines = e.para_frame().lines;
        assert!(
            lines[..4]
                .iter()
                .all(|l| l.unwrap().color == Some(0xFF0000))
        );
        assert_eq!(
            lines[..4]
                .iter()
                .map(|l| l.unwrap().space)
                .collect::<Vec<_>>(),
            [1, 4, 1, 4]
        );
        assert!(lines[4].is_none());
        e.toggle_para_lines(ParaLines::Outside);
        // Nothing is left behind in the paragraph.
        assert!(e.doc().paragraph(b[0]).unwrap().format.borders.is_none());
        e.set_para_shading(Some(Color::Rgb(0xFFFF00)));
        assert_eq!(e.para_frame_shared().1, Some(0xFFFF00));
        assert!(e.doc().paragraph(b[2]).unwrap().format.shading.is_none());
        e.set_para_shading(None);
        assert!(e.doc().paragraph(b[0]).unwrap().format.shading.is_none());
        // One step for each of them. (`text` made one itself.)
        for _ in 0..6 {
            assert!(e.undo());
        }
        assert!(*e.doc() == before);
    }

    #[test]
    fn a_colour_fills_the_space_to_one_that_has_a_colour_too() {
        let mut e = text(4);
        give(&mut e, 0..4, vec![ParaProp::SpaceAfter(Some(160))]);
        let yellow = ParaProp::Shading(Some(Color::Rgb(0xFFFF00)));
        give(&mut e, 0..2, vec![yellow]);
        let id = e.core.items[0].id;
        assert_eq!(tops(&mut e), [0.0, 8.0, 16.0, 24.0]);
        let h = e.core.layouts[&id].lines[0].height / PT;
        let (fills, _) = drawn(&mut e);
        let round = |v: f32| (v * 10.0).round() / 10.0;
        assert_eq!(fills.len(), 2);
        assert_eq!((fills[0][0], fills[0][1]), (-1.4, 0.0));
        assert_eq!(fills[0][3], round(h + 8.0));
        assert_eq!(fills[1][3], round(2.0 * h + 8.0));
    }

    /// Where a page ends inside, the box is open.
    #[test]
    fn a_box_goes_on_on_the_next_page() {
        let mut e = text(2);
        let long = "The harvest of the valley depends on the weather. ".repeat(150);
        let first = Pos::new(e.doc().body()[0], 0);
        e.select_range(first, first);
        e.insert_text(&long, "");
        let id = e.doc().body()[0];
        e.lay_out_all();
        let lines = |e: &Ed| e.core.layouts[&id].lines.clone();
        let step = |l: &[super::super::para::Line], h: f32| {
            l.windows(2).position(|w| w[1].top - w[0].top > h + 1.0)
        };
        let before = lines(&e);
        let on_first = step(&before, before[0].height).unwrap();
        give(&mut e, 0..1, vec![borders(boxed())]);
        e.lay_out_all();
        let now = lines(&e);
        assert!(step(&now, now[0].height).unwrap() <= on_first);
        // On the second page the text starts where it did without lines.
        let top = |l: &[super::super::para::Line]| {
            let k = step(l, l[0].height).unwrap() + 1;
            (e.core.item_top(0) as f32 + l[k].top).round()
        };
        assert_eq!(top(&now), top(&before));
        // Two sides on either page, one line on top and one below.
        assert_eq!(drawn(&mut e).1.len(), 6);
    }
}
