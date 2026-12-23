//! The pane at the right of the page, for comments, changes, styles, the
//! selection and so on. It shares its place with the chat: when several are
//! open, tabs over them say which one is seen.
//!
//! ```ignore
//! pane::show(Pane::new("styles", "Styles", "type", view), window, cx);
//! pane::toggle(..); pane::is_shown("styles", window, cx); pane::hide("styles", window, cx);
//! ```
//!
//! The view of a pane draws only what is in it, over the whole width given;
//! the frame, title and cross are drawn here. F6 goes from the page to the
//! pane and back, and Esc in the pane goes back to the page.
//!
//! A window holds a document, a spreadsheet and a presentation: a pane belongs
//! to the one that was seen when it was opened, and goes when another file
//! takes its place.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, Bounds, Context, Entity, FocusHandle, Focusable, Global, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, SharedString, Window, WindowId, canvas,
    div, prelude::*, px,
};

use crate::controls::icon_button;
use crate::habits::{self, habits};
use crate::icons::icon;
use crate::names::Named;
use crate::shell::Kind;
use crate::theme::{self, rgb};

const NARROWEST: f32 = 240.;
const WIDEST: f32 = 640.;
/// The page keeps at least this much.
const PAGE: f32 = 360.;

type Closed = Rc<dyn Fn(&mut Window, &mut App)>;

/// Something to show beside the page.
#[derive(Clone)]
pub struct Pane {
    id: &'static str,
    title: SharedString,
    icon: SharedString,
    view: AnyView,
    focus: FocusHandle,
    closed: Option<Closed>,
}

impl Pane {
    /// `id` is the name to ask for it later. The keyboard goes to where the
    /// view's own [`Focusable`] says.
    pub fn new<V: Render + Focusable>(
        id: &'static str,
        title: impl Into<SharedString>,
        icon: impl Into<SharedString>,
        view: Entity<V>,
        cx: &App,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            icon: icon.into(),
            focus: view.focus_handle(cx),
            view: view.into(),
            closed: None,
        }
    }

    /// Called when the user closes it.
    pub fn on_close(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.closed = Some(Rc::new(f));
        self
    }
}

#[derive(Default)]
struct Panes {
    list: Vec<Pane>,
    seen: Option<&'static str>,
}

/// The panes of a window.
pub struct Side {
    kind: Kind,
    /// Of every kind of file, with the pane that is seen; `None`: the chat,
    /// if it is open.
    files: HashMap<Kind, Panes>,
    width: f32,
    bounds: Bounds<Pixels>,
    dragging: bool,
}

#[derive(Default)]
struct Sides(HashMap<WindowId, Entity<Side>>);

impl Global for Sides {}

/// The panes of this window.
pub fn side(window: &Window, cx: &mut App) -> Entity<Side> {
    let id = window.window_handle().window_id();
    if let Some(side) = cx.default_global::<Sides>().0.get(&id) {
        return side.clone();
    }
    let width = habits(cx).side_width;
    let side = cx.new(|_| Side {
        kind: Kind::Word,
        files: HashMap::new(),
        width,
        bounds: Bounds::default(),
        dragging: false,
    });
    let open: Vec<_> = cx.windows().iter().map(|w| w.window_id()).collect();
    let sides = &mut cx.default_global::<Sides>().0;
    sides.retain(|w, _| open.contains(w));
    sides.insert(id, side.clone());
    side
}

/// Opens a pane, or brings it to the front, without taking the keyboard from
/// the page.
pub fn show(pane: Pane, window: &Window, cx: &mut App) {
    side(window, cx).update(cx, |side, cx| {
        let panes = side.files.entry(side.kind).or_default();
        panes.seen = Some(pane.id);
        match panes.list.iter_mut().find(|p| p.id == pane.id) {
            Some(old) => *old = pane,
            None => panes.list.push(pane),
        }
        cx.notify();
    });
}

