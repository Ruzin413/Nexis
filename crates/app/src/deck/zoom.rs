//! The slide larger or smaller than its window, and the rulers beside it.

use ed_render::{Color, Item, Point, Rect};
use ed_text::Shaper;
use ed_ui::actions::{SlideViewCommand, SlideViewState};
use ed_ui::units::{self, Unit};
use gpui::{Context, KeyBinding, Modifiers, ScrollDelta, ScrollEvent, Window, actions, px};

use super::tools::Guide;
use super::{CONTEXT, Geometry, MARGIN, Press, SlidesView, outline, outline_page};

actions!(slide_view, [Fit, ToggleRuler]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-alt-o", Fit, c),
        KeyBinding::new("alt-shift-f9", ToggleRuler, c),
    ]
}

const LEAST: f32 = 0.1;
const MOST: f32 = 4.0;
/// How wide a ruler is.
pub const RULER: f32 = 18.0;
/// How wide a scroll bar is.
const BAR: f32 = 10.0;

const RULER_BACK: Color = Color(0xF7F7F7FF);
const RULER_SLIDE: Color = Color(0xFFFFFFFF);
const RULER_CHOSEN: Color = Color(0xD0DCF0FF);
const TICK: Color = Color(0x909090FF);
const DIGITS: Color = Color(0x606060FF);
const THUMB: Color = Color(0x00000040);

/// How large the slide is shown, and which part of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zoom {
    /// Window pixels per slide pixel; `None` fits the slide in.
    pub fixed: Option<f32>,
    /// What of the slide is in the middle of the canvas, slide pixels.
    pub at: Point,
    pub ruler: bool,
    /// Without colors, as a black printer would show it.
    pub tones: ed_ui::actions::SlideTones,
    /// The list beside the slide is the outline, which is wider.
    pub wide: bool,
    /// The Notes Page view: the slide is on a page above its notes.
    pub page: bool,
    /// The caret is to be seen when the slide is drawn next.
    pub reveal: bool,
}

/// Where a length of `size` stands in a canvas from `from` to `to`, with the
/// place `at` of it in the middle: in the middle itself when it fits.
fn placed(from: f32, to: f32, size: f32, at: f32) -> f32 {
    let room = to - from;
    if size + 2.0 * MARGIN <= room {
        return from + (room - size) / 2.0;
    }
    (from + room / 2.0 - at).clamp(to - MARGIN - size, from + MARGIN)
}

impl Geometry {
    /// The slide as `zoom` says.
    pub fn zoomed(width: f32, height: f32, slide_w: f32, slide_h: f32, zoom: &Zoom) -> Geometry {
        let mut g = Geometry::new(width, height, slide_w, slide_h);
        let ruler = if zoom.ruler { RULER } else { 0.0 };
        let strip = outline::strip_width(zoom.wide);
        g.strip = strip;
        let c = Rect::new(
            strip + ruler,
            ruler,
            (width - strip - ruler).max(10.0),
            (height - ruler).max(10.0),
        );
        if zoom.page {
            let sheet = outline_page::sheet(c);
            let slide = outline_page::on_sheet(sheet, slide_w, slide_h);
            g.scale = slide.w / slide_w.max(1.0);
            g.canvas = c;
            g.slide = slide;
            g.sheet = Some(sheet);
            return g;
        }
        let fit = |room: f32, size: f32| (room - 2.0 * MARGIN).max(10.0) / size.max(1.0);
        let s = zoom
            .fixed
            .unwrap_or(fit(c.w, slide_w).min(fit(c.h, slide_h)));
        let (w, h) = (slide_w * s, slide_h * s);
        g.scale = s;
        g.canvas = c;
        g.slide = Rect::new(
            placed(c.x, c.x + c.w, w, zoom.at.x * s),
            placed(c.y, c.y + c.h, h, zoom.at.y * s),
            w,
            h,
        );
        g
    }

    /// What of the slide is in the middle of the canvas.
    fn middle(&self) -> Point {
        let c = self.canvas;
        self.to_slide(Point::new(c.x + c.w / 2.0, c.y + c.h / 2.0))
    }

