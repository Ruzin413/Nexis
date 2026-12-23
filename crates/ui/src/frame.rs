//! The frame of a window where the desktop draws none, as GNOME with Wayland:
//! buttons to minimize, maximize and close, a bar that moves the window and
//! edges that change its size. Elsewhere nothing of it is seen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, CursorStyle, Decorations, Div, MouseButton, Pixels, Point, ResizeEdge,
    SharedString, Window, WindowId, div, prelude::*, px,
};

use crate::icons::icon;
use crate::names::Named;
use crate::theme::{self, rgb};

/// Where the mouse takes hold of an edge, and of a corner along it.
const EDGE: f32 = 5.;
const CORNER: f32 = 10.;
/// A hand that shakes while it presses does not move the window.
const SHAKE: f32 = 4.;

type MayClose = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

thread_local! {
    // All windows are of one thread, and there is one mouse.
    static MAY_CLOSE: RefCell<HashMap<WindowId, MayClose>> = RefCell::default();
    /// Where the bar was pressed, while the button is held.
    static HELD: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    /// The press was on something in the bar.
    static ON_PART: Cell<bool> = const { Cell::new(false) };
}

/// Whether the app has to draw the frame of this window.
pub fn is_ours(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. }) && !window.is_fullscreen()
}

/// Asks `may` before the window closes, whoever closes it.
pub fn on_close(
    window: &mut Window,
    cx: &mut App,
    may: impl Fn(&mut Window, &mut App) -> bool + 'static,
) {
    let may: MayClose = Rc::new(may);
    let asked = may.clone();
    window.on_window_should_close(cx, move |window, cx| asked(window, cx));
    let open: Vec<_> = cx
        .windows()
        .iter()
        .map(AnyWindowHandle::window_id)
        .collect();
    let own = window.window_handle().window_id();
    MAY_CLOSE.with_borrow_mut(|all| {
        all.retain(|id, _| open.contains(id));
        all.insert(own, may);
    });
}

fn close(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let may = MAY_CLOSE.with_borrow(|all| all.get(&id).cloned());
    if may.is_none_or(|may| may(window, cx)) {
        window.remove_window();
    }
}

/// Lets the bar of a window move it, and make it large with a double click.
pub fn moves(bar: Div, window: &Window) -> Div {
    if !is_ours(window) {
        return bar;
    }
    bar.on_mouse_down(MouseButton::Left, |e, window, _| {
        if ON_PART.take() {
            return;
        }
        if e.click_count == 2 {
            HELD.set(None);
            window.zoom_window();
        } else {
            HELD.set(Some(e.position));
        }
    })
    .on_mouse_down(MouseButton::Right, |e, window, _| {
        if !ON_PART.take() {
            window.show_window_menu(e.position);
        }
    })
    .on_mouse_move(|e, window, _| {
        let Some(from) = HELD.get() else { return };
        let (x, y) = (e.position.x - from.x, e.position.y - from.y);
        if x.abs() > px(SHAKE) || y.abs() > px(SHAKE) {
            HELD.set(None);
            window.start_window_move();
        }
    })
    .on_mouse_up(MouseButton::Left, |_, _, _| HELD.set(None))
    .on_mouse_up_out(MouseButton::Left, |_, _, _| HELD.set(None))
}

/// A part of the bar that is pressed for itself.
pub fn part(part: Div, window: &Window) -> Div {
    if !is_ours(window) {
        return part;
    }
    // Before the bar hears of it.
    part.on_mouse_down(MouseButton::Left, |_, _, _| ON_PART.set(true))
        .on_mouse_down(MouseButton::Right, |_, _, _| ON_PART.set(true))
}

