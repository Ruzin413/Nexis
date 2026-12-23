//! The gallery of diagrams, each as a small picture of itself.

use std::rc::Rc;

use ed_render::{PathCmd, Point, Rect};
use ed_shapes::{Diagram, DiagramGroup, DiagramShape, Entry, Fill, Paint, diagram};
use gpui::{
    Bounds, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    PathBuilder, Pixels, SharedString, Window, canvas, div, prelude::*, px,
};

use crate::controls::muted;
use crate::names::Named;
use crate::theme::{self, rgb};

const COLUMNS: usize = 4;
const WIDE: f32 = 92.;
const HIGH: f32 = 62.;
const MARGIN: f32 = 6.;

/// A diagram as it looks with a list of this form, without the text.
#[derive(Clone)]
pub struct Preview {
    pub kind: Diagram,
    parts: Rc<Vec<Part>>,
}

struct Part {
    path: Vec<PathCmd>,
    color: u32,
    /// The width of the line; without one it is filled.
    line: Option<f32>,
}

/// Part `k` of the accent colour, the rest white.
fn tint(k: f32) -> u32 {
    let mix = |shift: u32| {
        let v = ((theme::FOCUS >> shift) & 0xFF) as f32;
        ((255.0 + (v - 255.0) * k).round() as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// Where a point of a shape is, turned and mirrored as the shape says.
fn placed(s: &DiagramShape, p: Point) -> Point {
    let f = s.frame;
    let (x, y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
    let (sin, cos) = s.turn.to_radians().sin_cos();
    let down = if s.flip_v { y - p.y } else { p.y - y };
    let right = p.x - x;
    Point::new(x + right * cos - down * sin, y + right * sin + down * cos)
}

impl Preview {
    pub fn new(kind: Diagram, entries: &[Entry]) -> Self {
        let frame = Rect::new(MARGIN, MARGIN, WIDE - 2.0 * MARGIN, HIGH - 2.0 * MARGIN);
        let mut parts = Vec::new();
        for s in diagram(kind, entries, frame, &|_, size, _| (size, size)) {
            let Some(g) = ed_shapes::preset(s.preset) else {
                continue;
            };
            let (color, line) = match s.paint {
                Paint::Strong => (tint(1.0), None),
                Paint::Light => (tint(0.3), None),
                Paint::Clear => (tint(0.5), None),
                Paint::Arrow => (tint(0.55), None),
                Paint::Framed | Paint::Line => (tint(0.8), Some(1.0)),
                Paint::Bare => (0xB0_B0B0, None),
                Paint::Over => (0xFF_FFFF, None),
            };
            if matches!(s.paint, Paint::Bare | Paint::Over) {
                // Text with nothing around it: a stroke where it stands.
                let f = s.frame;
                let (w, y) = (f.w.min(18.0) * 0.7, f.y + f.h / 2.0);
                let x = f.x + (f.w - w) / 2.0;
                parts.push(Part {
                    path: vec![
                        PathCmd::MoveTo(Point::new(x, y)),
                        PathCmd::LineTo(Point::new(x + w, y)),
                    ],
                    color,
                    line: Some(1.5),
                });
                continue;
            }
            let to = |p: Point| placed(&s, p);
            for o in g.outlines(s.frame, &s.adjusts) {
                if line.is_none() && o.fill == Fill::None {
                    continue;
                }
                let path = o.cmds.iter().map(|c| match *c {
                    PathCmd::MoveTo(p) => PathCmd::MoveTo(to(p)),
                    PathCmd::LineTo(p) => PathCmd::LineTo(to(p)),
                    PathCmd::QuadTo(a, p) => PathCmd::QuadTo(to(a), to(p)),
                    PathCmd::CubicTo(a, b, p) => PathCmd::CubicTo(to(a), to(b), to(p)),
                    PathCmd::Close => PathCmd::Close,
                });
                parts.push(Part {
                    path: path.collect(),
                    color,
                    line,
                });
            }
        }
        Self {
            kind,
            parts: Rc::new(parts),
        }
    }

    /// Every diagram with a list that shows what it is good for.
    pub fn all() -> Vec<Preview> {
        Diagram::all()
            .map(|kind| Preview::new(kind, &sample(kind)))
            .collect()
    }

    fn picture(&self) -> impl IntoElement + use<> {
        let parts = self.parts.clone();
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                for p in parts.iter() {
                    let b = match p.line {
                        Some(w) => PathBuilder::stroke(px(w)),
                        None => PathBuilder::fill(),
                    };
                    if let Some(path) = crate::shape_picker::path(b, &p.path, bounds.origin) {
                        window.paint_path(path, rgb(p.color));
                    }
                }
            },
        )
        .w(px(WIDE))
        .h(px(HIGH))
    }

    /// The picture to click on.
    pub fn tile(&self, on: bool) -> gpui::Stateful<gpui::Div> {
        div()
            .id(("diagram", self.kind as usize))
            .named(self.kind.label())
            .flex_none()
            .rounded_sm()
            .border_1()
            .border_color(rgb(if on { theme::FOCUS } else { theme::PANEL }))
            .bg(rgb(0xFF_FFFF))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(theme::MUTED)))
            .tooltip(crate::shell::ribbon::tip(
                self.kind.label(),
                "",
                self.kind.purpose(),
            ))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(self.picture())
    }
}

