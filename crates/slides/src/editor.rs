//! The presentation editor: the open presentation, which slide is shown,
//! what is selected, and undo that puts the view back as it was.
//!
//! [`Deck`] is the presentation together with its [`View`]; both change
//! only through [`DeckOp`]s, so one [`History`] undoes an edit and returns
//! to the slide and selection it was made on. [`SlideEditor`] adds the
//! renderer and the commands the window sends.

use std::rc::Rc;

use ed_model::history::{Document, History, Transaction};
use ed_model::slide_ops::{SlideOp, SlideTarget};
use ed_model::slides::{
    LayoutId, PlaceholderKind, Presentation, ShapeId, ShapeKind, SlideError, SlideId, TextPos,
};
use ed_model::suggest::{Inspect, Proposed};
use ed_render::{DisplayList, Point};
use ed_text::Shaper;

use crate::scene::{Renderer, SlideScene};

/// Where the user is: the slide shown and what is selected on it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct View {
    pub slide: Option<SlideId>,
    /// Selected shapes of the current slide, in the order picked.
    pub shapes: Vec<ShapeId>,
    /// Text being edited: anchor and head of the text selection.
    pub text: Option<(TextPos, TextPos)>,
    /// Several cells of the selected table: rows and columns of the first
    /// and the last one.
    pub cells: Option<[(usize, usize); 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DeckOp {
    Slide(Box<SlideOp>),
    View(View),
}

/// A presentation and where the user is in it.
#[derive(Clone, Debug, Default)]
pub struct Deck {
    pub pres: Presentation,
    pub view: View,
    /// What was done, for a second editor that follows this one.
    pub(crate) ops: Option<Vec<SlideOp>>,
}

impl Document for Deck {
    type Op = DeckOp;
    type Error = SlideError;

    fn apply(&mut self, op: &DeckOp) -> Result<DeckOp, SlideError> {
        match op {
            DeckOp::Slide(op) => {
                let inverse = self.pres.apply(op)?;
                if let Some(ops) = &mut self.ops {
                    ops.push(SlideOp::clone(op));
                }
                Ok(DeckOp::Slide(Box::new(inverse)))
            }
            DeckOp::View(v) => Ok(DeckOp::View(std::mem::replace(&mut self.view, v.clone()))),
        }
    }
}

/// Why suggested operations were not applied. The presentation is
/// unchanged.
#[derive(Debug, thiserror::Error)]
pub enum AcceptError {
    /// This content is not what the suggestion was based on any more.
    #[error("the presentation changed since this was suggested")]
    Conflict(SlideTarget),
    #[error(transparent)]
    Failed(#[from] SlideError),
}

pub struct SlideEditor<S: Shaper> {
    pub(crate) deck: Deck,
    pub(crate) history: History<Deck>,
    pub(crate) trial: Option<crate::trial::Trial>,
    pub(crate) renderer: Renderer<S>,
    /// Goes up with every change to the presentation.
    changes: u64,
    /// Text the input method is composing: paragraph and byte range.
    pub(crate) composition: Option<(usize, std::ops::Range<usize>)>,
    /// Formatting chosen with no text selected, for the next typing.
    pub(crate) pending: Vec<ed_model::doc::CharProp>,
    /// Where Up and Down aim, across lines of different lengths.
    pub(crate) goal_x: Option<f32>,
    /// The colors the variants were made from when one was chosen last.
    pub(crate) variants_of: Option<crate::design::Colors>,
    /// The effect chosen in the list: which one of this shape's.
    pub(crate) effect_chosen: Option<(SlideId, ShapeId, usize)>,
}

impl<S: Shaper> SlideEditor<S> {
    pub fn new(shaper: S, pres: Presentation) -> Self {
        let mut e = SlideEditor {
            deck: Deck::default(),
            history: History::new(),
            trial: None,
            renderer: Renderer::new(shaper),
            changes: 0,
            composition: None,
            pending: Vec::new(),
            goal_x: None,
            variants_of: None,
            effect_chosen: None,
        };
        e.set_presentation(pres);
        e
    }

    /// Puts another presentation in the editor, on its first slide, with an
    /// empty history.
    pub fn set_presentation(&mut self, pres: Presentation) {
        let first = pres.slide_ids().first().copied();
        self.deck = Deck {
            pres,
            view: View {
                slide: first,
                ..View::default()
            },
            ops: None,
        };
        self.history = History::new();
        self.trial = None;
        self.renderer.clear();
        self.changes += 1;
        self.reset_typing();
    }

    pub fn presentation(&self) -> &Presentation {
        &self.deck.pres
    }

    pub fn view(&self) -> &View {
        &self.deck.view
    }

    pub fn shaper(&self) -> &S {
        self.renderer.shaper()
    }

    pub fn renderer(&self) -> &Renderer<S> {
        &self.renderer
    }

    /// Goes up with every change: edits, undo, redo, a new presentation.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    // ---- History ----

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) -> bool {
        self.end_trial();
        let done = self.history.undo(&mut self.deck).unwrap_or(false);
        self.after_history(done)
    }

    pub fn redo(&mut self) -> bool {
        self.end_trial();
        let done = self.history.redo(&mut self.deck).unwrap_or(false);
        self.after_history(done)
    }

    fn after_history(&mut self, done: bool) -> bool {
        if done {
            self.changes += 1;
            self.repair_view();
            self.composition = None;
            self.pending.clear();
            self.goal_x = None;
        }
        done
    }

    /// After the presentation was changed from outside.
    pub(crate) fn touched(&mut self) {
        self.changes += 1;
        self.repair_view();
    }

    pub fn is_modified(&self) -> bool {
        self.history.is_modified()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    pub fn mark_unsaved(&mut self) {
        self.history.mark_unsaved();
    }

    /// The next edit starts a new undo step.
    pub fn end_merge(&mut self) {
        self.history.end_merge();
    }

    /// Applies `ops` as one undo step that also records the view before
    /// and `after` it. Nothing changes if an operation fails.
    pub fn edit(
        &mut self,
        label: &str,
        merge: Option<u64>,
        ops: Vec<SlideOp>,
        after: impl FnOnce(&Presentation, &View) -> View,
    ) -> Result<(), SlideError> {
        if ops.is_empty() {
            return Ok(());
        }
        self.end_trial();
        let before = self.deck.view.clone();
        let mut touched: Vec<_> = ops.iter().filter_map(crate::body::touched).collect();
        touched.dedup();
        let Renderer { shaper, fonts, .. } = &mut self.renderer;
        let run = |tx: &mut Transaction<'_, Deck>| -> Result<(), SlideError> {
            tx.apply(&DeckOp::View(before.clone()))?;
            for op in ops {
                tx.apply(&DeckOp::Slide(Box::new(op)))?;
            }
            for shape in touched {
                if let Some(op) = crate::body::fit(shaper, fonts, &tx.doc().pres, shape) {
                    tx.apply(&DeckOp::Slide(Box::new(op)))?;
                }
            }
            let view = after(&tx.doc().pres, &tx.doc().view);
            tx.apply(&DeckOp::View(view))
        };
        let r = match merge {
            Some(key) => self
                .history
                .transact_merging(&mut self.deck, label, key, run),
            None => self.history.transact(&mut self.deck, label, run),
        };
        if r.is_ok() {
            self.changes += 1;
            self.repair_view();
        }
        r
    }

    /// Applies suggested operations as one undo step, comparing the content
    /// each was based on with the presentation as it is by then. On a
    /// conflict or an error nothing changes. Shows the last slide added.
    pub fn accept_proposed(
        &mut self,
        label: &str,
        ops: &[&Proposed<Presentation>],
    ) -> Result<(), AcceptError> {
        self.end_trial();
        let before = self.deck.view.clone();
        self.history.end_merge();
        let r = self.history.transact(&mut self.deck, label, |tx| {
            tx.apply(&DeckOp::View(before.clone()))?;
            let mut added = None;
            for p in ops {
                for change in &p.changes {
                    let same =
                        || Presentation::same(&change.old, &tx.doc().pres.read(&change.target));
                    if Presentation::minds(&p.op, &change.target) && !same() {
                        return Err(AcceptError::Conflict(change.target.clone()));
                    }
                }
                let op = tx.doc().pres.placed(p);
                tx.apply(&DeckOp::Slide(Box::new(op)))?;
                if let SlideOp::InsertSlide { id, .. } = &p.op {
                    added = Some(*id);
                }
            }
            let added = added.filter(|id| tx.doc().pres.slide(*id).is_some());
            let view = match added {
                Some(_) => View {
                    slide: added,
                    ..View::default()
                },
                // The text under the caret may be another now.
                None => View {
                    text: None,
                    ..before.clone()
                },
            };
            tx.apply(&DeckOp::View(view))?;
            Ok(())
        });
        self.history.end_merge();
        if r.is_ok() {
            self.changes += 1;
            self.repair_view();
            self.reset_typing();
        }
        r
    }

    /// Keeps the view pointing at things that exist.
    pub(crate) fn repair_view(&mut self) {
        let pres = &self.deck.pres;
        let v = &mut self.deck.view;
        if v.slide.is_none_or(|s| pres.slide(s).is_none()) {
            v.slide = pres.slide_ids().first().copied();
            v.shapes.clear();
            v.text = None;
        }
        let Some(slide) = v.slide.and_then(|s| pres.slide(s)) else {
            v.shapes.clear();
            v.text = None;
            return;
        };
        v.shapes.retain(|id| slide.find_shape(*id).is_some());
        if let Some((a, h)) = v.text
            && (a.loc.slide != v.slide.unwrap_or(SlideId(0))
                || pres.check_text_pos(a).is_err()
                || pres.check_text_pos(h).is_err())
        {
            v.text = None;
        }
        let table = match v.shapes[..] {
            [id] => slide.find_shape(id).and_then(|s| s.table()),
            _ => None,
        };
        let there = |at: &[(usize, usize); 2]| {
            table.is_some_and(|t| at.iter().all(|(r, c)| t.cell(*r, *c).is_some()))
        };
        if v.text.is_some() || !v.cells.as_ref().is_some_and(there) {
            v.cells = None;
        }
    }

    // ---- Slides ----

    /// Index of the slide shown.
    pub fn current(&self) -> usize {
        self.deck
            .view
            .slide
            .and_then(|s| self.deck.pres.slide_index(s))
            .unwrap_or(0)
    }

    pub fn current_slide(&self) -> Option<SlideId> {
        self.deck.view.slide
    }

    pub fn slide_count(&self) -> usize {
        self.deck.pres.slide_ids().len()
    }

    /// Shows the slide at `index`, with nothing selected. Not an edit.
    pub fn go_to(&mut self, index: usize) {
        let Some(&id) = self
            .deck
            .pres
            .slide_ids()
            .get(index.min(self.slide_count().saturating_sub(1)))
        else {
            return;
        };
        self.deck.view = View {
            slide: Some(id),
            ..View::default()
        };
        self.reset_typing();
    }

    /// "Slide 2 of 8".
    pub fn status(&self) -> String {
        let n = self.slide_count();
        if n == 0 {
            return "No slides".into();
        }
        format!("Slide {} of {}", self.current() + 1, n)
    }

    /// The layouts a new slide can take, with their names, in the
    /// master's order.
    pub fn layouts(&self) -> Vec<(LayoutId, String)> {
        let pres = &self.deck.pres;
        pres.masters
            .values()
            .flat_map(|m| m.layouts.iter())
            .filter_map(|id| Some((*id, pres.layouts.get(id)?.name.clone())))
            .collect()
    }

    /// A new slide from `layout` after the current one, shown.
    pub fn add_slide(&mut self, layout: LayoutId) -> Result<(), SlideError> {
        let index = if self.slide_count() == 0 {
            0
        } else {
            self.current() + 1
        };
        let mut op = self.deck.pres.add_slide(layout, index)?;
        let footers = self.footers_after(self.deck.view.slide);
        let id = match &mut op {
            SlideOp::InsertSlide { id, slide, .. } => {
                self.deck.pres.add_footers(slide, &footers);
                *id
            }
            _ => unreachable!("add_slide inserts a slide"),
        };
        self.edit("New slide", None, vec![op], move |_, _| View {
            slide: Some(id),
            ..View::default()
        })
    }

    /// A copy of the current slide after it, shown.
    pub fn duplicate_slide(&mut self) -> Result<(), SlideError> {
        let Some(cur) = self.deck.view.slide else {
            return Ok(());
        };
        let op = self.deck.pres.duplicate_slide(cur)?;
        let id = match &op {
            SlideOp::InsertSlide { id, .. } => *id,
            _ => unreachable!("duplicate_slide inserts a slide"),
        };
        self.edit("Duplicate slide", None, vec![op], move |_, _| View {
            slide: Some(id),
            ..View::default()
        })
    }

    /// Deletes the current slide and shows the one now in its place.
    pub fn delete_slide(&mut self) -> Result<(), SlideError> {
        let Some(cur) = self.deck.view.slide else {
            return Ok(());
        };
        let index = self.current();
        self.edit(
            "Delete slide",
            None,
            vec![SlideOp::DeleteSlide { id: cur }],
            move |pres, _| View {
                slide: pres
                    .slide_ids()
                    .get(index.min(pres.slide_ids().len().saturating_sub(1)))
                    .copied(),
                ..View::default()
            },
        )
    }

    /// Moves the current slide to `index`.
    pub fn move_slide(&mut self, index: usize) -> Result<(), SlideError> {
        let Some(cur) = self.deck.view.slide else {
            return Ok(());
        };
        if index == self.current() || index >= self.slide_count() {
            return Ok(());
        }
        let op = self.deck.pres.move_slide_op(cur, index)?;
        self.edit("Move slide", None, vec![op], move |_, v| View {
            slide: Some(cur),
            ..v.clone()
        })
    }

    /// Moves slides together, in their order, to the gap before slide `gap`
    /// (the number of slides for the end). The shown slide stays.
    pub fn move_slides(&mut self, ids: &[SlideId], gap: usize) -> Result<(), SlideError> {
        let order = self.deck.pres.slide_ids().to_vec();
        let moving: Vec<SlideId> = order.iter().copied().filter(|i| ids.contains(i)).collect();
        let gap = gap.min(order.len());
        let before = order[..gap].iter().filter(|i| ids.contains(i)).count();
        let to = gap - before;
        if moving.is_empty() || order[to..].starts_with(&moving) {
            return Ok(());
        }
        let view = self.deck.view.clone();
        self.history.end_merge();
        let r = self.history.transact(
            &mut self.deck,
            "Move slides",
            |tx| -> Result<(), SlideError> {
                tx.apply(&DeckOp::View(view.clone()))?;
                // Those from before the gap first, each to just before it,
                // then the ones after it.
                let (first, rest) = moving.split_at(before);
                for id in first {
                    let op = tx.doc().pres.move_slide_op(*id, gap - 1)?;
                    tx.apply(&DeckOp::Slide(Box::new(op)))?;
                }
                for (i, id) in rest.iter().enumerate() {
                    let op = tx.doc().pres.move_slide_op(*id, gap + i)?;
                    tx.apply(&DeckOp::Slide(Box::new(op)))?;
                }
                tx.apply(&DeckOp::View(view.clone()))
            },
        );
        self.history.end_merge();
        if r.is_ok() {
            self.changes += 1;
            self.repair_view();
        }
        r
    }

    /// Deletes several slides in one undo step.
    pub fn delete_slides(&mut self, ids: &[SlideId]) -> Result<(), SlideError> {
        let first = ids
            .iter()
            .filter_map(|id| self.deck.pres.slide_index(*id))
            .min();
        let Some(first) = first else {
            return Ok(());
        };
        let ops = ids.iter().map(|id| SlideOp::DeleteSlide { id: *id });
        let ops = ops.collect();
        self.history.end_merge();
        self.edit("Delete slides", None, ops, move |pres, _| View {
            slide: pres
                .slide_ids()
                .get(first.min(pres.slide_ids().len().saturating_sub(1)))
                .copied(),
            ..View::default()
        })
    }

    /// Hides the current slide from the slide show, or shows it again.
    pub fn toggle_hidden(&mut self) -> Result<(), SlideError> {
        let Some(cur) = self.deck.view.slide else {
            return Ok(());
        };
        let hidden = self.deck.pres.slide(cur).is_some_and(|s| s.hidden);
        let label = if hidden { "Show slide" } else { "Hide slide" };
        self.edit(
            label,
            None,
            vec![SlideOp::SetHidden {
                slide: cur,
                hidden: !hidden,
            }],
            |_, v| v.clone(),
        )
    }

    pub fn is_hidden(&self, index: usize) -> bool {
        self.deck
            .pres
            .slide_ids()
            .get(index)
            .and_then(|s| self.deck.pres.slide(*s))
            .is_some_and(|s| s.hidden)
    }

    // ---- Drawing ----

    /// The slide at `index` laid out.
    pub fn scene(&mut self, index: usize) -> Option<Rc<SlideScene>> {
        let id = *self.deck.pres.slide_ids().get(index)?;
        self.renderer.straight = self.straight();
        self.renderer.scene(&self.deck.pres, id)
    }

    /// The slide at `index`, `scale` window pixels per slide pixel, its top
    /// left at `origin`; `editing` adds placeholder prompts.
    pub fn slide_list(
        &mut self,
        index: usize,
        scale: f32,
        origin: Point,
        editing: bool,
    ) -> DisplayList {
        let Some(&id) = self.deck.pres.slide_ids().get(index) else {
            return DisplayList::default();
        };
        let hide = self.editing_text().map(|l| l.shape);
        self.renderer.straight = self.straight();
        self.renderer
            .display_list(&self.deck.pres, id, scale, origin, editing, hide)
    }

    /// Slide size in slide pixels.
    pub fn slide_size(&self) -> (f32, f32) {
        (
            crate::px(self.deck.pres.size.width),
            crate::px(self.deck.pres.size.height),
        )
    }

    /// Fonts drawn with a stand-in, for telling the user.
    pub fn substituted_fonts(&self) -> Vec<String> {
        self.renderer.substituted_fonts()
    }

    // ---- For the AI ----

    /// Every slide's text: a heading line per slide, then each shape's
    /// and table cell's paragraphs.
    pub fn text(&self) -> String {
        let pres = &self.deck.pres;
        let mut out = String::new();
        for (i, id) in pres.slide_ids().iter().enumerate() {
            let Some(s) = pres.slide(*id) else { continue };
            out.push_str(&format!(
                "Slide {}{}\n",
                i + 1,
                if s.hidden { " (hidden)" } else { "" }
            ));
            for shape in &s.shapes {
                match &shape.kind {
                    ShapeKind::Auto(a) => {
                        if let Some(t) = &a.text {
                            let text = t.to_plain().replace('\u{FFFC}', "");
                            if !text.trim().is_empty() {
                                let title = shape.placeholder.as_ref().is_some_and(|p| {
                                    p.kind.master_kind() == PlaceholderKind::Title
                                });
                                if title {
                                    out.push_str("Title: ");
                                }
                                out.push_str(&text);
                                out.push('\n');
                            }
                        }
                    }
                    ShapeKind::Table(t) => {
                        for row in &t.rows {
                            let cells: Vec<String> =
                                row.cells.iter().map(|c| c.text.to_plain()).collect();
                            out.push_str(&cells.join(" | "));
                            out.push('\n');
                        }
                    }
                    _ => {}
                }
            }
            if let Some(notes) = &s.notes
                && !notes.trim().is_empty()
            {
                out.push_str("Notes: ");
                out.push_str(notes);
                out.push('\n');
            }
            out.push('\n');
        }
        out
    }
}