    /// How far the slide can still be moved: left, up, right, down.
    fn rest(&self) -> [f32; 4] {
        let (c, s) = (self.canvas, self.slide);
        let over = |v: f32, size: f32, room: f32| {
            if size + 2.0 * MARGIN <= room {
                0.0
            } else {
                v.max(0.0)
            }
        };
        [
            over(c.x + MARGIN - s.x, s.w, c.w),
            over(c.y + MARGIN - s.y, s.h, c.h),
            over(s.x + s.w + MARGIN - c.x - c.w, s.w, c.w),
            over(s.y + s.h + MARGIN - c.y - c.h, s.h, c.h),
        ]
    }

    /// The thumbs of the scroll bars, across and down, where there is
    /// something to scroll.
    fn bars(&self) -> [Option<Rect>; 2] {
        let c = self.canvas;
        let [left, up, right, down] = self.rest();
        let thumb = |before: f32, after: f32, room: f32| {
            let all = before + room + after;
            let long = (room * room / all).max(24.0);
            let free = room - long;
            (before / (before + after).max(1.0) * free, long)
        };
        let across = (left + right > 0.5).then(|| {
            let (at, long) = thumb(left, right, c.w - BAR);
            Rect::new(c.x + at, c.y + c.h - BAR, long, BAR - 2.0)
        });
        let along = (up + down > 0.5).then(|| {
            let (at, long) = thumb(up, down, c.h - BAR);
            Rect::new(c.x + c.w - BAR, c.y + at, BAR - 2.0, long)
        });
        [across, along]
    }
}

/// The distance of the numbers on a ruler and of the ticks between them, in
/// slide pixels, and what a number counts up by.
fn steps(scale: f32) -> (f32, usize, f32) {
    let (unit, few, many) = match units::lengths() {
        Unit::Inch => (96.0, 4, 8),
        Unit::Mm => (96.0 / 25.4, 2, 5),
        Unit::Point => (96.0 / 72.0, 2, 4),
        _ => (96.0 / 2.54, 2, 4),
    };
    let by = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0]
        .into_iter()
        .find(|by| by * unit * scale >= 26.0)
        .unwrap_or(1000.0);
    let long = by * unit * scale;
    let ticks = if long / many as f32 >= 6.0 { many } else { few };
    (by * unit, ticks, by)
}

impl SlidesView {
    pub(super) fn view_state(&self) -> SlideViewState {
        let scale = self.geometry.map_or(1.0, |g| g.scale);
        SlideViewState {
            zoom: (scale * 100.0).round() as u16,
            fit: self.zoom.fixed.is_none(),
            ruler: self.zoom.ruler,
            tones: self.zoom.tones,
            master: self.master_state(),
            outline: self.outline.is_some(),
            titles_only: self.titles_only(),
            notes_page: self.zoom.page,
        }
    }

    pub(super) fn view_command(
        &mut self,
        c: SlideViewCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.geometry.map_or(1.0, |g| g.scale);
        match c {
            SlideViewCommand::Zoom(None) => self.zoom.fixed = None,
            SlideViewCommand::Zoom(Some(p)) => self.zoom_to(f32::from(p) / 100.0, None),
            SlideViewCommand::ZoomStep(up) => {
                let p = now * 10.0;
                let to = if up {
                    (p + 0.01).floor() + 1.0
                } else {
                    (p - 0.01).ceil() - 1.0
                };
                self.zoom_to(to / 10.0, None);
            }
            SlideViewCommand::Ruler => self.zoom.ruler = !self.zoom.ruler,
            SlideViewCommand::Tones(to) => {
                self.zoom.tones = to;
                self.painter.gray = to != ed_ui::actions::SlideTones::Color;
            }
            SlideViewCommand::Reading => {
                self.close_masters(cx);
                self.reading = Some(self.editor.current());
            }
            SlideViewCommand::NotesPage => self.toggle_notes_page(window, cx),
            SlideViewCommand::Outline => self.toggle_outline(),
            SlideViewCommand::OutlineTitles => self.outline_titles(None),
            SlideViewCommand::Master(c) => return self.master_command(c, window, cx),
        }
        // The ribbon shows the size that the next drawing works out.
        if let Some(g) = self.geometry {
            let (w, h) = self.editor.slide_size();
            self.geometry = Some(Geometry::zoomed(g.width, g.height, w, h, &self.zoom));
        }
        cx.notify();
    }

