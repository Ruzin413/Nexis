//! What the assistant proposes, on the page: a tick and a cross beside each
//! change, and a bar below the pages to go through them. The document has
//! none of it; the editor shows a marked copy. Who keeps the proposals is
//! the assistant, which hears here what the user wants with them.

use std::time::Instant;

use ed_editor::rich::{ProposalLook, ProposalSpot, Waiting};
use ed_ui::controls::icon_button;
use ed_ui::icons::icon;
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Div, Element, ElementId, Entity,
    EventEmitter, GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, Pixels,
    SharedString, Style, Window, actions, div, fill, point, prelude::*, px, relative, size,
};

use super::bar::button;
use super::{CONTEXT, DocumentView};

actions!(
    word_proposals,
    [NextProposal, LastProposal, AcceptProposal, RejectProposal]
);

pub fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("alt-down", NextProposal, c),
        KeyBinding::new("alt-up", LastProposal, c),
        KeyBinding::new("alt-enter", AcceptProposal, c),
        KeyBinding::new("alt-delete", RejectProposal, c),
    ]
}

/// What the user wants with proposals. The numbers are those of the cards
/// in the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProposalAsk {
    Accept(u64),
    Reject(u64),
    AcceptAll,
    RejectAll,
    /// The user looks at this one now.
    Look(u64),
}

impl EventEmitter<ProposalAsk> for DocumentView {}

/// Room between two marks beside the text, and to the edge of the page.
const GAP: f32 = 4.0;

#[derive(Default)]
pub(super) struct OnPage {
    /// Card and title, in the order of the page.
    cards: Vec<(u64, SharedString)>,
    /// The one being looked at, as an index of `cards`.
    at: usize,
    /// Those in view, as drawn last.
    spots: Vec<ProposalSpot>,
    /// The next one is shown once this one is gone.
    go_on: bool,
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

impl DocumentView {
    /// Shows these proposals with their titles instead of those before.
    pub fn set_proposals(
        &mut self,
        waiting: Option<(Waiting, Vec<(u64, String)>)>,
        cx: &mut Context<Self>,
    ) {
        let timing = self.options.timing;
        let before = std::mem::take(&mut self.proposals);
        let Some(e) = self.word_mut() else { return };
        let Some((waiting, titles)) = waiting else {
            e.hide_proposals();
            return cx.notify();
        };
        let start = Instant::now();
        e.show_proposals(waiting, crate::shaper);
        if timing {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            eprintln!("proposals shown: {ms:.1} ms");
        }
        let cards: Vec<_> = titles.into_iter().map(|(c, t)| (c, t.into())).collect();
        // The same one, or the first of those after it that is left.
        let rest = before.cards.get(before.at..).unwrap_or_default().iter();
        let mut rest = rest.filter_map(|(c, _)| cards.iter().position(|(d, _)| c == d));
        let at = rest.next().unwrap_or(0);
        self.proposals = OnPage {
            cards,
            at,
            ..OnPage::default()
        };
        if before.go_on {
            self.go_to_proposal(at, cx);
        }
        cx.notify();
    }

    pub fn proposals_are_stale(&mut self) -> bool {
        self.word_mut().is_some_and(|e| e.proposals_are_stale())
    }

    pub fn has_proposals(&self) -> bool {
        self.word().is_some_and(|e| e.has_proposals())
    }

    /// Goes to the change of a card. False when it has no place here.
    pub fn show_proposal(&mut self, card: u64, cx: &mut Context<Self>) -> bool {
        let at = self.proposals.cards.iter().position(|c| c.0 == card);
        at.is_some_and(|at| self.go_to_proposal(at, cx))
    }

    fn go_to_proposal(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        let Some(card) = self.proposals.cards.get(at).map(|c| c.0) else {
            return false;
        };
        self.proposals.at = at;
        cx.emit(ProposalAsk::Look(card));
        cx.notify();
        self.word_mut().is_some_and(|e| e.go_to_proposal(card))
    }

    fn step_proposal(&mut self, on: bool, cx: &mut Context<Self>) {
        let n = self.proposals.cards.len();
        if n > 0 {
            let step = if on { 1 } else { n - 1 };
            self.go_to_proposal((self.proposals.at + step) % n, cx);
        }
    }

