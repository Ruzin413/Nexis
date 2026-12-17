//! The slide show: a full-screen window showing one slide at a time, fitted
//! on black. Hidden slides are skipped; animations and transitions are not
//! played. After the last slide a black screen says the show is over.

use ed_model::slides::Presentation;
use ed_render::{Color, DisplayList, Item, Point, Rect};
use ed_slides::Renderer;
use ed_text::Shaper;
use gpui::{
    App, AppContext, Bounds, ContentMask, Context, Element, ElementId, Entity, FocusHandle,
    Focusable, GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, Pixels, Style, Window, WindowBounds, WindowOptions, actions, div,
    prelude::*, relative,
};

use crate::paint::Painter;
use crate::view::AppShaper;

pub const CONTEXT: &str = "SlideShow";

actions!(slide_show, [ShowNext, ShowPrev, ShowFirst, ShowLast, ShowExit]);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut v = Vec::new();
    for k in ["right", "down", "space", "enter", "pagedown", "n"] {
        v.push(KeyBinding::new(k, ShowNext, c));
    }
    for k in ["left", "up", "backspace", "pageup", "p"] {
        v.push(KeyBinding::new(k, ShowPrev, c));
    }
    v.push(KeyBinding::new("home", ShowFirst, c));
    v.push(KeyBinding::new("end", ShowLast, c));
    v.push(KeyBinding::new("escape", ShowExit, c));
    v
}

/// The slides a show steps through: those not hidden, by index.
pub fn shown(pres: &Presentation) -> Vec<usize> {
    pres.slide_ids()
        .iter()
        .enumerate()
        .filter(|(_, id)| pres.slide(**id).is_some_and(|s| !s.hidden))
        .map(|(i, _)| i)
        .collect()
}

/// Where a show asked to start at slide `from` begins in `order`: that
/// slide, or the next one shown.
pub fn start_at(order: &[usize], from: usize) -> usize {
    order.iter().position(|&i| i >= from).unwrap_or(order.len())
}

/// The slide, fitted and centred in a `w` by `h` screen.
pub fn fit(w: f32, h: f32, sw: f32, sh: f32) -> (f32, Point) {
    let s = (w / sw.max(1.0)).min(h / sh.max(1.0));
    (s, Point::new((w - sw * s) / 2.0, (h - sh * s) / 2.0))
}

pub struct SlideShow {
    focus: FocusHandle,
    pres: Presentation,
    renderer: Renderer<AppShaper>,
    painter: Painter,
    order: Vec<usize>,
    /// Position in `order`; `order.len()` is the black end screen.
    at: usize,
    origin: gpui::Point<Pixels>,
}

/// Opens the show full screen from slide `from`.
pub fn open(pres: Presentation, from: usize, shaper: AppShaper, cx: &mut App) {
    let order = shown(&pres);
    let at = start_at(&order, from);
    let bounds = cx
        .primary_display()
        .map(|d| d.bounds())
        .unwrap_or_else(|| Bounds::centered(None, gpui::size(gpui::px(1280.), gpui::px(720.)), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Fullscreen(bounds)),
        titlebar: None,
        ..Default::default()
    };
    let _ = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| SlideShow {
            focus: cx.focus_handle(),
            pres,
            renderer: Renderer::new(shaper),
            painter: Painter::new(crate::options::GlyphMode::Atlas),
            order,
            at,
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        });
        window.focus(&view.focus_handle(cx), cx);
        window.activate_window();
        view
    });
}

impl SlideShow {
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.at as isize + by;
        if next > self.order.len() as isize {
            window.remove_window();
            return;
        }
        self.at = next.clamp(0, self.order.len() as isize) as usize;
        cx.notify();
    }

    fn next(&mut self, _: &ShowNext, w: &mut Window, cx: &mut Context<Self>) {
        self.step(1, w, cx);
    }
    fn prev(&mut self, _: &ShowPrev, w: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, w, cx);
    }
    fn first(&mut self, _: &ShowFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.at = 0;
        cx.notify();
    }
    fn last(&mut self, _: &ShowLast, _: &mut Window, cx: &mut Context<Self>) {
        self.at = self.order.len().saturating_sub(1);
        cx.notify();
    }
    fn exit(&mut self, _: &ShowExit, w: &mut Window, _: &mut Context<Self>) {
        w.remove_window();
    }

    fn click(&mut self, ev: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let by = if ev.button == MouseButton::Right { -1 } else { 1 };
        self.step(by, w, cx);
    }

    fn build(&mut self, bounds: Bounds<Pixels>) -> DisplayList {
        self.origin = bounds.origin;
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let mut items = vec![Item::Rect {
            rect: Rect::new(0.0, 0.0, w, h),
            color: Color(0x000000FF),
        }];
        match self.order.get(self.at).map(|i| self.pres.slide_ids()[*i]) {
            Some(id) => {
                let sw = ed_slides::px(self.pres.size.width);
                let sh = ed_slides::px(self.pres.size.height);
                let (s, origin) = fit(w, h, sw, sh);
                items.extend(
                    self.renderer
                        .display_list(&self.pres, id, s, origin, false, None)
                        .items,
                );
            }
            None => {
                let text = "End of slide show, click to exit.";
                let shaped = self.renderer.shaper().shape(text, 18.0);
                items.push(Item::Glyphs {
                    origin: Point::new((w - shaped.width) / 2.0, 40.0),
                    size: 18.0,
                    color: Color(0xFFFFFFFF),
                    glyphs: shaped.glyphs,
                });
            }
        }
        DisplayList { items }
    }
}

impl Focusable for SlideShow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SlideShow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::prev))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::exit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::click))
            .child(ShowElement { view: cx.entity() })
    }
}

struct ShowElement {
    view: Entity<SlideShow>,
}

impl Element for ShowElement {
    type RequestLayoutState = ();
    type PrepaintState = DisplayList;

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
        _: &mut Window,
        cx: &mut App,
    ) -> DisplayList {
        self.view.update(cx, |v, _| v.build(bounds))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        list: &mut DisplayList,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.view.update(cx, |v, cx| {
                let SlideShow {
                    painter,
                    renderer,
                    pres,
                    origin,
                    ..
                } = v;
                painter.paint(list, *origin, renderer.shaper(), Some(&pres.media), window, cx);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_slides_are_skipped_and_the_start_moves_on() {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        let layout = *pres.layouts.keys().next().unwrap();
        for i in 1..4 {
            let op = pres.add_slide(layout, i).unwrap();
            ed_model::history::Document::apply(&mut pres, &op).unwrap();
        }
        let hide = ed_model::slide_ops::SlideOp::SetHidden {
            slide: pres.slide_ids()[1],
            hidden: true,
        };
        ed_model::history::Document::apply(&mut pres, &hide).unwrap();
        let order = shown(&pres);
        assert_eq!(order, vec![0, 2, 3]);
        // Shift+F5 on the hidden slide starts at the next one shown.
        assert_eq!(start_at(&order, 1), 1);
        assert_eq!(start_at(&order, 3), 2);
        assert_eq!(start_at(&order, 9), 3);
    }

    #[test]
    fn slides_are_fitted_and_centred() {
        // A 16:9 slide on a 4:3 screen: full width, bars above and below.
        let (s, o) = fit(1024.0, 768.0, 1280.0, 720.0);
        assert_eq!(s, 0.8);
        assert_eq!(o, Point::new(0.0, (768.0 - 576.0) / 2.0));
    }
}