/// Minimize, maximize and close, in letters of `color`.
pub fn buttons(color: u32, window: &Window) -> Option<Div> {
    if !is_ours(window) {
        return None;
    }
    let can = window.window_controls();
    let button = |id: &'static str, sign, name| {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(32.))
            .h(px(28.))
            .rounded_md()
            .cursor_pointer()
            .named(name)
            .hover(move |s| s.bg(rgb(color).alpha(0.2)))
            .child(icon(sign, 14., color))
    };
    let (sign, name) = match window.is_maximized() {
        true => ("copy", "Restore"),
        false => ("square", "Maximize"),
    };
    Some(part(
        div()
            .flex()
            .flex_none()
            .items_center()
            .when(can.minimize, |d| {
                d.child(
                    button("window-minimize", "minus", "Minimize")
                        .on_click(|_, window, _| window.minimize_window()),
                )
            })
            .when(can.maximize, |d| {
                d.child(
                    button("window-maximize", sign, name)
                        .on_click(|_, window, _| window.zoom_window()),
                )
            })
            .child(
                button("window-close", "x", "Close")
                    // The window goes with the button that was pressed.
                    .on_click(|_, window, cx| window.defer(cx, close)),
            ),
        window,
    ))
}

/// A bar for the pages that have none of their own.
pub fn strip(title: impl Into<SharedString>, window: &Window) -> Option<Div> {
    let buttons = buttons(theme::TEXT, window)?;
    let bar = div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(34.))
        .w_full()
        .pl_3()
        .pr_2()
        .font_family("Segoe UI")
        .text_size(px(13.))
        .text_color(rgb(theme::TEXT))
        .bg(rgb(theme::RIBBON))
        .border_b_1()
        .border_color(rgb(theme::BORDER))
        .child(div().flex_1().min_w_0().truncate().child(title.into()))
        .child(buttons);
    Some(moves(bar, window))
}

/// A line around the window, and the edges that change its size. They come
/// last into the window, over everything else.
pub fn edges(window: &Window) -> Vec<Div> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Vec::new();
    };
    if window.is_fullscreen() || window.is_maximized() {
        return Vec::new();
    }
    let line = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border_1()
        .border_color(rgb(theme::BORDER));
    let mut all = vec![line];
    let free = |edge: ResizeEdge| match edge {
        ResizeEdge::Top => !tiling.top,
        ResizeEdge::Bottom => !tiling.bottom,
        ResizeEdge::Left => !tiling.left,
        ResizeEdge::Right => !tiling.right,
        ResizeEdge::TopLeft => !(tiling.top || tiling.left),
        ResizeEdge::TopRight => !(tiling.top || tiling.right),
        ResizeEdge::BottomLeft => !(tiling.bottom || tiling.left),
        ResizeEdge::BottomRight => !(tiling.bottom || tiling.right),
    };
    let grips = GRIPS.into_iter().filter(|g| free(g.0));
    all.extend(grips.map(|(edge, cursor)| {
        placed(edge)
            .absolute()
            .occlude()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
    }));
    all
}

/// The corners last: they lie over the ends of the sides.
const GRIPS: [(ResizeEdge, CursorStyle); 8] = [
    (ResizeEdge::Top, CursorStyle::ResizeUpDown),
    (ResizeEdge::Bottom, CursorStyle::ResizeUpDown),
    (ResizeEdge::Left, CursorStyle::ResizeLeftRight),
    (ResizeEdge::Right, CursorStyle::ResizeLeftRight),
    (ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight),
    (ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight),
    (ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft),
    (ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft),
];

fn placed(edge: ResizeEdge) -> Div {
    let d = div();
    match edge {
        ResizeEdge::Top => d.top_0().left_0().w_full().h(px(EDGE)),
        ResizeEdge::Bottom => d.bottom_0().left_0().w_full().h(px(EDGE)),
        ResizeEdge::Left => d.top_0().left_0().h_full().w(px(EDGE)),
        ResizeEdge::Right => d.top_0().right_0().h_full().w(px(EDGE)),
        ResizeEdge::TopLeft => d.top_0().left_0().size(px(CORNER)),
        ResizeEdge::TopRight => d.top_0().right_0().size(px(CORNER)),
        ResizeEdge::BottomLeft => d.bottom_0().left_0().size(px(CORNER)),
        ResizeEdge::BottomRight => d.bottom_0().right_0().size(px(CORNER)),
    }
}
