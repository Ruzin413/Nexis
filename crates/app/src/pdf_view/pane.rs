//! The pages in the window: one element that places drawn parts, marks and
//! scroll bars, and the mouse on them.

use std::sync::Arc;

use ed_ui::theme::{self, rgb};
use gpui::{
    App, Bounds, ContentMask, Context, Corners, CursorStyle, DispatchPhase, Element, ElementId,
    Entity, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage,
    ScrollDelta, ScrollEvent, Style, Window, fill, point, prelude::*, px, relative, rgba, size,
};

use super::draw::TILE;
use super::{Drag, Hover, PdfView, WHEEL_LINE};

/// Marks lie over the page, so that they show on pictures too.
const SELECTED: u32 = 0x2a7fff4d;
const MATCH: u32 = 0xffd4006b;
const MATCH_SHOWN: u32 = 0xff7a008c;
const BAR: f32 = 12.0;
const BAR_MIN: f32 = 32.0;

struct PageFrame {
    bounds: Bounds<Pixels>,
    images: Vec<(Bounds<Pixels>, Arc<RenderImage>)>,
    marks: Vec<(Bounds<Pixels>, u32)>,
}

/// A scroll bar: its thumb, and how far along its track it can move.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bar {
    track: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
}

/// Start and length of a thumb on a track `track` long, for a view of
/// `view` on `all`, scrolled by `at`.
fn thumb(track: f32, view: f64, all: f64, at: f64) -> Option<(f32, f32)> {
    if all <= view + 0.5 || track <= BAR_MIN {
        return None;
    }
    let length = ((f64::from(track) * view / all) as f32).max(BAR_MIN);
    let start = (f64::from(track - length) * at / (all - view)) as f32;
    Some((start, length))
}

impl PdfView {
    fn bar(&self, down: bool) -> Option<Bar> {
        let open = self.open.as_ref()?;
        let area = self.area;
        let (width, height) = (area.size.width.as_f32(), area.size.height.as_f32());
        let all = f64::from(open.column.width(open.zoom));
        let across = thumb(width - BAR, f64::from(width), all, f64::from(open.x));
        if down {
            let track = height - if across.is_some() { BAR } else { 0.0 };
            let all = open.column.height(open.zoom);
            let (start, length) = thumb(track, f64::from(height), all, open.y)?;
            let corner = point(area.right() - px(BAR), area.top());
            Some(Bar {
                track: Bounds::new(corner, size(px(BAR), px(track))),
                thumb: Bounds::new(
                    corner + point(px(2.0), px(start)),
                    size(px(BAR - 4.0), px(length)),
                ),
            })
        } else {
            let (start, length) = across?;
            let corner = point(area.left(), area.bottom() - px(BAR));
            Some(Bar {
                track: Bounds::new(corner, size(px(width - BAR), px(BAR))),
                thumb: Bounds::new(
                    corner + point(px(start), px(2.0)),
                    size(px(length), px(BAR - 4.0)),
                ),
            })
        }
    }

    /// The scroll bar at a point, and how far from its thumb's start that
    /// is. Beside the thumb, the thumb comes to the mouse by its middle.
    pub(super) fn bar_at(&self, at: Point<Pixels>) -> Option<(bool, f32)> {
        [true, false].into_iter().find_map(|down| {
            let bar = self.bar(down).filter(|bar| bar.track.contains(&at))?;
            let along = |p: Point<Pixels>| if down { p.y } else { p.x }.as_f32();
            let from = along(at) - along(bar.thumb.origin);
            let length = if down {
                bar.thumb.size.height
            } else {
                bar.thumb.size.width
            };
            let on = (0.0..length.as_f32()).contains(&from);
            Some((down, if on { from } else { length.as_f32() / 2.0 }))
        })
    }

    pub(super) fn drag_bar(&mut self, at: Point<Pixels>, down: bool, grip: f32) {
        let (Some(bar), area) = (self.bar(down), self.area) else {
            return;
        };
        let Some(open) = &mut self.open else {
            return;
        };
        open.goal = None;
        open.pinned = None;
        if down {
            let room = (bar.track.size.height - bar.thumb.size.height).as_f32();
            let start = (at.y - bar.track.top()).as_f32() - grip;
            let y = f64::from(start / room) * open.max_y(&area);
            open.up = y < open.y;
            open.y = y;
        } else {
            let room = (bar.track.size.width - bar.thumb.size.width).as_f32();
            let start = (at.x - bar.track.left()).as_f32() - grip;
            open.x = start / room * open.max_x(&area);
        }
        open.clamp(&area);
    }