    /// Shows the slide at another size; what is at `keep` in the window, or
    /// in the middle, stays where it is.
    fn zoom_to(&mut self, scale: f32, keep: Option<Point>) {
        let Some(g) = self.geometry else { return };
        let scale = scale.clamp(LEAST, MOST);
        self.zoom.at = match keep {
            Some(p) => {
                let q = g.to_slide(p);
                let c = g.canvas;
                let off = |p: f32, from: f32, room: f32| (p - from - room / 2.0) / scale;
                Point::new(q.x - off(p.x, c.x, c.w), q.y - off(p.y, c.y, c.h))
            }
            None => g.middle(),
        };
        self.zoom.fixed = Some(scale);
    }

    /// Moves the slide in the canvas. False when it was at its end already.
    fn pan(&mut self, dx: f32, dy: f32) -> bool {
        let Some(g) = self.geometry else { return false };
        let [left, up, right, down] = g.rest();
        let (dx, dy) = (dx.clamp(-left, right), dy.clamp(-up, down));
        if dx.abs().max(dy.abs()) < 0.5 {
            return false;
        }
        let m = g.middle();
        self.zoom.at = Point::new(m.x + dx / g.scale, m.y + dy / g.scale);
        true
    }

    /// The wheel over the slide. False when it is to turn the page.
    pub(super) fn wheel_on_slide(&mut self, ev: &ScrollEvent, at: Point) -> bool {
        let d = ev.delta.pixel_delta(px(20.0));
        let (dx, dy) = (-d.x.as_f32(), -d.y.as_f32());
        let Modifiers { control, shift, .. } = ev.modifiers;
        if control {
            let steps = match ev.delta {
                ScrollDelta::Lines(l) => l.y / 3.0,
                ScrollDelta::Pixels(_) => -dy / 100.0,
            };
            let now = self.geometry.map_or(1.0, |g| g.scale);
            self.zoom_to(now * 1.1f32.powf(steps.clamp(-5.0, 5.0)), Some(at));
            return true;
        }
        if shift || dx != 0.0 {
            self.pan(if dx != 0.0 { dx } else { dy }, 0.0);
            return true;
        }
        if self.pan(0.0, dy) {
            self.wheel = 0.0;
            return true;
        }
        false
    }

    /// Another slide begins at its top, or at its foot when one came from
    /// below.
    pub(super) fn show_edge(&mut self, top: bool) {
        self.zoom.at.y = if top { 0.0 } else { self.editor.slide_size().1 };
    }

    /// Scrolls so that the caret is seen.
    pub(super) fn reveal_caret(&mut self) {
        if !std::mem::take(&mut self.zoom.reveal) || self.zoom.fixed.is_none() {
            return;
        }
        let Some((range, reversed)) = self.editor.selection_utf16() else {
            return;
        };
        let at = if reversed { range.start } else { range.end };
        let Some((r, g)) = self.editor.bounds_utf16(at..at).zip(self.geometry) else {
            return;
        };
        let (r, c) = (g.to_element().rect(r), g.canvas);
        let need = |a: f32, b: f32, from: f32, to: f32| {
            let edge = 24.0f32.min((to - from) / 4.0);
            (a - edge - from).min(0.0) + (b + edge - to).max(0.0)
        };
        let dx = need(r.x, r.x + r.w, c.x, c.x + c.w);
        let dy = need(r.y, r.y + r.h, c.y, c.y + c.h);
        self.pan(dx, dy);
    }

    /// A press on a ruler or a scroll bar. Out of a ruler one draws a guide.
    pub(super) fn press_edge(&mut self, g: &Geometry, at: Point) -> bool {
        let c = g.canvas;
        for (i, bar) in g.bars().into_iter().enumerate() {
            let Some(b) = bar else { continue };
            let on = match i {
                0 => at.y >= b.y,
                _ => at.x >= b.x,
            };
            if on && at.x >= c.x && at.y >= c.y {
                let grip = if i == 0 { at.x - b.x } else { at.y - b.y };
                let long = if i == 0 { b.w } else { b.h };
                // Beside the thumb: it jumps to the mouse.
                let grip = if (0.0..=long).contains(&grip) {
                    grip
                } else {
                    long / 2.0
                };
                self.press = Some(Press::Bar {
                    along: i == 1,
                    grip,
                });
                self.drag_bar(i == 1, grip, at);
                return true;
            }
        }
        if at.x >= c.x && at.y >= c.y {
            return false;
        }
        if at.x < c.x && at.y < c.y {
            return true;
        }
        if !self.show_guides {
            self.show_guides = true;
        }
        let p = g.to_slide(at);
        let upright = at.x < c.x;
        self.guides.push(Guide {
            upright,
            at: if upright { p.x } else { p.y },
        });
        self.press = Some(Press::Guide(self.guides.len() - 1));
        true
    }

