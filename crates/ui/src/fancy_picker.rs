//! The galleries of Fancy Text: the looks of the letters, and the forms text
//! can be bent into. Each is a small picture of itself.

use std::rc::Rc;

use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{Piece, TextLine, bend};
use gpui::{
    Bounds, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    PathBuilder, Pixels, SharedString, Window, canvas, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};

use crate::actions::FancyPicture;
use crate::controls::muted;
use crate::names::Named;
use crate::theme::{self, rgb};

const COLUMNS: usize = 5;
pub(crate) const WIDE: f32 = 66.;
pub(crate) const HIGH: f32 = 54.;

#[derive(Clone)]
struct Part {
    path: Rc<Vec<PathCmd>>,
    /// Two colors go from the top to the bottom.
    colors: (u32, u32),
    alpha: u8,
    line: Option<f32>,
}

/// One picture to choose.
#[derive(Clone)]
pub struct Tile {
    name: SharedString,
    parts: Rc<Vec<Part>>,
}

/// The letter A, `h` high, with its foot at `at`.
pub(crate) fn letter_a(at: Point, h: f32) -> Vec<PathCmd> {
    let outer: [(f32, f32); 8] = [
        (0.0, 0.0),
        (0.36, -1.0),
        (0.58, -1.0),
        (0.94, 0.0),
        (0.73, 0.0),
        (0.65, -0.24),
        (0.29, -0.24),
        (0.21, 0.0),
    ];
    let hole = [(0.35, -0.42), (0.59, -0.42), (0.47, -0.8)];
    let mut out = Vec::new();
    for ring in [&outer[..], &hole[..]] {
        for (i, (x, y)) in ring.iter().enumerate() {
            let p = Point::new(at.x + x * h, at.y + y * h);
            out.push(match i {
                0 => PathCmd::MoveTo(p),
                _ => PathCmd::LineTo(p),
            });
        }
        out.push(PathCmd::Close);
    }
    out
}

/// Moves what sticks out of the frame inside, made smaller where it must be.
fn fit<'a>(paths: impl Iterator<Item = &'a mut Vec<PathCmd>>, frame: Rect) {
    let mut paths: Vec<_> = paths.collect();
    let (mut low, mut high) = (
        Point::new(f32::MAX, f32::MAX),
        Point::new(f32::MIN, f32::MIN),
    );
    for b in paths.iter().filter_map(|p| ed_render::path_bounds(p)) {
        low = Point::new(low.x.min(b.x), low.y.min(b.y));
        high = Point::new(high.x.max(b.x + b.w), high.y.max(b.y + b.h));
    }
    let (w, h) = (high.x - low.x, high.y - low.y);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let scale = (frame.w / w).min(frame.h / h).min(1.0);
    let place = |low: f32, size: f32, start: f32, room: f32| {
        if scale == 1.0 {
            low.min(start + room - size).max(start)
        } else {
            start + (room - size * scale) / 2.0
        }
    };
    let (x, y) = (
        place(low.x, w, frame.x, frame.w),
        place(low.y, h, frame.y, frame.h),
    );
    for c in paths.iter_mut().flat_map(|p| p.iter_mut()) {
        *c = c.map(|p| Point::new(x + (p.x - low.x) * scale, y + (p.y - low.y) * scale));
    }
}

impl Tile {
    /// The letter A in this look.
    pub fn style(p: &FancyPicture) -> Tile {
        let foot = Point::new(WIDE / 2.0 - 16.0, HIGH - 10.0);
        let path = Rc::new(letter_a(foot, 34.0));
        let mut parts = Vec::new();
        if let Some((color, alpha)) = p.shadow {
            let moved = Point::new(foot.x + 2.5, foot.y + 2.5);
            parts.push(Part {
                path: Rc::new(letter_a(moved, 34.0)),
                colors: (color, color),
                alpha,
                line: None,
            });
        }
        if let (Some(first), Some(last)) = (p.fill.first(), p.fill.last()) {
            parts.push(Part {
                path: path.clone(),
                colors: (*first, *last),
                alpha: 255,
                line: None,
            });
        }
        if let Some(color) = p.line {
            parts.push(Part {
                path,
                colors: (color, color),
                alpha: 255,
                line: Some(1.2),
            });
        }
        Tile {
            name: p.name.into(),
            parts: Rc::new(parts),
        }
    }

    /// Letters as bars, bent into this form.
    fn form(name: &str, warp: &ed_shapes::Geometry) -> Tile {
        let bar = |i: usize| {
            let (x, up) = (
                10.0 + 9.0 * i as f32,
                if i.is_multiple_of(2) { 14.0 } else { 9.0 },
            );
            let corners = [(x, 0.0), (x + 6.0, 0.0), (x + 6.0, -up), (x, -up)];
            let point = |(x, y): (f32, f32)| Point::new(x, HIGH / 2.0 + 5.0 + y);
            let mut cmds = vec![PathCmd::MoveTo(point(corners[0]))];
            cmds.extend(corners[1..].iter().map(|c| PathCmd::LineTo(point(*c))));
            cmds.push(PathCmd::Close);
            Piece {
                cmds,
                x: (x, x + 9.0),
                bends: false,
            }
        };
        let line = TextLine {
            pieces: (0..5).map(bar).collect(),
            baseline: HIGH / 2.0 + 5.0,
            descent: 0.0,
        };
        let frame = Rect::new(9.0, 9.0, WIDE - 18.0, HIGH - 18.0);
        let mut bent = bend(warp, frame, &[], &[line], 0.5);
        fit(bent.iter_mut().flatten(), frame);
        let part = |cmds| Part {
            path: Rc::new(cmds),
            colors: (theme::FOCUS, theme::FOCUS),
            alpha: 255,
            line: None,
        };
        Tile {
            name: form_name(name).into(),
            parts: Rc::new(bent.into_iter().flatten().map(part).collect()),
        }
    }

