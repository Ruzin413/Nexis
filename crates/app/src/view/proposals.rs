//! What the assistant proposes, on the page: a tick and a cross beside each
//! change, and a bar below the pages to go through them. The document has
//! none of it; the editor shows a marked copy. Who keeps the proposals is
//! the assistant, which hears here what the user wants with them.

use std::rc::Rc;
use std::time::Instant;

use ed_editor::rich::{ProposalLook, ProposalSpot, Waiting};
use gpui::{
    App, Bounds, Context, Div, Entity, EventEmitter, KeyBinding, Pixels, SharedString, Window,
    actions, point, prelude::*, px, size,
};

use super::{CONTEXT, DocumentView};
pub use crate::proposed::ProposalAsk;
use crate::proposed::{self, Beside, GAP, MarkLayer, Press};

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

impl EventEmitter<ProposalAsk> for DocumentView {}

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

    /// The bar below the pages.
    pub(super) fn render_proposals(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = &self.proposals;
        let e = self.word().filter(|e| e.has_proposals())?;
        let (_, title) = p.cards.get(p.at)?;
        let looks = [
            ProposalLook::Marked,
            ProposalLook::Before,
            ProposalLook::After,
        ];
        let look = looks.iter().position(|l| *l == e.proposal_look());
        let on = cx.listener(move |v, what: &Press, window, cx| {
            // The caret stays in the document, or goes back to it.
            window.focus(&v.focus, cx);
            match *what {
                Press::Back => v.step_proposal(false, cx),
                Press::On => v.step_proposal(true, cx),
                Press::Accept => v.settle_proposal(true, cx),
                Press::Reject => v.settle_proposal(false, cx),
                Press::AcceptAll => cx.emit(ProposalAsk::AcceptAll),
                Press::RejectAll => cx.emit(ProposalAsk::RejectAll),
                Press::Look(i) => {
                    if let (Some(e), Some(l)) = (v.word_mut(), looks.get(i)) {
                        e.set_proposal_look(*l);
                        cx.notify();
                    }
                }
            }
        });
        Some(proposed::bar(
            p.at,
            p.cards.len(),
            title.clone(),
            look.unwrap_or_default(),
            Rc::new(move |what, window: &mut Window, cx: &mut App| on(&what, window, cx)),
        ))
    }
}

/// The marks beside the text, over the page.
pub(super) fn layer(view: Entity<DocumentView>) -> MarkLayer {
    MarkLayer::new("proposal-layer", move |bounds, _, cx| {
        beside(&view, bounds, cx)
    })
}

fn beside(view: &Entity<DocumentView>, bounds: Bounds<Pixels>, cx: &mut App) -> Option<Beside> {
    let v = view.read(cx);
    if v.proposals.spots.is_empty() {
        return None;
    }
    let page = v.page_geometry()?;
    let (z, p) = (v.zoom, &v.proposals);
    let looked_at = p.cards.get(p.at).map(|c| c.0);
    let frames = p.spots.iter().flat_map(|s| {
        let strong = if looked_at == Some(s.card) { 1.0 } else { 0.3 };
        s.parts.iter().map(move |(from, to)| {
            let at = page.origin + point(px(6.0), px(from * z));
            let high = px(((to - from) * z).max(2.0));
            (Bounds::new(at, size(px(3.0), high)), strong)
        })
    });
    let frames = frames.collect();
    // In the margin, where they cover no text.
    let margin = v.word().map_or(0, |e| e.doc().page.left) as f32 / 15.0 * z;
    let left = page.origin.x + px(margin - 14.0);
    let least = page.origin.x.max(bounds.origin.x) + px(12.0);
    let end = page.origin.x + px(page.page_width - GAP);
    let end = end.min(bounds.origin.x + bounds.size.width - px(16.0));
    let on = {
        let view = view.clone();
        Rc::new(move |ask: ProposalAsk, window: &mut Window, cx: &mut App| {
            view.update(cx, |v, cx| {
                window.focus(&v.focus, cx);
                cx.emit(ask);
            })
        })
    };
    let marks = p.spots.iter().filter_map(|s| {
        let at = p.cards.iter().position(|c| c.0 == s.card)?;
        let (card, title) = &p.cards[at];
        let mark = proposed::mark(*card, title, at == p.at, on.clone());
        Some((bounds.origin.y + px(s.y * z), mark))
    });
    Some(Beside {
        marks: marks.collect(),
        right: Some(Box::new(move |wide| match left - wide >= least {
            true => left,
            false => end,
        })),
        frames,
    })
}
