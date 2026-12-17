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
    MouseDownEvent, Pixels, Style, Window, WindowBounds, WindowOptions, actions, div, prelude::*,
    relative,
};

use crate::paint::Painter;
use crate::view::AppShaper;

pub const CONTEXT: &str = "SlideShow";

actions!(
    slide_show,
    [ShowNext, ShowPrev, ShowFirst, ShowLast, ShowExit]
);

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
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = (w / sw.max(1.0)).min(h / sh.max(1.0));
    (s, Point::new((w - sw * s) / 2.0, (h - sh * s) / 2.0))
}

/// What moving through the show did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Shows the slide at this index in the presentation.
    Slide(usize),
    /// The black "end of slide show" screen.
    End,
    /// Nothing left: the show window closes.
    Close,
}

/// Where the show is: the slides it steps through, in order, and its place
/// in them. Position `order.len()` is the black end screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nav {
    order: Vec<usize>,
    at: usize,
}

impl Nav {
    /// A show of `pres` starting at slide `from` (or the next slide shown).
    pub fn new(pres: &Presentation, from: usize) -> Nav {
        let order = shown(pres);
        let at = start_at(&order, from);
        Nav { order, at }
    }

    /// The slide index shown now, or `None` on the end screen.
    pub fn current(&self) -> Option<usize> {
        self.order.get(self.at).copied()
    }

    /// Slides the show passes through.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Whether the black end screen is showing.
    #[cfg(test)]
    pub fn ended(&self) -> bool {
        self.at >= self.order.len()
    }

    fn here(&self) -> Step {
        match self.current() {
            Some(i) => Step::Slide(i),
            None => Step::End,
        }
    }

    /// Forward one: to the next slide, then the end screen, then close.
    pub fn next(&mut self) -> Step {
        if self.at < self.order.len() {
            self.at += 1;
            return self.here();
        }
        Step::Close
    }

    /// Back one: from the end screen to the last slide, never before the first.
    pub fn prev(&mut self) -> Step {
        self.at = self.at.saturating_sub(1).min(self.order.len());
        self.here()
    }

    /// Home: the first slide shown.
    pub fn first(&mut self) -> Step {
        self.at = 0;
        self.here()
    }

    /// End: the last slide shown.
    pub fn last(&mut self) -> Step {
        self.at = self.order.len().saturating_sub(1);
        self.here()
    }
}

pub struct SlideShow {
    focus: FocusHandle,
    pres: Presentation,
    renderer: Renderer<AppShaper>,
    painter: Painter,
    nav: Nav,
    origin: gpui::Point<Pixels>,
}

/// Opens the show full screen from slide `from`.
pub fn open(pres: Presentation, from: usize, shaper: AppShaper, cx: &mut App) {
    let nav = Nav::new(&pres, from);
    let bounds = cx
        .primary_display()
        .map(|d| d.bounds())
        .unwrap_or_else(|| Bounds::centered(None, gpui::size(gpui::px(1280.), gpui::px(720.)), cx));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Fullscreen(bounds)),
        titlebar: None,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| SlideShow {
            focus: cx.focus_handle(),
            pres,
            renderer: Renderer::new(shaper),
            painter: Painter::new(crate::options::GlyphMode::Atlas),
            nav,
            origin: gpui::point(gpui::px(0.), gpui::px(0.)),
        });
        window.focus(&view.focus_handle(cx), cx);
        window.activate_window();
        view
    })
    .detach_and_log_err(cx);
}