    /// Takes or refuses the one being looked at, and goes on to the next.
    fn settle_proposal(&mut self, accept: bool, cx: &mut Context<Self>) {
        if let Some((card, _)) = self.proposals.cards.get(self.proposals.at) {
            let card = *card;
            self.proposals.go_on = true;
            cx.emit(match accept {
                true => ProposalAsk::Accept(card),
                false => ProposalAsk::Reject(card),
            });
        }
    }

    pub(super) fn on_proposal_keys(d: Div, cx: &mut Context<Self>) -> Div {
        d.on_action(cx.listener(|v, _: &NextProposal, _, cx| v.step_proposal(true, cx)))
            .on_action(cx.listener(|v, _: &LastProposal, _, cx| v.step_proposal(false, cx)))
            .on_action(cx.listener(|v, _: &AcceptProposal, _, cx| v.settle_proposal(true, cx)))
            .on_action(cx.listener(|v, _: &RejectProposal, _, cx| v.settle_proposal(false, cx)))
    }

    /// Looks where the proposals in view are, after the page was laid out.
    pub(super) fn find_proposals(&mut self) {
        let Some(e) = self.word_mut().filter(|e| e.has_proposals()) else {
            return;
        };
        self.proposals.spots = e.proposal_spots();
    }

    /// The tick and the cross of each proposal in view, with its height.
    fn proposal_marks(&mut self, cx: &mut Context<Self>) -> Vec<(f32, AnyElement)> {
        let p = &self.proposals;
        let one = |s: &ProposalSpot| {
            let at = p.cards.iter().position(|c| c.0 == s.card)?;
            let (card, title) = &p.cards[at];
            Some((s.y * self.zoom, mark(*card, title, at == p.at, cx)))
        };
        p.spots.iter().filter_map(one).collect()
    }

    /// The bar below the pages.
    pub(super) fn render_proposals(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = &self.proposals;
        let e = self.word().filter(|e| e.has_proposals())?;
        let (_, title) = p.cards.get(p.at)?;
        let look = e.proposal_look();
        let looks = [
            ("Changes", ProposalLook::Marked),
            ("Before", ProposalLook::Before),
            ("After", ProposalLook::After),
        ];
        let looks = looks.map(|(name, l)| {
            button(SharedString::from(name), name, look == l).on_click(cx.listener(
                move |v, _, _, cx| {
                    if let Some(e) = v.word_mut() {
                        e.set_proposal_look(l);
                        cx.notify();
                    }
                },
            ))
        });
        let ask = |id: &'static str, name: &'static str, ask: ProposalAsk| {
            button(id, name, false).on_click(cx.listener(move |_, _, _, cx| cx.emit(ask)))
        };
        Some(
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
                // What it is stands above, so that the buttons fit beside the
                // chat too.
                .child(
                    div()
                        .flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(icon("sparkles", 14., theme::PROPOSED))
                        .child(div().min_w_0().truncate().child(title.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(60.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(theme::MUTED))
                                .child(waits(p.cards.len())),
                        ),
                )
                .child(
                    icon_button("previous-proposal", "chevron-left")
                        .on_click(cx.listener(|v, _, _, cx| v.step_proposal(false, cx))),
                )
                .child(format!("{} of {}", p.at + 1, p.cards.len()))
                .child(
                    icon_button("next-proposal", "chevron-right")
                        .on_click(cx.listener(|v, _, _, cx| v.step_proposal(true, cx))),
                )
                .child(
                    button("proposal-accept", "Accept", false)
                        .on_click(cx.listener(|v, _, _, cx| v.settle_proposal(true, cx))),
                )
                .child(
                    button("proposal-reject", "Reject", false)
                        .on_click(cx.listener(|v, _, _, cx| v.settle_proposal(false, cx))),
                )
                .child(div().flex_1())
                .children(looks)
                .child(ask(
                    "proposals-accept",
                    "Accept all",
                    ProposalAsk::AcceptAll,
                ))
                .child(ask(
                    "proposals-reject",
                    "Reject all",
                    ProposalAsk::RejectAll,
                )),
        )
    }
}

/// What the file does not have.
fn waits(n: usize) -> String {
    match n {
        1 => "1 proposal is not accepted yet and is not in the file".into(),
        n => format!("{n} proposals are not accepted yet and are not in the file"),
    }
}

/// A tick and a cross with the sign of the assistant.
fn mark(card: u64, title: &str, looked_at: bool, cx: &mut Context<DocumentView>) -> AnyElement {
    let act = |id: &'static str, name: String, sign: &'static str, color, ask: ProposalAsk| {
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
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ask)))
            .child(icon(sign, 14., color))
    };
    let accept = format!("Accept: {title}");
    let reject = format!("Reject: {title}");
    div()
        .occlude()
        .flex()
        .items_center()
        .gap_0p5()
        .px_1()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(rgb(match looked_at {
            true => theme::PROPOSED,
            false => theme::BORDER,
        }))
        .bg(rgb(theme::SURFACE))
        .shadow_sm()
        .child(icon("sparkles", 10., theme::PROPOSED))
        .child(act(
            "proposal-tick",
            accept,
            "check",
            theme::GOOD,
            ProposalAsk::Accept(card),
        ))
        .child(act(
            "proposal-cross",
            reject,
            "x",
            theme::BAD,
            ProposalAsk::Reject(card),
        ))
        .into_any_element()
}