/// Closes a pane; the one beside it is seen then.
pub fn hide(id: &str, window: &Window, cx: &mut App) {
    side(window, cx).update(cx, |side, cx| side.remove(id, cx));
}

/// Whether a pane is seen now: a button for it is pressed in then.
pub fn is_shown(id: &str, window: &Window, cx: &mut App) -> bool {
    side(window, cx).read(cx).seen() == Some(id)
}

/// Closes the pane when it is seen and opens it otherwise.
/// The pane in front, if it is not the chat.
pub(crate) fn seen(window: &Window, cx: &mut App) -> Option<&'static str> {
    let side = side(window, cx).read(cx);
    side.files.get(&side.kind).and_then(|panes| panes.seen)
}

pub fn toggle(
    id: &'static str,
    make: impl FnOnce(&mut Window, &mut App) -> Pane,
    window: &mut Window,
    cx: &mut App,
) {
    if is_shown(id, window, cx) {
        hide(id, window, cx);
    } else {
        let pane = make(window, cx);
        show(pane, window, cx);
    }
}

/// Puts the keyboard into a pane that is open.
pub fn focus(id: &str, window: &mut Window, cx: &mut App) {
    let side = side(window, cx);
    let focus = side.update(cx, |side, cx| {
        let panes = side.files.get_mut(&side.kind)?;
        let pane = panes.list.iter().find(|p| p.id == id)?;
        panes.seen = Some(pane.id);
        cx.notify();
        Some(pane.focus.clone())
    });
    if let Some(focus) = focus {
        window.focus(&focus, cx);
    }
}