impl SlideShow {
    fn apply(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Close => window.remove_window(),
            Step::Slide(_) | Step::End => cx.notify(),
        }
    }

    fn next(&mut self, _: &ShowNext, w: &mut Window, cx: &mut Context<Self>) {
        let step = self.nav.next();
        self.apply(step, w, cx);
    }
    fn prev(&mut self, _: &ShowPrev, w: &mut Window, cx: &mut Context<Self>) {
        let step = self.nav.prev();
        self.apply(step, w, cx);
    }
    fn first(&mut self, _: &ShowFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.nav.first();
        cx.notify();
    }
    fn last(&mut self, _: &ShowLast, _: &mut Window, cx: &mut Context<Self>) {
        self.nav.last();
        cx.notify();
    }
    fn exit(&mut self, _: &ShowExit, w: &mut Window, _: &mut Context<Self>) {
        w.remove_window();
    }

    fn click(&mut self, ev: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let step = if ev.button == MouseButton::Right {
            self.nav.prev()
        } else {
            self.nav.next()
        };
        self.apply(step, w, cx);
    }

    fn build(&mut self, bounds: Bounds<Pixels>) -> DisplayList {
        self.origin = bounds.origin;
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let mut items = vec![Item::Rect {
            rect: Rect::new(0.0, 0.0, w, h),
            color: Color(0x000000FF),
        }];
        match self
            .nav
            .current()
            .and_then(|i| self.pres.slide_ids().get(i).copied())
        {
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
                painter.paint(
                    list,
                    *origin,
                    renderer.shaper(),
                    Some(&pres.media),
                    window,
                    cx,
                );
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blank presentation with `n` slides, slide 1 hidden when `hide_1`.
    fn deck(n: usize, hide_1: bool) -> Presentation {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        let layout = *pres.layouts.keys().next().unwrap();
        for i in 1..n {
            let op = pres.add_slide(layout, i).unwrap();
            ed_model::history::Document::apply(&mut pres, &op).unwrap();
        }
        if hide_1 && n > 1 {
            let hide = ed_model::slide_ops::SlideOp::SetHidden {
                slide: pres.slide_ids()[1],
                hidden: true,
            };
            ed_model::history::Document::apply(&mut pres, &hide).unwrap();
        }
        pres
    }

    #[test]
    fn hidden_slides_are_skipped_and_the_start_moves_on() {
        let pres = deck(4, true);
        let order = shown(&pres);
        assert_eq!(order, vec![0, 2, 3]);
        // Shift+F5 on the hidden slide starts at the next one shown.
        assert_eq!(start_at(&order, 1), 1);
        assert_eq!(start_at(&order, 3), 2);
        assert_eq!(start_at(&order, 9), 3);
        assert_eq!(Nav::new(&pres, 1).current(), Some(2));
        assert_eq!(Nav::new(&pres, 0).current(), Some(0));
    }

    #[test]
    fn the_show_steps_forward_and_back_and_ends_on_black() {
        let pres = deck(4, true);
        let mut nav = Nav::new(&pres, 0);
        assert_eq!(nav.len(), 3);
        assert_eq!(nav.current(), Some(0));
        assert_eq!(nav.next(), Step::Slide(2));
        assert_eq!(nav.next(), Step::Slide(3));
        assert_eq!(nav.next(), Step::End);
        assert!(nav.ended());
        assert_eq!(nav.current(), None);
        // One more step past the end closes the show.
        assert_eq!(nav.next(), Step::Close);
        assert_eq!(nav.next(), Step::Close);
        // Back from the end screen returns to the last slide.
        assert_eq!(nav.prev(), Step::Slide(3));
        assert_eq!(nav.prev(), Step::Slide(2));
        assert_eq!(nav.prev(), Step::Slide(0));
        // Back at the first slide stays there.
        assert_eq!(nav.prev(), Step::Slide(0));
        assert_eq!(nav.current(), Some(0));
    }

    #[test]
    fn home_and_end_jump_to_the_first_and_last_slide_shown() {
        let pres = deck(4, true);
        let mut nav = Nav::new(&pres, 0);
        assert_eq!(nav.last(), Step::Slide(3));
        assert_eq!(nav.first(), Step::Slide(0));
        assert_eq!(nav.last(), Step::Slide(3));
        nav.next();
        assert!(nav.ended());
        assert_eq!(nav.first(), Step::Slide(0));
        nav.next();
        nav.next();
        nav.next();
        assert!(nav.ended());
        assert_eq!(nav.last(), Step::Slide(3));
    }

    #[test]
    fn an_empty_presentation_shows_the_end_screen_without_crashing() {
        let (mut pres, _) = ed_pptx::blank().unwrap();
        for id in pres.slide_ids().to_vec() {
            let op = ed_model::slide_ops::SlideOp::DeleteSlide { id };
            ed_model::history::Document::apply(&mut pres, &op).unwrap();
        }
        assert_eq!(pres.slide_ids().len(), 0);
        let mut nav = Nav::new(&pres, 0);
        assert!(nav.is_empty() && nav.ended());
        assert_eq!(nav.current(), None);
        assert_eq!(nav.prev(), Step::End);
        assert_eq!(nav.first(), Step::End);
        assert_eq!(nav.last(), Step::End);
        assert_eq!(nav.next(), Step::Close);
        // Shift+F5 with nothing shown.
        assert_eq!(
            Nav::new(&pres, 3),
            Nav {
                order: vec![],
                at: 0
            }
        );
    }

    #[test]
    fn every_show_key_is_bound() {
        let bindings = key_bindings();
        let bound = |action: &str, keys: &[&'static str]| {
            for k in keys {
                let want: String = gpui::Keystroke::parse(k)
                    .unwrap_or_else(|_| panic!("{k} is not a key"))
                    .unparse(gpui::OperatingSystem::Windows);
                let found = bindings.iter().any(|b| {
                    b.action().name() == action
                        && b.keystrokes()
                            .iter()
                            .map(|s| s.unparse(gpui::OperatingSystem::Windows))
                            .collect::<Vec<_>>()
                            == vec![want.clone()]
                });
                assert!(found, "{k} does not do {action}");
            }
        };
        bound(
            "slide_show::ShowNext",
            &["right", "down", "space", "enter", "pagedown"],
        );
        bound(
            "slide_show::ShowPrev",
            &["left", "up", "backspace", "pageup"],
        );
        bound("slide_show::ShowFirst", &["home"]);
        bound("slide_show::ShowLast", &["end"]);
        bound("slide_show::ShowExit", &["escape"]);
    }

    #[test]
    fn slides_are_fitted_and_centred() {
        // A 16:9 slide on a 4:3 screen: full width, bars above and below.
        let (s, o) = fit(1024.0, 768.0, 1280.0, 720.0);
        assert_eq!(s, 0.8);
        assert_eq!(o, Point::new(0.0, (768.0 - 576.0) / 2.0));
        // A window with no size yet still gives a usable, non-negative scale.
        let (s, o) = fit(0.0, 0.0, 1280.0, 720.0);
        assert!(s > 0.0 && o.x >= 0.0 && o.y >= 0.0);
    }
}