    pub(super) fn wheel(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let by = ev.delta.pixel_delta(px(WHEEL_LINE));
        if ev.modifiers.control {
            if let Some(open) = &self.open
                && by.y != px(0.0)
            {
                let zoom = open.zoom * (by.y.as_f32() / 480.0).exp();
                self.zoom_at(zoom, ev.position, cx);
                self.settle_later(cx);
            }
            return;
        }
        // A plain wheel has steps; a touchpad is smooth by itself.
        let glide = matches!(ev.delta, ScrollDelta::Lines(_));
        let (mut x, mut y) = (by.x.as_f32(), by.y.as_f32());
        if ev.modifiers.shift && x == 0.0 {
            (x, y) = (y, 0.0);
        }
        if x != 0.0
            && let Some(open) = &mut self.open
        {
            open.x -= x;
            open.clamp(&self.area);
            cx.notify();
        }
        if y != 0.0 {
            self.scroll_by(-f64::from(y), glide, cx);
        }
    }

    /// Everything that shows of the pages. Positions are whole device
    /// pixels, so that drawn text stays sharp.
    fn pages(&mut self) -> Vec<PageFrame> {
        let view = self.in_view();
        let (area, dense) = (self.area, self.dense);
        let Some(open) = &mut self.open else {
            return Vec::new();
        };
        let (width, height) = (
            area.size.width.as_f32(),
            f64::from(area.size.height.as_f32()),
        );
        let s = open.px();
        let scale = (s * dense).to_bits();
        let snap = |v: Pixels| px((v.as_f32() * dense).round() / dense);
        let mut out = Vec::new();
        for page in view {
            let Some((grid, columns, rows)) =
                open.part_of(page, &area, open.y, open.y + height, dense)
            else {
                continue;
            };
            let left = px(open.column.left(page, open.zoom, width, open.x));
            let top = px((open.column.top(page, open.zoom) - open.y) as f32);
            let corner = point(snap(area.left() + left), snap(area.top() + top));
            let device = |v: usize| px(v as f32 / dense);
            let bounds = Bounds::new(corner, size(device(grid.width), device(grid.height)));
            let mut now = Vec::new();
            let mut missing = false;
            for row in rows {
                for column in columns.clone() {
                    let part = grid.area(column, row);
                    let key = super::Key {
                        page,
                        scale,
                        column,
                        row,
                    };
                    match open.pages.take(&key) {
                        Some(image) => now.push((
                            Bounds::new(
                                corner + point(device(column * TILE), device(row * TILE)),
                                size(device(part.width), device(part.height)),
                            ),
                            image,
                        )),
                        None => missing = true,
                    }
                }
            }
            let mut images = Vec::new();
            if missing {
                // What was drawn for another zoom, stretched, until the
                // right parts are there.
                let (w, h) = open.column.size(page);
                if let Some((key, _)) = open.thumb_key(page, dense)
                    && let Some(image) = open.thumbs.take(&key)
                {
                    images.push((bounds, image));
                }
                for (key, image) in open.pages.others(page, scale) {
                    let old = super::Grid::new(w, h, f32::from_bits(key.scale));
                    let part = old.area(key.column, key.row);
                    let (fx, fy) = (
                        bounds.size.width / old.width as f32,
                        bounds.size.height / old.height as f32,
                    );
                    images.push((
                        Bounds::new(
                            corner + point(fx * part.left as f32, fy * part.top as f32),
                            size(fx * part.width as f32, fy * part.height as f32),
                        ),
                        image,
                    ));
                }
            }
            images.append(&mut now);
            let mut marks = Vec::new();
            if let Some(info) = open.info(page) {
                let mut mark = |rect: ed_render::Rect, color: u32| {
                    let at = corner + point(px(rect.x * s), px(rect.y * s));
                    let mark = Bounds::new(at, size(px(rect.w * s), px(rect.h * s)));
                    // A page can have thousands of matches.
                    if mark.intersects(&area) {
                        marks.push((mark, color));
                    }
                };
                let current = open.search.current();
                for (i, found) in open.search.on(page).iter().enumerate() {
                    let color = if current == Some((page, i)) {
                        MATCH_SHOWN
                    } else {
                        MATCH
                    };
                    info.words
                        .rects(found.clone())
                        .into_iter()
                        .for_each(|r| mark(r, color));
                }
                if let Some(range) = open.selected(page) {
                    info.words
                        .rects(range)
                        .into_iter()
                        .for_each(|r| mark(r, SELECTED));
                }
            }
            out.push(PageFrame {
                bounds,
                images,
                marks,
            });
        }
        out
    }

