//! What the assistant proposes, on the sheet: a tick and a cross at the
//! cells of each change, and a bar below the tabs. The view draws the cells
//! from a second book; the workbook has none of it.

use std::rc::Rc;

use ed_grid::{ProposedLook, SheetEvent, SheetView};
use gpui::{App, Context, Entity, Focusable, KeyBinding, Window, actions, prelude::*, px};

use super::SheetPane;
use crate::proposed::{self, Beside, MarkLayer, Press, ProposalAsk};

actions!(
    sheet_proposals,
    [NextProposal, LastProposal, AcceptProposal, RejectProposal]
);

/// Alt+Down alone opens the list of a cell, as in Excel.
pub(crate) fn key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-alt-down", NextProposal, None),
        KeyBinding::new("ctrl-alt-up", LastProposal, None),
        KeyBinding::new("ctrl-alt-enter", AcceptProposal, None),
        KeyBinding::new("ctrl-alt-delete", RejectProposal, None),
    ]
}

const LOOKS: [ProposedLook; 3] = [
    ProposedLook::Marked,
    ProposedLook::Before,
    ProposedLook::After,
];

fn ask(sheet: &Entity<SheetView>, ask: ProposalAsk, cx: &mut App) {
    sheet.update(cx, |_, cx| cx.emit(SheetEvent::Proposal(ask)));
}

fn go_to(sheet: &Entity<SheetView>, step: Option<bool>, cx: &mut App) {
    let (cards, at) = sheet.read(cx).proposed_cards();
    let n = cards.len();
    if n == 0 {
        return;
    }
    let at = match step {
        Some(true) => (at + 1) % n,
        Some(false) => (at + n - 1) % n,
        None => at,
    };
    let card = cards[at].card;
    sheet.update(cx, |v, cx| v.go_to_proposal(card, cx));
    ask(sheet, ProposalAsk::Look(card), cx);
}

impl SheetPane {
    pub(super) fn press(&mut self, what: Press, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet.clone();
        window.focus(&sheet.focus_handle(cx), cx);
        let (cards, at) = sheet.read(cx).proposed_cards();
        let Some(card) = cards.get(at).map(|c| c.card) else {
            return;
        };
        match what {
            Press::Back => go_to(&sheet, Some(false), cx),
            Press::On => go_to(&sheet, Some(true), cx),
            Press::Accept | Press::Reject => {
                let done = match what {
                    Press::Accept => ProposalAsk::Accept(card),
                    _ => ProposalAsk::Reject(card),
                };
                ask(&sheet, done, cx);
                // On to the next one, once this one is gone.
                cx.defer(move |cx| go_to(&sheet, None, cx));
            }
            Press::AcceptAll => ask(&sheet, ProposalAsk::AcceptAll, cx),
            Press::RejectAll => ask(&sheet, ProposalAsk::RejectAll, cx),
            Press::Look(i) => {
                let look = LOOKS.get(i).copied().unwrap_or_default();
                sheet.update(cx, |v, cx| v.set_proposed_look(look, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn render_proposals(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let v = self.sheet.read(cx);
        let (cards, at) = v.proposed_cards();
        let (title, count) = (cards.get(at)?.title.clone(), cards.len());
        let look = v.proposed_look();
        let look = LOOKS.iter().position(|l| *l == look).unwrap_or_default();
        let on = cx.listener(|v, what: &Press, window, cx| v.press(*what, window, cx));
        Some(proposed::bar(
            at,
            count,
            title.into(),
            look,
            Rc::new(move |what, window: &mut Window, cx: &mut App| on(&what, window, cx)),
        ))
    }
}

/// The marks at the cells.
pub(super) fn layer(sheet: Entity<SheetView>) -> MarkLayer {
    MarkLayer::new("sheet-proposal-layer", move |_, _, cx| {
        let v = sheet.read(cx);
        let spots = v.proposal_spots();
        if spots.is_empty() {
            return None;
        }
        let (cards, at) = v.proposed_cards();
        let on = {
            let sheet = sheet.clone();
            Rc::new(move |what: ProposalAsk, _: &mut Window, cx: &mut App| ask(&sheet, what, cx))
        };
        let looked_at = cards.get(at).map(|c| c.card);
        let title = |card: u64| {
            let found = cards.iter().find(|c| c.card == card);
            found.map(|c| c.title.clone()).unwrap_or_default()
        };
        let mut places: Vec<_> = spots
            .iter()
            .map(|(card, b)| (*card, b.origin.y, b.origin.x + b.size.width))
            .collect();
        places.sort_by_key(|p| p.1);
        let marks = places.iter().map(|(card, y, _)| {
            let is = looked_at == Some(*card);
            (*y, proposed::mark(*card, &title(*card), is, on.clone()))
        });
        // Beside the cells, all in one column.
        let right = places.iter().map(|p| p.2).fold(px(0.), |a, b| a.max(b));
        Some(Beside {
            marks: marks.collect(),
            right: Some(Box::new(move |wide| right + wide + px(6.))),
            frames: Vec::new(),
        })
    })
}
