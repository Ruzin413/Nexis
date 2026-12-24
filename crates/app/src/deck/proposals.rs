//! What the assistant proposes, on the slides themselves: the slide as it
//! would be with a frame around what is new, new slides in the list, a tick
//! and a cross beside each change, and a bar below. All of it is drawn from
//! a second editor; the presentation has none of it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ed_model::slide_ops::SlideTarget;
use ed_model::slides::{Presentation, ShapeId, SlideId};
use ed_render::{Affine, Color, Item, Point, Rect};
use ed_slides::SlideEditor;
use ed_slides::editor::View;
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, KeyBinding, Pixels, Window, actions, prelude::*, px,
};

use super::{Geometry, Layers, PAGE, SlidesView, frame_path};
use crate::proposed::{self, Beside, MarkLayer, Press, ProposalAsk};
use crate::view::AppShaper;

actions!(
    deck_proposals,
    [NextProposal, LastProposal, AcceptProposal, RejectProposal]
);

pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let c = Some(PAGE);
    vec![
        KeyBinding::new("alt-down", NextProposal, c),
        KeyBinding::new("alt-up", LastProposal, c),
        KeyBinding::new("alt-enter", AcceptProposal, c),
        KeyBinding::new("alt-delete", RejectProposal, c),
    ]
}

impl EventEmitter<ProposalAsk> for SlidesView {}

/// Frames around what is proposed.
const FRAME: Color = Color(0x6929_C4FF);

/// One proposal and what it changes, the first slide first.
#[derive(Clone, Debug, PartialEq)]
pub struct DeckCard {
    pub card: u64,
    pub title: String,
    pub slides: Vec<SlideId>,
    pub shapes: Vec<(SlideId, ShapeId)>,
}

/// The presentation as the proposals would make it.
pub struct DeckWaiting {
    pub pres: Presentation,
    pub cards: Vec<DeckCard>,
}

/// 0: with frames, 1: as it is, 2: as if accepted.
const BEFORE: usize = 1;
const AFTER: usize = 2;

pub(super) struct Proposals {
    /// While the slides are drawn, the editor of the presentation.
    editor: SlideEditor<AppShaper>,
    cards: Vec<DeckCard>,
    at: usize,
    look: usize,
    stale: bool,
    /// The changes of the presentation that were followed.
    seen: u64,
    /// The next one is shown once this one is gone.
    go_on: bool,
    /// A slide that is only proposed and looked at.
    viewing: Option<SlideId>,
    /// The slide of those that the user tried to change: the bar says why
    /// nothing happens.
    told: Option<SlideId>,
    /// Slides that change, with the shapes that are new or different.
    changed: HashMap<SlideId, Vec<ShapeId>>,
    new: HashSet<SlideId>,
    /// Where the proposals on the slide shown are, from the top left of the
    /// element.
    spots: Vec<(u64, Rect)>,
}

/// Whether an edit meets what is proposed.
fn touches(
    changed: &HashMap<SlideId, Vec<ShapeId>>,
    new: &HashSet<SlideId>,
    target: &SlideTarget,
) -> bool {
    match target {
        SlideTarget::Order => !new.is_empty(),
        SlideTarget::Slide(id) | SlideTarget::ShapeOrder(id) => {
            new.contains(id) || changed.contains_key(id)
        }
        SlideTarget::Shape(id, shape) => {
            let there = changed.get(id);
            new.contains(id) || there.is_some_and(|all| all.contains(shape))
        }
    }
}

/// The shapes of a slide that are not as they were.
fn different(now: &Presentation, then: &Presentation, id: SlideId) -> Vec<ShapeId> {
    let (Some(now), Some(then)) = (now.slide(id), then.slide(id)) else {
        return Vec::new();
    };
    let is = |s: &&ed_model::slides::Shape| now.find_shape(s.id) != Some(*s);
    then.shapes.iter().filter(is).map(|s| s.id).collect()
}