    fn cursor(&self) -> CursorStyle {
        match (&self.drag, self.hover) {
            (Some(Drag::Bar { .. }), _) => CursorStyle::Arrow,
            (Some(Drag::Select { moved: true, .. }), _) => CursorStyle::IBeam,
            (_, Hover::Link(..)) => CursorStyle::PointingHand,
            (_, Hover::Text) => CursorStyle::IBeam,
            _ => CursorStyle::Arrow,
        }
    }

    fn mouse_moved(&mut self, at: Point<Pixels>, over: bool, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            self.drag_to(at, cx);
            return;
        }
        let hover = if over && self.bar_at(at).is_none() {
            self.hover_at(at)
        } else {
            Hover::Nothing
        };
        if hover != self.hover {
            self.hover = hover;
            cx.notify();
        }
    }
}

pub(super) struct Pages {
    pub view: Entity<PdfView>,
}

pub(super) struct Laid {
    pages: Vec<PageFrame>,
    bars: [Option<Bar>; 2],
    hitbox: Hitbox,
    more: bool,
}

impl IntoElement for Pages {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Pages {
    type RequestLayoutState = ();
    type PrepaintState = Laid;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Laid {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.view.update(cx, |view, cx| {
            let before = view.state();
            let more = view.frame(bounds, window, cx);
            // The first layout chooses the zoom, and a new size may change
            // it: the bar hears of it after this frame.
            if view.state() != before {
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            Laid {
                pages: view.pages(),
                bars: [view.bar(true), view.bar(false)],
                hitbox,
                more,
            }
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(self.view.read(cx).cursor(), &laid.hitbox);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(bounds, rgb(theme::CANVAS)));
            for page in &laid.pages {
                let edge = page.bounds.dilate(px(1.0));
                window.paint_quad(fill(edge, rgba(0x00000030)));
                // Paper is white in the dark look too.
                window.paint_quad(fill(page.bounds, gpui::rgb(0xffffff)));
                for (at, image) in &page.images {
                    let _ =
                        window.paint_image(*at, *at, Corners::default(), image.clone(), 0, false);
                }
                for (at, color) in &page.marks {
                    window.paint_quad(fill(*at, rgba(*color)));
                }
            }
            for bar in laid.bars.iter().flatten() {
                window.paint_quad(fill(bar.track, rgb(theme::CANVAS)));
                let thumb = fill(bar.thumb, rgba(0x808080b0));
                window.paint_quad(thumb.corner_radii(px(4.0)));
            }
        });
        let (view, hitbox) = (self.view.clone(), laid.hitbox.clone());
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let over = hitbox.is_hovered(window);
                view.update(cx, |view, cx| view.mouse_moved(ev.position, over, cx));
            }
        });
        let (view, hitbox) = (self.view.clone(), laid.hitbox.clone());
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            view.update(cx, |view, cx| match ev.button {
                MouseButton::Left => {
                    window.focus(&view.focus, cx);
                    view.press(ev.position, ev.click_count, ev.modifiers.shift, cx);
                }
                MouseButton::Navigate(way) => {
                    view.step_back(way == gpui::NavigationDirection::Back, cx);
                }
                _ => {}
            });
        });
        // Wherever the button is let go.
        let view = self.view.clone();
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && ev.button == MouseButton::Left
                && view.read(cx).drag.is_some()
            {
                view.update(cx, |view, cx| view.release(ev.position, cx));
            }
        });
        let bench = self.view.update(cx, |view, cx| view.count_frame(cx));
        if laid.more || bench {
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumb_shows_how_much_and_where() {
        assert_eq!(thumb(500.0, 500.0, 400.0, 0.0), None);
        assert_eq!(thumb(500.0, 500.0, 1000.0, 0.0), Some((0.0, 250.0)));
        assert_eq!(thumb(500.0, 500.0, 1000.0, 500.0), Some((250.0, 250.0)));
        // A very long file keeps a thumb that can be grabbed.
        let (start, length) = thumb(500.0, 500.0, 1e7, 1e7 - 500.0).unwrap();
        assert_eq!(length, BAR_MIN);
        assert_eq!(start + length, 500.0);
    }
}