    pub(super) fn drag_bar(&mut self, along: bool, grip: f32, at: Point) {
        let Some(g) = self.geometry else { return };
        let c = g.canvas;
        let Some(b) = g.bars()[usize::from(along)] else {
            return;
        };
        let [left, up, right, down] = g.rest();
        let (at, from, room, long, all) = match along {
            true => (at.y, c.y, c.h - BAR, b.h, up + down),
            false => (at.x, c.x, c.w - BAR, b.w, left + right),
        };
        let part = ((at - grip - from) / (room - long).max(1.0)).clamp(0.0, 1.0);
        match along {
            true => self.pan(0.0, part * all - up),
            false => self.pan(part * all - left, 0.0),
        };
    }

    pub(super) fn bar_marks(&self, g: &Geometry, items: &mut Vec<Item>) {
        items.extend(
            g.bars()
                .into_iter()
                .flatten()
                .map(|rect| Item::Rect { rect, color: THUMB }),
        );
    }

    /// The rulers, with zero in the middle of the slide.
    pub(super) fn ruler_marks(&mut self, g: &Geometry, items: &mut Vec<Item>) {
        if !self.zoom.ruler {
            return;
        }
        let c = g.canvas;
        let chosen = self.selected_area();
        let (sw, sh) = self.editor.slide_size();
        let (gap, ticks, by) = steps(g.scale);
        let bar = |x: f32, y: f32, w: f32, h: f32, color: Color| Item::Rect {
            rect: Rect::new(x, y, w.max(0.0), h.max(0.0)),
            color,
        };
        let strip = g.strip;
        items.push(bar(strip, 0.0, c.x + c.w - strip, RULER, RULER_BACK));
        items.push(bar(strip, 0.0, RULER, c.y + c.h, RULER_BACK));
        for upright in [false, true] {
            // Along the ruler: where the canvas begins and ends, and where a
            // place on the slide is.
            let (from, to, zero) = match upright {
                false => (c.x, c.x + c.w, g.slide.x + sw / 2.0 * g.scale),
                true => (c.y, c.y + c.h, g.slide.y + sh / 2.0 * g.scale),
            };
            let stripe = |a: f32, b: f32, color: Color| {
                let (a, b) = (a.max(from), b.min(to));
                match upright {
                    false => bar(a, 3.0, b - a, RULER - 6.0, color),
                    true => bar(strip + 3.0, a, RULER - 6.0, b - a, color),
                }
            };
            let (s, size) = match upright {
                false => (g.slide.x, g.slide.w),
                true => (g.slide.y, g.slide.h),
            };
            items.push(stripe(s, s + size, RULER_SLIDE));
            if let Some(r) = chosen {
                let (a, long) = if upright { (r.y, r.h) } else { (r.x, r.w) };
                let a = s + a * g.scale;
                items.push(stripe(a, a + long * g.scale, RULER_CHOSEN));
            }
            let small = gap * g.scale / ticks as f32;
            let first = ((s.max(from) - zero) / small).ceil() as i32;
            let last = (((s + size).min(to) - zero) / small).floor() as i32;
            for i in first..=last {
                let at = zero + i as f32 * small;
                let n = i.unsigned_abs() as usize;
                if !n.is_multiple_of(ticks) {
                    let half = ticks.is_multiple_of(2) && n.is_multiple_of(ticks / 2);
                    let long = if half { 5.0 } else { 3.0 };
                    let middle = RULER / 2.0;
                    let (a, b) = (middle - long / 2.0, middle + long / 2.0);
                    let point = |v: f32| match upright {
                        false => Point::new(at, v),
                        true => Point::new(strip + v, at),
                    };
                    items.push(Item::Line {
                        from: point(a),
                        to: point(b),
                        width: 1.0,
                        color: TICK,
                    });
                    continue;
                }
                let label = ((n / ticks) as f32 * by).to_string();
                let shaped = self.editor.shaper().shape(&label, 9.0);
                let origin = match upright {
                    false => Point::new(at - shaped.width / 2.0, RULER / 2.0 + 3.2),
                    true => Point::new(strip + (RULER - shaped.width) / 2.0, at + 3.2),
                };
                items.push(Item::Glyphs {
                    origin,
                    size: 9.0,
                    color: DIGITS,
                    glyphs: shaped.glyphs,
                });
            }
        }
        items.push(bar(strip, 0.0, RULER, RULER, RULER_BACK));
    }

