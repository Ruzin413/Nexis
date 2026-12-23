//! Pictures of equations for the galleries. The app knows the fonts and draws
//! them; here they are only shown.

use std::rc::Rc;

use ed_render::PathCmd;
use gpui::{
    AnyElement, App, Bounds, Global, PathBuilder, Pixels, Window, canvas, div, prelude::*, px,
};

use crate::theme::{self, rgb};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub path: Vec<PathCmd>,
    /// The width of the line; without one it is filled.
    pub line: Option<f32>,
    /// A place to fill in.
    pub empty: bool,
}

/// An equation with its left and upper corner at 0, 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub parts: Vec<Part>,
    pub width: f32,
    pub height: f32,
}

/// Draws an equation of the linear form in letters of a size, no larger than
/// a room.
type Draw = dyn Fn(&str, f32, (f32, f32)) -> Option<Rc<Picture>>;

struct Art(Rc<Draw>);

impl Global for Art {}

pub fn set_art(
    draw: impl Fn(&str, f32, (f32, f32)) -> Option<Rc<Picture>> + 'static,
    cx: &mut App,
) {
    cx.set_global(Art(Rc::new(draw)));
}

/// The picture of an equation in the middle of a box, or its text where there
/// is no font for it.
pub(crate) fn picture(
    linear: &'static str,
    size: f32,
    (wide, high): (f32, f32),
    cx: &App,
) -> impl Fn() -> AnyElement + use<> {
    let art = cx.try_global::<Art>();
    let art = art.and_then(|a| (a.0)(linear, size, (wide, high)));
    move || {
        let frame = div()
            .w(px(wide))
            .h(px(high))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        let Some(art) = art.clone() else {
            return frame.text_size(px(12.)).child(linear).into_any_element();
        };
        let (w, h) = (art.width, art.height);
        let draw = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            for p in &art.parts {
                let b = match p.line {
                    Some(w) => PathBuilder::stroke(px(w)),
                    None => PathBuilder::fill(),
                };
                let color = if p.empty { theme::MUTED } else { theme::TEXT };
                if let Some(path) = crate::shape_picker::path(b, &p.path, bounds.origin) {
                    window.paint_path(path, rgb(color));
                }
            }
        };
        let inside = canvas(|_, _, _| (), draw).w(px(w)).h(px(h)).flex_none();
        frame.child(inside).into_any_element()
    }
}