impl SlidesView {
    /// Shows these proposals instead of those before; `None` ends it.
    pub fn set_proposals(&mut self, waiting: Option<DeckWaiting>, cx: &mut Context<Self>) {
        let before = self.proposed.take();
        self.editor_mut().keep_ops(waiting.is_some());
        cx.notify();
        let Some(DeckWaiting { pres, cards }) = waiting else {
            return;
        };
        let now = self.editor().presentation();
        let all: HashSet<SlideId> = cards
            .iter()
            .flat_map(|c| c.slides.iter().copied())
            .collect();
        let (there, new): (Vec<SlideId>, Vec<SlideId>) = all
            .into_iter()
            .filter(|id| pres.slide(*id).is_some())
            .partition(|id| now.slide(*id).is_some());
        let changed = there
            .into_iter()
            .map(|id| (id, different(now, &pres, id)))
            .collect();
        let new: HashSet<SlideId> = new.into_iter().collect();
        let seen = self.editor().changes();
        let old = before.as_ref();
        let look = old.map_or(0, |p| p.look);
        let viewing = old.and_then(|p| p.viewing).filter(|id| new.contains(id));
        // The slide shown would be gone: then the first new one is looked at.
        let gone = self
            .editor()
            .current_slide()
            .is_some_and(|id| pres.slide(id).is_none());
        let first = pres.slide_ids().iter().copied().find(|id| new.contains(id));
        let viewing = viewing.or(first.filter(|_| gone));
        let go_on = old.is_some_and(|p| p.go_on);
        // The same one, or the first of those after it that is left.
        let rest = old.map(|p| &p.cards[p.at.min(p.cards.len())..]);
        let mut rest = rest.unwrap_or_default().iter();
        let at = rest.find_map(|c| cards.iter().position(|d| d.card == c.card));
        let at = at.unwrap_or(0);
        let editor = match before {
            Some(p) => {
                let mut editor = p.editor;
                editor.set_presentation(pres);
                editor
            }
            None => SlideEditor::new(crate::shaper(), pres),
        };
        self.proposed = Some(Box::new(Proposals {
            editor,
            cards,
            at,
            look,
            stale: false,
            seen,
            go_on: false,
            viewing,
            told: None,
            changed,
            new,
            spots: Vec::new(),
        }));
        if go_on {
            self.go_to_proposal(at, cx);
        }
    }

    pub fn has_proposals(&self) -> bool {
        self.proposed.is_some()
    }

    /// An edit met a proposal: there have to be new ones, or none.
    pub fn proposals_are_stale(&mut self) -> bool {
        self.follow_edits();
        self.proposed.as_ref().is_some_and(|p| p.stale)
    }

    fn follow_edits(&mut self) {
        let now = self.editor().changes();
        let Some(mut p) = self.proposed.take() else {
            return;
        };
        if p.seen != now {
            p.seen = now;
            // Who edits sees the slide that is edited.
            p.viewing = None;
            let ops = self.editor_mut().take_ops();
            if !p.stale {
                let p = &mut *p;
                let (changed, new) = (&p.changed, &p.new);
                let meets = |t: &SlideTarget| touches(changed, new, t);
                p.stale = !p.editor.follow_ops(ops, meets);
            }
        }
        self.proposed = Some(p);
    }

    /// Where the second editor has to stand, when it is what shows.
    fn proposed_view(&self) -> Option<View> {
        let p = self.proposed.as_ref()?;
        let elsewhere = self.masters.is_some()
            || self.sorter.is_some()
            || self.outline.is_some()
            || self.preview.is_some()
            || self.playing.is_some();
        if p.stale || p.look == BEFORE || elsewhere {
            return None;
        }
        if let Some(id) = p.viewing {
            return Some(View {
                slide: Some(id),
                ..View::default()
            });
        }
        let view = self.editor.view().clone();
        let there = |id: &SlideId| p.editor.presentation().slide(*id).is_some();
        view.slide.as_ref().filter(|id| there(id))?;
        // Text that would change is written as it is.
        let written = view.text.is_some_and(|(a, _)| {
            let all = p.changed.get(&a.loc.slide);
            all.is_some_and(|all| all.contains(&a.loc.shape))
        });
        // What is dragged is a shape of the presentation.
        (!written && self.press.is_none()).then_some(view)
    }

    /// Whether a slide is looked at that is only proposed.
    pub(super) fn is_viewing_proposed(&self) -> bool {
        self.proposed.as_ref().is_some_and(|p| p.viewing.is_some())
    }

    /// A press on a slide that is only proposed: it cannot be changed yet.
    pub(super) fn tell_to_accept(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.proposed {
            p.told = p.viewing;
            cx.notify();
        }
    }

    /// An edit that is not the user's own hand: a proposed slide that is
    /// looked at stays in sight.
    pub fn edit_beside<R>(&mut self, f: impl FnOnce(&mut SlideEditor<AppShaper>) -> R) -> R {
        self.follow_edits();
        let viewing = self.proposed.as_ref().and_then(|p| p.viewing);
        let result = f(self.editor_mut());
        self.follow_edits();
        if let Some(p) = &mut self.proposed {
            p.viewing = viewing;
        }
        result
    }