    /// The box around what is selected, slide pixels.
    fn selected_area(&mut self) -> Option<Rect> {
        let ids = self.editor.selected_shapes().to_vec();
        let scene = self.editor.scene(self.editor.current())?;
        let mut frames = ids.iter().filter_map(|id| Some(scene.shape(*id)?.frame));
        let first = frames.next()?;
        Some(frames.fold(first, |a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            let right = (a.x + a.w).max(b.x + b.w);
            let foot = (a.y + a.h).max(b.y + b.h);
            Rect::new(x, y, right - x, foot - y)
        }))
    }

    pub(super) fn fit_key(&mut self, _: &Fit, w: &mut Window, cx: &mut Context<Self>) {
        self.view_command(SlideViewCommand::Zoom(None), w, cx);
    }

    pub(super) fn ruler_key(&mut self, _: &ToggleRuler, w: &mut Window, cx: &mut Context<Self>) {
        self.view_command(SlideViewCommand::Ruler, w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoom(fixed: Option<f32>, x: f32, y: f32) -> Zoom {
        Zoom {
            fixed,
            at: Point::new(x, y),
            ..Zoom::default()
        }
    }

    #[test]
    fn fitted_is_as_without_zoom_and_leaves_room_for_the_rulers() {
        let plain = Geometry::new(1210.0, 500.0, 1280.0, 720.0);
        let fit = Geometry::zoomed(1210.0, 500.0, 1280.0, 720.0, &zoom(None, 0.0, 0.0));
        assert_eq!(plain, fit);
        let with = Zoom {
            ruler: true,
            ..Zoom::default()
        };
        let g = Geometry::zoomed(1210.0, 500.0, 1280.0, 720.0, &with);
        // 500 less the ruler of 18 and twice 28.
        assert!((g.scale - 426.0 / 720.0).abs() < 1e-5);
        assert!((g.slide.y - 46.0).abs() < 1e-3);
    }

    #[test]
    fn a_large_slide_scrolls_from_edge_to_edge() {
        // A canvas of 1000 x 500 and a slide of 2560 x 1440 pixels.
        let at = |x, y| Geometry::zoomed(1210.0, 500.0, 1280.0, 720.0, &zoom(Some(2.0), x, y));
        let g = at(0.0, 0.0);
        assert_eq!((g.slide.x, g.slide.y), (238.0, 28.0));
        assert_eq!(g.rest(), [0.0, 0.0, 1616.0, 996.0]);
        let g = at(1280.0, 720.0);
        assert_eq!(
            (g.slide.x + g.slide.w, g.slide.y + g.slide.h),
            (1182.0, 472.0)
        );
        assert_eq!(g.rest(), [1616.0, 996.0, 0.0, 0.0]);
        let g = at(640.0, 360.0);
        assert_eq!(g.middle(), Point::new(640.0, 360.0));
        let [across, along] = g.bars();
        let across = across.unwrap();
        assert!((across.x + across.w / 2.0 - (210.0 + 495.0)).abs() < 0.5);
        assert!(along.unwrap().h > 100.0);
        // One that fits stands in the middle and has no bars.
        let g = Geometry::zoomed(1210.0, 500.0, 1280.0, 720.0, &zoom(Some(0.25), 9.0, 9.0));
        assert_eq!(g.slide, Rect::new(550.0, 160.0, 320.0, 180.0));
        assert_eq!(g.bars(), [None, None]);
    }
}