fn sample(kind: Diagram) -> Vec<Entry> {
    let levels: &[u8] = match kind {
        Diagram::Columns | Diagram::TitledRows => &[0, 1, 1, 0, 1, 1, 0, 1, 1],
        Diagram::Tree | Diagram::SideTree => &[0, 1, 2, 2, 1, 2, 2],
        Diagram::Balance => &[0, 1, 1, 0, 1],
        Diagram::Radial | Diagram::Ring | Diagram::Cycle => &[0, 0, 0, 0, 0],
        Diagram::Blocks => &[0, 0, 0, 0, 0, 0],
        Diagram::Overlap => &[0, 0, 0],
        _ => &[0, 0, 0, 0],
    };
    let entry = |level: &u8| Entry {
        text: "x".into(),
        level: *level,
    };
    levels.iter().map(entry).collect()
}

/// The diagram that was chosen.
pub struct Chosen(pub Diagram);

pub struct DiagramPicker {
    focus: FocusHandle,
    groups: Vec<(&'static str, Vec<Preview>)>,
    /// Counted over all groups.
    at: usize,
    /// The keyboard was used: the marked one shows.
    marked: bool,
}

impl EventEmitter<Chosen> for DiagramPicker {}
impl EventEmitter<DismissEvent> for DiagramPicker {}

impl Focusable for DiagramPicker {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiagramPicker {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let all = Preview::all();
        let of = |g: DiagramGroup| {
            let own = all.iter().filter(|p| p.kind.group() == g).cloned();
            (g.label(), own.collect())
        };
        Self {
            focus: cx.focus_handle(),
            groups: DiagramGroup::ALL.into_iter().map(of).collect(),
            at: 0,
            marked: false,
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count: usize = self.groups.iter().map(|g| g.1.len()).sum();
        let step = match e.keystroke.key.as_str() {
            "escape" => return cx.emit(DismissEvent),
            "enter" | "space" => {
                let kind = self.groups.iter().flat_map(|g| &g.1).nth(self.at);
                if let Some(p) = kind {
                    cx.emit(Chosen(p.kind));
                }
                0
            }
            "left" | "up" => -1,
            "right" | "down" if self.marked => 1,
            "right" | "down" => 0,
            _ => return,
        };
        self.marked = true;
        self.at = self
            .at
            .saturating_add_signed(step)
            .min(count.saturating_sub(1));
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for DiagramPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut i = 0;
        let mut groups = Vec::new();
        for (name, all) in &self.groups {
            let mut tiles = Vec::new();
            for p in all {
                let (kind, on) = (p.kind, self.marked && i == self.at);
                i += 1;
                tiles.push(
                    p.tile(on)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Chosen(kind)))),
                );
            }
            groups.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(muted(SharedString::from(*name)))
                    .child(div().flex().flex_wrap().gap_1().children(tiles)),
            );
        }
        div()
            .id("diagrams")
            .key_context("DiagramPicker")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .w(px((WIDE + 6.) * COLUMNS as f32 + 26.))
            .max_h(px(560.))
            .overflow_y_scroll()
            .text_size(px(13.))
            .text_color(rgb(theme::TEXT))
            .children(groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_diagram_has_a_picture_inside_its_tile() {
        let all = Preview::all();
        assert_eq!(all.len(), 20);
        for p in &all {
            assert!(!p.parts.is_empty(), "{}", p.kind.name());
            for part in p.parts.iter() {
                let b = ed_render::path_bounds(&part.path).unwrap();
                let inside = b.x > -1.0 && b.y > -1.0;
                let inside = inside && b.x + b.w < WIDE + 1.0 && b.y + b.h < HIGH + 1.0;
                assert!(inside, "{}: {b:?}", p.kind.name());
            }
        }
    }
}