    /// Runs `f` with the second editor when that is what shows.
    fn lend<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let view = self.proposed_view()?;
        let mut p = self.proposed.take()?;
        p.editor.show_like(view, &self.editor);
        std::mem::swap(&mut self.editor, &mut p.editor);
        self.lent = Some(p);
        let r = f(self);
        if let Some(mut p) = self.lent.take() {
            std::mem::swap(&mut self.editor, &mut p.editor);
            self.proposed = Some(p);
        }
        Some(r)
    }

    /// Everything the element shows, with what is proposed.
    pub(super) fn build_shown(&mut self, bounds: Bounds<Pixels>, focused: bool) -> Layers {
        self.follow_edits();
        if let Some(p) = &mut self.proposed {
            p.spots.clear();
        }
        let focused = focused && !self.is_viewing_proposed();
        let shown = self.lend(|v| {
            let mut layers = v.build(bounds, focused);
            v.proposal_frames(&mut layers);
            layers
        });
        match shown {
            Some(layers) => layers,
            None => self.build(bounds, focused),
        }
    }

    /// The color of the frame of a slide in the list, when it would change.
    pub(super) fn proposed_edge(&self, index: usize) -> Option<Color> {
        let p = self.lent.as_ref().filter(|p| p.look != AFTER)?;
        let id = self.editor.presentation().slide_ids().get(index)?;
        (p.new.contains(id) || p.changed.contains_key(id)).then_some(FRAME)
    }

    /// Frames around what is new on the slide shown, and where its cards
    /// have their marks.
    fn proposal_frames(&mut self, layers: &mut Layers) {
        let (Some(g), Some(id)) = (self.geometry, self.editor.current_slide()) else {
            return;
        };
        let Some(scene) = self.editor.scene(self.editor.current()) else {
            return;
        };
        let Some(p) = &mut self.lent else { return };
        let to = g.to_element();
        let width = 1.5 / g.scale;
        let framed = p.look != AFTER;
        let mut items: Vec<Item> = Vec::new();
        for shape in p.changed.get(&id).into_iter().flatten() {
            if let Some(b) = scene.shape(*shape).filter(|_| framed) {
                items.push(to.item(&frame_path(b.frame, &b.affine(), FRAME, width)));
            }
        }
        if framed && p.new.contains(&id) {
            let s = g.slide;
            let around = Rect::new(s.x - 2.0, s.y - 2.0, s.w + 4.0, s.h + 4.0);
            let flat = Affine::IDENTITY;
            items.push(frame_path(around, &flat, FRAME, 2.0));
        }
        layers.open().extend(items);
        let spot = |c: &DeckCard| {
            if !c.slides.contains(&id) {
                return None;
            }
            let own = c.shapes.iter().filter(|s| s.0 == id);
            let boxes = own.filter_map(|s| Some(to.rect(scene.shape(s.1)?.frame)));
            let around = boxes.reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                let (r, d) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
                Rect::new(x, y, r - x, d - y)
            });
            Some((c.card, around.unwrap_or(g.slide)))
        };
        p.spots = p.cards.iter().filter_map(spot).collect();
        p.spots.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    }

    /// A press on the list of slides while it shows new ones. False when
    /// the list is that of the presentation.
    pub(super) fn press_proposed_strip(
        &mut self,
        g: &Geometry,
        at: Point,
        cx: &mut Context<Self>,
    ) -> bool {
        let pressed = self.lend(|v| {
            let i = v.strip(g).thumb_at(at, v.strip_scroll)?;
            Some((i, *v.editor.presentation().slide_ids().get(i)?))
        });
        let Some(pressed) = pressed else {
            return false;
        };
        if let Some((i, id)) = pressed {
            self.look_at_slide(id);
            self.followed = Some(i);
            self.follow_card(id, cx);
        }
        cx.notify();
        true
    }

    /// The bar and the chat speak of the slide that is looked at.
    fn follow_card(&mut self, id: SlideId, cx: &mut Context<Self>) {
        let Some(p) = &mut self.proposed else { return };
        let is_here = |c: &DeckCard| c.slides.contains(&id);
        if p.cards.get(p.at).is_some_and(is_here) {
            return;
        }
        if let Some(at) = p.cards.iter().position(is_here) {
            p.at = at;
            cx.emit(ProposalAsk::Look(p.cards[at].card));
        }
    }

    /// "Slide 3 of 5", counted as the list shows them.
    pub(super) fn proposed_status(&self) -> Option<String> {
        self.proposed_view()?;
        let p = self.proposed.as_ref()?;
        let pres = p.editor.presentation();
        let id = p.viewing.or(self.editor.current_slide())?;
        let n = pres.slide_index(id)? + 1;
        let new = if p.viewing.is_some() {
            ", proposed"
        } else {
            ""
        };
        Some(format!("Slide {n} of {}{new}", pres.slide_ids().len()))
    }

    fn look_at_slide(&mut self, id: SlideId) {
        let real = self.editor.presentation().slide_index(id);
        if let Some(i) = real {
            self.editor.go_to(i);
        }
        if let Some(p) = &mut self.proposed {
            p.viewing = real.is_none().then_some(id);
        }
    }

    /// Scrolls the list with the new slides in it.
    pub(super) fn scroll_proposed_strip(&mut self, dy: f32) -> bool {
        self.lent.is_none() && self.lend(|v| v.scroll_strip(dy)).is_some()
    }

    fn go_to_proposal(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.proposed else {
            return false;
        };
        let Some(card) = p.cards.get(at).cloned() else {
            return false;
        };
        p.at = at;
        let there = |id: &&SlideId| p.editor.presentation().slide(**id).is_some();
        let slide = card.slides.iter().find(there).copied();
        if let Some(id) = slide {
            self.look_at_slide(id);
        }
        cx.emit(ProposalAsk::Look(card.card));
        cx.notify();
        slide.is_some()
    }

    /// The slide of a card, counted as the list shows them.
    pub fn proposal_slide(&self, card: u64) -> Option<usize> {
        let p = self.proposed.as_ref()?;
        let card = p.cards.iter().find(|c| c.card == card)?;
        let pres = p.editor.presentation();
        card.slides.iter().find_map(|id| pres.slide_index(*id))
    }

    /// Goes to the change of a card. False when it has no place here.
    pub fn show_proposal(&mut self, card: u64, cx: &mut Context<Self>) -> bool {
        let cards = self.proposed.as_ref().map(|p| &p.cards);
        let at = cards.and_then(|all| all.iter().position(|c| c.card == card));
        at.is_some_and(|at| self.go_to_proposal(at, cx))
    }

    pub(super) fn press_proposal(
        &mut self,
        what: Press,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = &mut self.proposed else { return };
        window.focus(&self.focus, cx);
        let n = p.cards.len().max(1);
        let card = p.cards.get(p.at).map(|c| c.card);
        match what {
            Press::Back => {
                let at = (p.at + n - 1) % n;
                self.go_to_proposal(at, cx);
            }
            Press::On => {
                let at = (p.at + 1) % n;
                self.go_to_proposal(at, cx);
            }
            Press::Accept | Press::Reject => {
                let Some(card) = card else { return };
                p.go_on = true;
                cx.emit(match what {
                    Press::Accept => ProposalAsk::Accept(card),
                    _ => ProposalAsk::Reject(card),
                });
            }
            Press::AcceptAll => cx.emit(ProposalAsk::AcceptAll),
            Press::RejectAll => cx.emit(ProposalAsk::RejectAll),
            Press::Look(look) => {
                p.look = look;
                if look == BEFORE {
                    p.viewing = None;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_proposals(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let p = self.proposed.as_ref()?;
        let title = match p.told.is_some() && p.told == p.viewing {
            true => "Accept this slide to change it".to_owned(),
            false => p.cards.get(p.at)?.title.clone(),
        };
        let on = cx.listener(|v, what: &Press, window, cx| v.press_proposal(*what, window, cx));
        Some(proposed::bar(
            p.at,
            p.cards.len(),
            title.into(),
            p.look,
            Rc::new(move |what, window: &mut Window, cx: &mut App| on(&what, window, cx)),
        ))
    }
}

/// The marks beside the shapes, over the slide.
pub(super) fn layer(view: Entity<SlidesView>) -> MarkLayer {
    MarkLayer::new("deck-proposal-layer", move |_, _, cx| {
        let v = view.read(cx);
        let p = v.proposed.as_ref().filter(|p| !p.spots.is_empty())?;
        let on = {
            let view = view.clone();
            Rc::new(move |ask: ProposalAsk, window: &mut Window, cx: &mut App| {
                view.update(cx, |v, cx| {
                    window.focus(&v.focus, cx);
                    cx.emit(ask);
                })
            })
        };
        let marks = p.spots.iter().filter_map(|(card, r)| {
            let at = p.cards.iter().position(|c| c.card == *card)?;
            let mark = proposed::mark(*card, &p.cards[at].title, at == p.at, on.clone());
            Some((v.origin.y + px(r.y + 2.0), mark))
        });
        let marks = marks.collect();
        let end = p.spots.iter().map(|s| s.1.x + s.1.w);
        let end = v.origin.x + px(end.fold(0.0, f32::max));
        Some(Beside {
            marks,
            right: Some(Box::new(move |_| end)),
            frames: Vec::new(),
        })
    })
}
