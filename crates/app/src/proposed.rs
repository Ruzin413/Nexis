//! What the assistant proposes, in the document itself: the parts that Word,
//! Excel and PowerPoint have alike. A tick and a cross beside each change,
//! and a bar below to go through them.

use std::rc::Rc;

pub use ed_grid::ProposalAsk;
use ed_ui::controls::icon_button;
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, MouseButton, Pixels, Point, SharedString, Style, Window, div,
    fill, point, prelude::*, px, relative, size,
};

/// Room between two marks, and to the edge.
pub const GAP: f32 = 4.0;

/// What is pressed in the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Back,
    On,
    Accept,
    Reject,
    AcceptAll,
    RejectAll,
    /// 0: with marks, 1: as it is, 2: as if accepted.
    Look(usize),
}

type On<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

fn button(id: &'static str, label: &'static str, on: bool) -> gpui::Stateful<Div> {
    crate::view::small_button(id, label, on)
}

/// What the file does not have.
fn waits(n: usize) -> String {
    match n {
        1 => "1 proposal is not accepted yet and is not in the file".into(),
        n => format!("{n} proposals are not accepted yet and are not in the file"),
    }
}

/// The bar below the document: `at` of `count` is the one looked at.
pub fn bar(at: usize, count: usize, title: SharedString, look: usize, on: On<Press>) -> Div {
    let press = |b: gpui::Stateful<Div>, what: Press| {
        let on = on.clone();
        b.on_click(move |_, window, cx| on(what, window, cx))
    };
    let looks = ["Changes", "Before", "After"].into_iter().enumerate();
    let looks = looks.map(|(i, name)| press(button(name, name, look == i), Press::Look(i)));
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_1()
        .px_3()
        .py_1()
        .bg(rgb(theme::PROPOSED_FILL))
        .border_t_1()
        .border_color(rgb(theme::PROPOSED))
        .text_size(px(13.))
        .text_color(rgb(theme::TEXT))
        // What it is stands above, so that the buttons fit beside the chat.
        .child(
            div()
                .flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .child(icon("sparkles", 14., theme::PROPOSED))
                .child(div().min_w_0().truncate().child(title))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(60.))
                        .truncate()
                        .text_size(px(11.))
                        .text_color(rgb(theme::MUTED))
                        .child(waits(count)),
                ),
        )
        .child(press(
            icon_button("previous-proposal", "chevron-left"),
            Press::Back,
        ))
        .child(format!("{} of {count}", at + 1))
        .child(press(
            icon_button("next-proposal", "chevron-right"),
            Press::On,
        ))
        .child(press(
            button("proposal-accept", "Accept", false),
            Press::Accept,
        ))
        .child(press(
            button("proposal-reject", "Reject", false),
            Press::Reject,
        ))
        .child(div().flex_1())
        .children(looks)
        .child(div().flex_1())
        .child(press(
            button("proposals-accept", "Accept all", false),
            Press::AcceptAll,
        ))
        .child(press(
            button("proposals-reject", "Reject all", false),
            Press::RejectAll,
        ))
}

/// A tick and a cross with the sign of the assistant.
pub fn mark(card: u64, title: &str, looked_at: bool, on: On<ProposalAsk>) -> AnyElement {
    let act = |id: &'static str, name: String, sign: &'static str, color, ask: ProposalAsk| {
        let on = on.clone();
        div()
            .id((id, card))
            .named(SharedString::from(name))
            .p_0p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| on(ask, window, cx))
            .child(icon(sign, 14., color))
    };
    let (yes, no) = (ProposalAsk::Accept(card), ProposalAsk::Reject(card));
    let border = if looked_at {
        theme::PROPOSED
    } else {
        theme::BORDER
    };
    div()
        .occlude()
        .flex()
        .items_center()
        .gap_0p5()
        .px_1()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(theme::SURFACE))
        .shadow_sm()
        .child(icon("sparkles", 10., theme::PROPOSED))
        .child(act(
            "proposal-tick",
            format!("Accept: {title}"),
            "check",
            theme::GOOD,
            yes,
        ))
        .child(act(
            "proposal-cross",
            format!("Reject: {title}"),
            "x",
            theme::BAD,
            no,
        ))
        .into_any_element()
}

/// Where each mark goes that wants to be at a height, all of them `high`:
/// below the one before it.
fn below_each_other(ys: impl IntoIterator<Item = f32>, high: f32) -> Vec<f32> {
    let mut free = f32::MIN;
    let place = |y: f32| {
        let at = y.max(free);
        free = at + high + GAP;
        at
    };
    ys.into_iter().map(place).collect()
}

/// What stands beside the changes in one frame, from the top down.
#[derive(Default)]
pub struct Beside {
    /// Each mark with its height in the window.
    pub marks: Vec<(Pixels, AnyElement)>,
    /// The right edge of a mark so wide, in the window.
    pub right: Option<Box<dyn Fn(Pixels) -> Pixels>>,
    /// Frames and stripes, and how strong they are.
    pub frames: Vec<(Bounds<Pixels>, f32)>,
}

type Find = Box<dyn Fn(Bounds<Pixels>, &mut Window, &mut App) -> Option<Beside>>;

/// The marks over the document. `find` is asked after the document was laid
/// out in the same frame.
pub struct MarkLayer {
    id: &'static str,
    find: Find,
}

impl MarkLayer {
    pub fn new(
        id: &'static str,
        find: impl Fn(Bounds<Pixels>, &mut Window, &mut App) -> Option<Beside> + 'static,
    ) -> Self {
        MarkLayer {
            id,
            find: Box::new(find),
        }
    }
}

impl Element for MarkLayer {
    type RequestLayoutState = ();
    type PrepaintState = Option<Beside>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.into())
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
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        style.inset.left = px(0.).into();
        style.inset.top = px(0.).into();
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
    ) -> Option<Beside> {
        let mut beside = (self.find)(bounds, window, cx)?;
        let room = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
        let edge = bounds.origin.x + bounds.size.width - px(GAP);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let sizes = beside.marks.iter_mut();
            let sizes: Vec<_> = sizes
                .map(|m| m.1.layout_as_root(room, window, cx))
                .collect();
            let high = sizes.first().map_or(0.0, |s| s.height.as_f32());
            let ys = below_each_other(beside.marks.iter().map(|m| m.0.as_f32()), high);
            for ((m, s), y) in beside.marks.iter_mut().zip(&sizes).zip(ys) {
                let right = beside.right.as_ref().map_or(edge, |r| r(s.width));
                let at: Point<Pixels> = point(right.min(edge) - s.width, px(y));
                m.1.prepaint_at(at, window, cx);
            }
        });
        Some(beside)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        beside: &mut Option<Beside>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(beside) = beside else { return };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (at, strong) in &beside.frames {
                let mut color = rgb(theme::PROPOSED);
                color.a = *strong;
                window.paint_quad(fill(*at, color));
            }
            for (_, m) in &mut beside.marks {
                m.paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_never_cover_each_other() {
        assert_eq!(
            below_each_other([10.0, 12.0, 100.0, 101.0], 20.0),
            [10.0, 34.0, 100.0, 124.0]
        );
        assert!(below_each_other([], 20.0).is_empty());
    }

    #[test]
    fn the_bar_says_what_is_not_in_the_file() {
        assert!(waits(1).starts_with("1 proposal is not"));
        assert!(waits(7).starts_with("7 proposals are not"));
    }
}