/// The marks beside the text, over the page.
pub(super) struct ProposalLayer {
    pub view: Entity<DocumentView>,
}

pub(super) struct Placed {
    marks: Vec<AnyElement>,
    /// Beside the text a proposal changes, and whether it is looked at.
    parts: Vec<(Bounds<Pixels>, bool)>,
}

impl Element for ProposalLayer {
    type RequestLayoutState = ();
    type PrepaintState = Option<Placed>;

    fn id(&self) -> Option<ElementId> {
        Some("proposal-layer".into())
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
    ) -> Option<Placed> {
        let v = self.view.read(cx);
        if v.proposals.spots.is_empty() {
            return None;
        }
        let page = v.page_geometry()?;
        let (z, p) = (v.zoom, &v.proposals);
        let looked_at = p.cards.get(p.at).map(|c| c.0);
        let parts = p.spots.iter().flat_map(|s| {
            let is = looked_at == Some(s.card);
            s.parts.iter().map(move |(from, to)| {
                let at = page.origin + point(px(6.0), px(from * z));
                let high = px(((to - from) * z).max(2.0));
                (Bounds::new(at, size(px(3.0), high)), is)
            })
        });
        let parts = parts.collect();
        let mut marks = self.view.update(cx, |v, cx| v.proposal_marks(cx));
        // In the margin, where they cover no text.
        let v = self.view.read(cx);
        let margin = v.word().map_or(0, |e| e.doc().page.left) as f32 / 15.0 * v.zoom;
        let left = page.origin.x + px(margin - 14.0);
        let right = page.origin.x + px(page.page_width - GAP);
        let right = right.min(bounds.origin.x + bounds.size.width - px(16.0));
        let room = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let sizes = marks.iter_mut();
            let sizes: Vec<_> = sizes
                .map(|m| m.1.layout_as_root(room, window, cx))
                .collect();
            let high = sizes.first().map_or(0.0, |s| s.height.as_f32());
            let ys = below_each_other(marks.iter().map(|m| m.0), high);
            for ((m, s), y) in marks.iter_mut().zip(&sizes).zip(ys) {
                let x = left - s.width;
                let x = match x >= page.origin.x.max(bounds.origin.x) + px(12.0) {
                    true => x,
                    false => right - s.width,
                };
                let at = point(x, bounds.origin.y + px(y));
                m.1.prepaint_at(at, window, cx);
            }
        });
        let marks = marks.into_iter().map(|m| m.1).collect();
        Some(Placed { marks, parts })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        placed: &mut Option<Placed>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(Placed { marks, parts }) = placed else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (at, looked_at) in parts.iter() {
                let mut color = rgb(theme::PROPOSED);
                color.a = if *looked_at { 1.0 } else { 0.3 };
                window.paint_quad(fill(*at, color));
            }
            for m in marks.iter_mut() {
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
}