impl Side {
    fn seen(&self) -> Option<&'static str> {
        self.files.get(&self.kind)?.seen
    }

    fn see(&mut self, id: Option<&'static str>) {
        self.files.entry(self.kind).or_default().seen = id;
    }

    fn list(&self) -> &[Pane] {
        self.files.get(&self.kind).map_or(&[], |p| &p.list)
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let panes = self.files.entry(self.kind).or_default();
        let Some(at) = panes.list.iter().position(|p| p.id == id) else {
            return;
        };
        panes.list.remove(at);
        if panes.seen == Some(id) {
            panes.seen = next_seen(panes.list.len(), at).map(|i| panes.list[i].id);
        }
        cx.notify();
    }

    pub(crate) fn set_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.kind != kind {
            self.kind = kind;
            cx.notify();
        }
    }

    /// Another file of this kind takes the place of the old one.
    pub(crate) fn clear(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.files.remove(&kind).is_some() {
            cx.notify();
        }
    }

    /// Shows the chat instead of a pane.
    pub(crate) fn see_chat(&mut self, cx: &mut Context<Self>) {
        self.see(None);
        cx.notify();
    }

    pub(crate) fn sees_chat(&self) -> bool {
        self.seen().is_none()
    }

    /// Where the keyboard goes in the pane that is seen.
    pub(crate) fn focus_of_seen(&self) -> Option<FocusHandle> {
        self.pane().map(|p| p.focus.clone())
    }

    fn pane(&self) -> Option<&Pane> {
        self.list().iter().find(|p| Some(p.id) == self.seen())
    }

    fn close(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self
            .list()
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.closed.clone());
        self.remove(id, cx);
        if let Some(closed) = closed {
            // It may look at the panes, which are being changed here.
            window.defer(cx, move |window, cx| closed(window, cx));
        }
    }

    fn tab(
        &self,
        id: Option<&'static str>,
        name: SharedString,
        sign: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is = self.seen() == id;
        div()
            .id(id.unwrap_or("chat"))
            .named_as(gpui::Role::Tab, name.clone())
            .flex()
            .min_w_0()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_2()
            .border_color(rgb(if is { theme::FOCUS } else { theme::PANEL }))
            .cursor_pointer()
            .when(!is, |d| d.hover(|s| s.bg(rgb(theme::HOVER))))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |side, _, _, cx| {
                side.see(id);
                cx.notify();
            }))
            .child(icon(&sign, 14., theme::TEXT))
            .child(div().truncate().child(name))
            .into_any_element()
    }

    /// The column beside the page. `chat` is there when it is open.
    pub(crate) fn draw(
        &mut self,
        chat: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The chat was closed: what is left is seen.
        if self.seen().is_none() && chat.is_none() {
            let last = self.list().last()?.id;
            self.see(Some(last));
        }
        let room = f32::from(window.viewport_size().width) - PAGE;
        let width = self.width.min(room).max(NARROWEST);
        let several = self.list().len() + usize::from(chat.is_some()) > 1;
        let tabs = several.then(|| {
            let mut tabs = Vec::new();
            if chat.is_some() {
                tabs.push(self.tab(None, "Chat".into(), "sparkles".into(), cx));
            }
            for p in self.list().to_vec() {
                tabs.push(self.tab(Some(p.id), p.title, p.icon, cx));
            }
            div()
                .flex()
                .flex_none()
                .px_1()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::PANEL))
                .children(tabs)
        });
        let body = match self.pane().cloned() {
            None => chat?,
            Some(pane) => {
                let id = pane.id;
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .px_3()
                            .py_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(pane.title),
                            )
                            .child(icon_button("close-pane", "x").on_click(
                                cx.listener(move |side, _, window, cx| side.close(id, window, cx)),
                            )),
                    )
                    .child(div().flex_1().min_h_0().child(pane.view))
                    .into_any_element()
            }
        };
        let own = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let _ = own.update(cx, |side, _| side.bounds = bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // A grip on the left edge makes it wider.
        let grip = div()
            .id("side-grip")
            .absolute()
            .left(px(-3.))
            .top_0()
            .w(px(6.))
            .h_full()
            .cursor_col_resize()
            .occlude()
            .hover(|s| s.bg(rgb(theme::FOCUS)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|side, _: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    side.dragging = true;
                    cx.notify();
                }),
            );
        let column = div()
            .key_context("SidePane")
            .relative()
            .flex()
            .flex_none()
            .flex_col()
            .w(px(width))
            .h_full()
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .child(measure)
            .children(tabs)
            .child(div().flex_1().min_h_0().child(body))
            .child(grip)
            .when(self.dragging, |d| {
                // Over the page too, where the mouse is most of the time.
                d.child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(gpui::point(px(0.), px(0.)))
                            .child(
                                div()
                                    .w(window.viewport_size().width)
                                    .h(window.viewport_size().height)
                                    .occlude()
                                    .cursor_col_resize()
                                    .on_mouse_move(cx.listener(
                                        |side, e: &MouseMoveEvent, _, cx| {
                                            if e.pressed_button.is_none() {
                                                side.dragging = false;
                                            } else {
                                                let w = side.bounds.right() - e.position.x;
                                                side.width = f32::from(w).clamp(NARROWEST, WIDEST);
                                            }
                                            cx.notify();
                                        },
                                    ))
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(|side, _: &MouseUpEvent, _, cx| {
                                            side.dragging = false;
                                            let width = side.width;
                                            habits::change(|h| h.side_width = width, cx);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .with_priority(5),
                )
            });
        Some(column.into_any_element())
    }
}

/// Which of the `left` panes is seen after the one at `closed` went away: the
/// one that took its place, or the last.
fn next_seen(left: usize, closed: usize) -> Option<usize> {
    left.checked_sub(1).map(|last| closed.min(last))
}

#[cfg(test)]
mod tests {
    use super::next_seen;

    #[test]
    fn the_neighbour_is_seen_after_a_pane_is_closed() {
        assert_eq!(next_seen(0, 0), None);
        assert_eq!(next_seen(2, 0), Some(0));
        assert_eq!(next_seen(2, 2), Some(1));
    }
}