    pub(crate) fn picture(&self) -> impl IntoElement + use<> {
        let parts = self.parts.clone();
        let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            for p in parts.iter() {
                let b = match p.line {
                    Some(w) => PathBuilder::stroke(px(w)),
                    None => PathBuilder::fill(),
                };
                let Some(path) = crate::shape_picker::path(b, &p.path, bounds.origin) else {
                    continue;
                };
                let color = |c: u32| gpui::rgba(c << 8 | u32::from(p.alpha));
                let (from, to) = (color(p.colors.0), color(p.colors.1));
                if from == to {
                    window.paint_path(path, from);
                } else {
                    let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
                    window.paint_path(path, linear_gradient(180., from, to));
                }
            }
        };
        canvas(|_, _, _| (), draw).w(px(WIDE)).h(px(HIGH))
    }
}

/// "textArchUp" as "Arch Up".
fn form_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.strip_prefix("text").unwrap_or(name).chars() {
        if (c.is_uppercase() || c.is_ascii_digit()) && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// The names of the forms in the file, in the order of the gallery.
pub fn form_names() -> Vec<&'static str> {
    let names = ed_shapes::warp_names().filter(|n| *n != "textNoShape");
    names.filter(|n| ed_shapes::warp(n).is_some()).collect()
}

/// All forms by their names in the file.
pub fn forms() -> Vec<(&'static str, Tile)> {
    let names = form_names().into_iter();
    names
        .filter_map(|n| Some((n, Tile::form(n, ed_shapes::warp(n)?))))
        .collect()
}

/// Which one was chosen; `None` for the entry above them.
pub struct Chosen(pub Option<usize>);

pub struct FancyPicker {
    focus: FocusHandle,
    tiles: Vec<Tile>,
    /// What takes it off again.
    none: Option<&'static str>,
    now: Option<usize>,
    at: usize,
    /// The keyboard was used: the marked one shows.
    marked: bool,
}

impl EventEmitter<Chosen> for FancyPicker {}
impl EventEmitter<DismissEvent> for FancyPicker {}

impl Focusable for FancyPicker {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FancyPicker {
    pub fn new(
        tiles: Vec<Tile>,
        none: Option<&'static str>,
        now: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus: cx.focus_handle(),
            tiles,
            none,
            now,
            at: now.unwrap_or(0),
            marked: false,
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let step = match e.keystroke.key.as_str() {
            "escape" => return cx.emit(DismissEvent),
            "enter" | "space" => return cx.emit(Chosen(Some(self.at))),
            "left" => -1,
            "right" => 1,
            "up" => -(COLUMNS as isize),
            "down" => COLUMNS as isize,
            _ => return,
        };
        if self.marked {
            let to = self.at as isize + step;
            if (0..self.tiles.len() as isize).contains(&to) {
                self.at = to as usize;
            }
        }
        self.marked = true;
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for FancyPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tile = |(i, t): (usize, &Tile)| {
            let on = self.now == Some(i) || self.marked && self.at == i;
            div()
                .id(("fancy", i))
                .named(t.name.clone())
                .flex_none()
                .rounded_sm()
                .border_1()
                .border_color(rgb(if on { theme::FOCUS } else { theme::PANEL }))
                .bg(rgb(0xF4_F4F4))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::MUTED)))
                .tooltip(crate::shell::ribbon::tip(t.name.clone(), "", ""))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(t.picture())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Chosen(Some(i)))))
        };
        let tiles: Vec<_> = self.tiles.iter().enumerate().map(tile).collect();
        let none = self.none.map(|name| {
            div()
                .id("fancy-none")
                .named(name)
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(muted(SharedString::from(name)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Chosen(None))))
        });
        div()
            .id("fancy-picker")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w(px(COLUMNS as f32 * (WIDE + 6.) + 24.))
            .max_h(px(420.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .children(none)
            .child(div().flex().flex_wrap().gap_1().children(tiles))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_have_plain_names_and_pictures_in_their_tiles() {
        assert_eq!(form_name("textArchUp"), "Arch Up");
        assert_eq!(form_name("textWave4"), "Wave 4");
        let all = forms();
        assert!(all.len() >= 39);
        for (name, t) in all {
            for p in t.parts.iter() {
                let b = ed_render::path_bounds(&p.path).unwrap();
                let inside = b.x >= 0.0 && b.y >= 0.0 && b.x + b.w <= WIDE && b.y + b.h <= HIGH;
                assert!(inside, "{name} {b:?}");
            }
        }
    }
}
