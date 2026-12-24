//! Suggestions on the Word page and on slides, tracked as cards until they
//! are accepted or rejected. `review.rs` does the same for spreadsheets,
//! where cells move; blocks, slides and shapes have ids that stay.
//!
//! Each request works on a copy taken when it starts. A suggestion records
//! the content it was based on. While that content is as it was, it can be
//! accepted; once the user changes it, the card says so. Accepting compares
//! again, so an edit is never overwritten.

use std::collections::HashMap;

use ed_ai_tools::diff_words;
use ed_editor::rich::{Waiting, blocks_of, proposer};
use ed_model::doc::{Block, BlockId, Doc, OBJECT};
use ed_model::doc_ops::{DocOp, DocTarget, DocValue};
use ed_model::history::History;
use ed_model::slide_ops::{SlideOp, SlideTarget, SlideValue};
use ed_model::slides::{Presentation, Shape, ShapeKind, SlideId};
use ed_model::suggest::{Inspect, Proposed, SuggestionId, Suggestions};
use ed_ui::chat::{Card, CardRow, CardState, Drawing};

use crate::deck::{DeckCard, DeckWaiting};

/// Changes listed on a card; the rest are counted.
const ROWS_SHOWN: usize = 8;
/// Longest text on one side of a row, in characters.
const ROW_CHARS: usize = 120;
/// Longest preview of proposed text, in characters.
const PREVIEW_CHARS: usize = 3_000;

type Merged<D> = Vec<(
    <D as Inspect>::Target,
    <D as Inspect>::Value,
    <D as Inspect>::Value,
)>;

/// What a kind of document tells about suggestions on it.
pub trait Page: Inspect + Clone {
    /// Where to look for a change: a paragraph, a slide.
    type Place: Copy;
    /// The changes as rows: place, old, new.
    fn rows(ops: &[Proposed<Self>]) -> Vec<CardRow>;
    /// The proposed text in full, when rows cut it short.
    fn preview(ops: &[Proposed<Self>]) -> String;
    /// Places a suggestion is about, the best first. Not all exist.
    fn places(ops: &[Proposed<Self>]) -> Vec<Self::Place>;
    /// What a target is with its verb, for "... changed since this was
    /// suggested".
    fn name(target: &Self::Target) -> &'static str;
    /// Whether an operation would do harm when `target` is no longer as it
    /// was.
    fn minds(_: &Self::Op, _: &Self::Target) -> bool {
        true
    }
    /// The operation as it has to be for the document as it is now.
    fn placed(&self, p: &Proposed<Self>) -> Self::Op {
        p.op.clone()
    }
}

/// Content a suggestion was based on.
struct Basis<D: Page> {
    target: D::Target,
    value: D::Value,
    /// Cards of the same request that made it so; until they are accepted
    /// the document cannot match.
    needs: Vec<usize>,
}

struct Batch<D: Page> {
    /// As the request found it, until it ends.
    snapshot: Option<D>,
    /// `None` until the request ends.
    list: Option<Suggestions<D>>,
}

struct Tracked<D: Page> {
    batch: usize,
    id: SuggestionId,
    label: String,
    state: CardState,
    message: Option<String>,
    basis: Vec<Basis<D>>,
    picture: Option<Drawing>,
}

/// The cards of one conversation. A card's id is its index.
pub struct PageReview<D: Page> {
    batches: Vec<Batch<D>>,
    cards: Vec<Tracked<D>>,
}

impl<D: Page> Default for PageReview<D> {
    fn default() -> Self {
        Self {
            batches: Vec::new(),
            cards: Vec::new(),
        }
    }
}

impl<D: Page> PageReview<D> {
    /// Starts a batch for a request working on `snapshot`.
    pub fn open_batch(&mut self, snapshot: D) -> usize {
        self.batches.push(Batch {
            snapshot: Some(snapshot),
            list: None,
        });
        self.batches.len() - 1
    }

    /// A suggestion reported while the request runs. It can be reviewed
    /// once [`PageReview::fill`] has its content.
    pub fn add(&mut self, batch: usize, id: SuggestionId, label: &str) -> u64 {
        self.cards.push(Tracked {
            batch,
            id,
            label: label.to_owned(),
            state: CardState::Waiting,
            message: None,
            basis: Vec::new(),
            picture: None,
        });
        (self.cards.len() - 1) as u64
    }

    /// The request ended with these suggestions. Returns the cards made for
    /// suggestions that were not reported while it ran. Call
    /// [`PageReview::check`] afterwards.
    pub fn fill(&mut self, batch: usize, list: Suggestions<D>) -> Vec<u64> {
        if batch >= self.batches.len() {
            return Vec::new();
        }
        let known = |id| self.cards.iter().any(|c| c.batch == batch && c.id == id);
        let missing: Vec<(SuggestionId, String)> = list
            .iter()
            .filter(|s| !known(s.id()))
            .map(|s| (s.id(), s.label().to_owned()))
            .collect();
        let added = missing
            .into_iter()
            .map(|(id, label)| self.add(batch, id, &label))
            .collect();
        let mut order: Vec<usize> = (0..self.cards.len())
            .filter(|&i| self.cards[i].batch == batch && self.cards[i].state == CardState::Waiting)
            .collect();
        order.sort_by_key(|&i| self.cards[i].id);
        for &i in &order {
            let card = &mut self.cards[i];
            match list.get(card.id) {
                Some(s) => {
                    let all = s.ops().iter();
                    let all = all.flat_map(|p| p.changes.iter().map(move |c| (&p.op, c)));
                    let mut seen: Vec<&D::Target> = Vec::new();
                    for (op, change) in all {
                        if seen.contains(&&change.target) {
                            continue;
                        }
                        seen.push(&change.target);
                        if D::minds(op, &change.target) {
                            card.basis.push(Basis {
                                target: change.target.clone(),
                                value: change.old.clone(),
                                needs: Vec::new(),
                            });
                        }
                    }
                    card.state = CardState::Pending;
                }
                None => {
                    card.state = CardState::Outdated;
                    card.message = Some("This suggestion was not kept.".to_owned());
                }
            }
        }
        // Going through the suggestions in order shows which of them made
        // the content a later one is based on.
        let Some(mut doc) = self.batches[batch].snapshot.take() else {
            return added;
        };
        for (k, &i) in order.iter().enumerate() {
            let Some(s) = list.get(self.cards[i].id) else {
                continue;
            };
            // What a step finds as an earlier step of the same suggestion
            // left it, such as a cover it just put in, is not the user's.
            let there = |b: &Basis<D>| D::same(&b.value, &doc.read(&b.target));
            self.cards[i].basis.retain(there);
            let later = &order[k + 1..];
            let read = |doc: &D, cards: &[Tracked<D>]| -> Vec<D::Value> {
                later
                    .iter()
                    .flat_map(|&j| cards[j].basis.iter().map(|b| doc.read(&b.target)))
                    .collect()
            };
            let before = read(&doc, &self.cards);
            for p in s.ops() {
                // It worked for the request, on the same content.
                let _ = doc.apply(&p.op);
            }
            let after = read(&doc, &self.cards);
            let mut changed = before.iter().zip(&after).map(|(a, b)| !D::same(a, b));
            for &j in later {
                for b in &mut self.cards[j].basis {
                    if changed.next() == Some(true) {
                        b.needs.push(i);
                    }
                }
            }
        }
        self.batches[batch].list = Some(list);
        added
    }

    /// How a suggestion of the batch would look.
    pub fn set_picture(&mut self, batch: usize, id: SuggestionId, picture: Drawing) {
        let mut all = self.cards.iter_mut();
        if let Some(c) = all.find(|c| c.batch == batch && c.id == id) {
            c.picture = Some(picture);
        }
    }

    fn ops(&self, i: usize) -> Option<&[Proposed<D>]> {
        let card = self.cards.get(i)?;
        let list = self.batches.get(card.batch)?.list.as_ref()?;
        list.get(card.id).map(|s| s.ops())
    }

    /// Compares what waiting suggestions were based on with `doc`. Call
    /// after every change to it. A suggestion becomes valid again when the
    /// user undoes the edit that outdated it. Returns whether a card
    /// changed.
    pub fn check(&mut self, doc: &D) -> bool {
        let mut changed = false;
        for i in 0..self.cards.len() {
            if !matches!(
                self.cards[i].state,
                CardState::Pending | CardState::Outdated
            ) || self.ops(i).is_none()
            {
                continue;
            }
            let reason = self.outdated_reason(i, doc);
            let card = &mut self.cards[i];
            let state = match reason {
                Some(_) => CardState::Outdated,
                None => CardState::Pending,
            };
            if card.state != state || card.message != reason {
                changed = true;
                card.state = state;
                card.message = reason;
            }
        }
        changed
    }

    fn outdated_reason(&self, i: usize, doc: &D) -> Option<String> {
        for b in &self.cards[i].basis {
            let state = |n: &usize| self.cards[*n].state;
            if b.needs
                .iter()
                .any(|n| matches!(state(n), CardState::Rejected | CardState::Outdated))
            {
                return Some(
                    "Outdated: it builds on a change that was rejected or is outdated.".into(),
                );
            }
            let ready = b.needs.iter().all(|n| state(n) == CardState::Accepted);
            if ready && !D::same(&b.value, &doc.read(&b.target)) {
                return Some(format!(
                    "Outdated: {} changed since this was suggested.",
                    D::name(&b.target)
                ));
            }
        }
        None
    }

    /// The first change this one builds on that is not accepted yet.
    fn waits_for(&self, i: usize) -> Option<usize> {
        self.cards[i]
            .basis
            .iter()
            .flat_map(|b| &b.needs)
            .copied()
            .filter(|n| self.cards[*n].state != CardState::Accepted)
            .min()
    }

    /// Applies one suggestion through `apply`, which must make it one undo
    /// step or change nothing. Call [`PageReview::check`] afterwards.
    pub fn accept(
        &mut self,
        card: u64,
        apply: impl FnOnce(&str, &[&Proposed<D>]) -> Result<(), String>,
    ) -> Result<(), String> {
        let i = card as usize;
        let Some(c) = self.cards.get(i) else {
            return Err("There is no such suggestion.".into());
        };
        if c.state != CardState::Pending {
            return Err("This suggestion can no longer be accepted.".into());
        }
        let result = match (self.waits_for(i), self.ops(i)) {
            (Some(need), _) => Err(format!(
                "Accept \u{201c}{}\u{201d} first: this change builds on it.",
                self.cards[need].label
            )),
            (None, Some(ops)) => apply(&c.label, &ops.iter().collect::<Vec<_>>()),
            (None, None) => Err("This suggestion can no longer be accepted.".into()),
        };
        let card = &mut self.cards[i];
        match &result {
            Ok(()) => {
                card.state = CardState::Accepted;
                card.message = None;
            }
            Err(e) => card.message = Some(e.clone()),
        }
        result
    }

    /// Applies every suggestion that fits `doc` together with those before
    /// it, oldest first, as one step through `apply`. The others stay.
    /// Returns how many were applied.
    pub fn accept_all(
        &mut self,
        doc: &D,
        apply: impl FnOnce(&str, &[&Proposed<D>]) -> Result<(), String>,
    ) -> Result<usize, String> {
        let chosen = self.fitting(doc).1;
        if chosen.is_empty() {
            return Ok(0);
        }
        let ops: Vec<&Proposed<D>> = chosen
            .iter()
            .filter_map(|&i| self.ops(i))
            .flatten()
            .collect();
        apply("Accept all suggestions", &ops)?;
        for &i in &chosen {
            self.cards[i].state = CardState::Accepted;
            self.cards[i].message = None;
        }
        Ok(chosen.len())
    }

    /// `doc` with every waiting suggestion that fits it together with those
    /// before it, and which cards these are, the oldest first.
    fn fitting(&self, doc: &D) -> (D, Vec<usize>) {
        let mut trial = doc.clone();
        let mut history = History::new();
        let mut chosen: Vec<usize> = Vec::new();
        for i in 0..self.cards.len() {
            let ready = self.cards[i].state == CardState::Pending
                && self.cards[i]
                    .basis
                    .iter()
                    .flat_map(|b| &b.needs)
                    .all(|n| self.cards[*n].state == CardState::Accepted || chosen.contains(n));
            let Some(ops) = self.ops(i).filter(|_| ready) else {
                continue;
            };
            let fits = history.transact(&mut trial, "", |tx| {
                for p in ops {
                    let mut minded = p.changes.iter().filter(|c| D::minds(&p.op, &c.target));
                    if minded.any(|c| !D::same(&c.old, &tx.doc().read(&c.target))) {
                        return Err(());
                    }
                    let op = tx.doc().placed(p);
                    tx.apply(&op).map_err(|_| ())?;
                }
                Ok(())
            });
            if fits.is_ok() {
                chosen.push(i);
            }
        }
        (trial, chosen)
    }

    /// The cards that wait to be accepted.
    pub fn open_cards(&self) -> Vec<u64> {
        let open = |i: &usize| self.cards[*i].state == CardState::Pending;
        let all = (0..self.cards.len()).filter(open);
        all.filter(|i| self.ops(*i).is_some())
            .map(|i| i as u64)
            .collect()
    }

    /// Call [`PageReview::check`] afterwards.
    pub fn reject(&mut self, card: u64) {
        if let Some(c) = self.cards.get_mut(card as usize)
            && matches!(c.state, CardState::Pending | CardState::Outdated)
        {
            c.state = CardState::Rejected;
        }
    }

    pub fn reject_all(&mut self) {
        for i in 0..self.cards.len() {
            self.reject(i as u64);
        }
    }

    /// What the cards still to be reviewed are based on.
    pub fn needed(&self) -> Vec<D::Target> {
        let open = |c: &&Tracked<D>| c.state == CardState::Pending;
        let all = self.cards.iter().filter(open);
        all.flat_map(|c| c.basis.iter().map(|b| b.target.clone()))
            .collect()
    }

    /// Cards that can be accepted right now.
    pub fn acceptable(&self) -> usize {
        (0..self.cards.len())
            .filter(|&i| self.cards[i].state == CardState::Pending && self.waits_for(i).is_none())
            .count()
    }

    /// Where a card's change is or was, the best place first.
    pub fn places(&self, card: u64) -> Vec<D::Place> {
        self.ops(card as usize).map(D::places).unwrap_or_default()
    }

    /// The proposed text in full, while the card can still be accepted and
    /// its rows do not show it all.
    pub fn preview(&self, card: u64) -> Option<String> {
        let i = card as usize;
        let ops = self.ops(i)?;
        if self.cards[i].state != CardState::Pending {
            return None;
        }
        let text = D::preview(ops);
        let long = text.chars().nth(24).is_some() || text.contains('\n');
        long.then(|| cut(text.trim_end(), PREVIEW_CHARS))
    }

    /// What the chat shows for a card.
    pub fn card(&self, card: u64) -> Option<Card> {
        let c = self.cards.get(card as usize)?;
        let mut rows = self.ops(card as usize).map(D::rows).unwrap_or_default();
        if c.picture.is_some() {
            rows.retain(|r| r.new.as_ref() != NO_WORDS);
        }
        let more = rows.len().saturating_sub(ROWS_SHOWN);
        rows.truncate(ROWS_SHOWN);
        Some(Card {
            id: card,
            title: c.label.clone().into(),
            rows,
            more,
            picture: c.picture.clone(),
            state: c.state,
            message: c.message.clone().map(Into::into),
        })
    }
}

impl PageReview<Presentation> {
    /// The presentation with everything accepted that waits and fits; none
    /// when nothing does.
    pub fn waiting(&self, pres: &Presentation) -> Option<DeckWaiting> {
        let (new, chosen) = self.fitting(pres);
        if chosen.is_empty() {
            return None;
        }
        let place = |id: &SlideId| {
            let at = new.slide_index(*id).map(|i| (0, i));
            at.unwrap_or_else(|| (1, pres.slide_index(*id).unwrap_or(usize::MAX)))
        };
        let card = |i: usize| {
            let ops = self.ops(i).unwrap_or_default();
            let mut slides = Presentation::places(ops);
            slides.sort_by_key(place);
            slides.dedup();
            let changes = ops.iter().flat_map(|p| &p.changes);
            let shapes = changes.filter_map(|c| match c.target {
                SlideTarget::Shape(slide, shape) if c.old != c.new => Some((slide, shape)),
                _ => None,
            });
            let mut shapes: Vec<_> = shapes.collect();
            shapes.dedup();
            DeckCard {
                card: i as u64,
                title: self.cards[i].label.clone(),
                slides,
                shapes,
            }
        };
        let mut cards: Vec<DeckCard> = chosen.into_iter().map(card).collect();
        cards.sort_by_key(|c| c.slides.first().map(place));
        Some(DeckWaiting { pres: new, cards })
    }
}

/// What the page shows of waiting cards, and their titles in its order.
pub type OnPage = (Waiting, Vec<(u64, String)>);

impl PageReview<Doc> {
    /// `doc` with everything that waits marked in it; none when nothing
    /// that waits fits.
    pub fn waiting(&self, doc: &Doc) -> Option<OnPage> {
        let (new, chosen) = self.fitting(doc);
        if chosen.is_empty() {
            return None;
        }
        let blocks = |i: usize| {
            let ops = self.ops(i).unwrap_or_default();
            ops.iter().flat_map(blocks_of).collect::<Vec<BlockId>>()
        };
        let mut cards: Vec<(usize, Vec<BlockId>)> =
            chosen.into_iter().map(|i| (i, blocks(i))).collect();
        let touched: Vec<BlockId> = cards.iter().flat_map(|c| c.1.iter().copied()).collect();
        let marked = new.marked_since(doc, &touched, &proposer());
        let mut places: HashMap<BlockId, usize> =
            touched.into_iter().map(|b| (b, usize::MAX)).collect();
        for (n, b) in marked.blocks_in_order().into_iter().enumerate() {
            if let Some(place) = places.get_mut(&b) {
                *place = n;
            }
        }
        let place = |b: &BlockId| places.get(b).copied().unwrap_or(usize::MAX);
        for (_, blocks) in &mut cards {
            blocks.retain(|b| place(b) != usize::MAX && doc.block(*b) != marked.block(*b));
            blocks.sort_by_key(place);
            blocks.dedup();
        }
        // Those without a place on the page come last.
        cards.sort_by_key(|(_, b)| b.first().map_or(usize::MAX, place));
        let titles = cards.iter();
        let titles = titles.map(|(i, _)| (*i as u64, self.cards[*i].label.clone()));
        let titles = titles.collect();
        let cards = cards.into_iter().map(|(i, b)| (i as u64, b)).collect();
        Some((Waiting { doc: marked, cards }, titles))
    }
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}\u{2026}", &text[..i]),
        None => text.to_owned(),
    }
}

/// Instead of text where only such a thing is.
const NO_WORDS: &str = "(a note or picture)";

/// Text without the places of notes and pictures, which have no letters.
fn words(text: &str) -> String {
    let words = text.replace(OBJECT, "");
    match words.trim().is_empty() && text.contains(OBJECT) {
        true => NO_WORDS.to_owned(),
        false => words,
    }
}

/// Text for a row, in one line.
fn line(text: &str) -> String {
    let text = words(text).replace(char::is_whitespace, " ");
    cut(text.trim(), ROW_CHARS)
}

fn row(place: &str, old: &str, new: &str) -> CardRow {
    let (before, mut after) = (line(old), line(new));
    let count = |t: &str| t.matches(OBJECT).count();
    if before == after && count(new) > count(old) {
        after.push_str(" (with a note or picture)");
    }
    CardRow {
        place: place.to_owned().into(),
        old: before.into(),
        new: after.into(),
    }
}

/// Each target with its content before the first and after the last change.
fn merged<D: Page>(ops: &[Proposed<D>]) -> Merged<D> {
    let mut out: Merged<D> = Vec::new();
    for change in ops.iter().flat_map(|p| &p.changes) {
        match out.iter_mut().find(|(t, ..)| *t == change.target) {
            Some(entry) => entry.2 = change.new.clone(),
            None => out.push((
                change.target.clone(),
                change.old.clone(),
                change.new.clone(),
            )),
        }
    }
    out
}

/// One row per group of changed words, with a word beside it where only
/// adding or only removing would show nothing on one side.
fn text_rows(place: &str, old: &str, new: &str, rows: &mut Vec<CardRow>) {
    if old.trim().is_empty() {
        for line in new.lines().filter(|l| !l.trim().is_empty()) {
            rows.push(row(place, "(empty)", line));
        }
        return;
    }
    let mut groups: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for e in diff_words(old, new) {
        match groups.last_mut() {
            Some((range, text)) if old[range.end..e.range.start].trim().is_empty() => {
                text.push_str(&old[range.end..e.range.start]);
                text.push_str(&e.text);
                range.end = e.range.end;
            }
            _ => groups.push((e.range, e.text)),
        }
    }
    for (range, text) in groups {
        let (mut from, mut to) = (range.start, range.end);
        if old[range.clone()].trim().is_empty() || text.trim().is_empty() {
            let before = old[..from].trim_end();
            if before.is_empty() {
                let after = &old[to..];
                let word = after.len() - after.trim_start().len();
                let end = after[word..].find(char::is_whitespace);
                to += end.map_or(after.len(), |e| word + e);
            } else {
                from = before
                    .char_indices()
                    .rev()
                    .find(|(_, c)| c.is_whitespace())
                    .map_or(0, |(i, c)| i + c.len_utf8());
            }
        }
        let changed = format!("{}{text}{}", &old[from..range.start], &old[range.end..to]);
        rows.push(row(place, &old[from..to], &changed));
    }
}

fn block_text(b: &Block) -> String {
    match b {
        Block::Paragraph(p) => p.text.text.clone(),
        Block::Table(_) => "(table)".to_owned(),
        Block::Opaque(o) => format!("({})", o.kind),
    }
}

impl Page for Doc {
    type Place = BlockId;

    fn rows(ops: &[Proposed<Doc>]) -> Vec<CardRow> {
        let mut rows = Vec::new();
        for p in ops {
            if let DocOp::InsertBlocks { blocks, .. } = &p.op {
                for (id, b) in &blocks.blocks {
                    if blocks.top.contains(id) {
                        rows.push(row("New", "", &block_text(b)));
                    }
                }
            }
        }
        for (_, old, new) in merged(ops) {
            let (DocValue::Block(old), DocValue::Block(new)) = (old, new) else {
                continue;
            };
            match (old.as_deref(), new.as_deref()) {
                (Some(old), None) => {
                    let text = block_text(old);
                    if !text.trim().is_empty() {
                        rows.push(row("Delete", &text, "(deleted)"));
                    }
                }
                (Some(Block::Paragraph(a)), Some(Block::Paragraph(b))) if a != b => {
                    if a.text.text == b.text.text {
                        rows.push(row("Format", &a.text.text, "new format"));
                    } else {
                        text_rows("Text", &a.text.text, &b.text.text, &mut rows);
                    }
                }
                _ => {}
            }
        }
        rows
    }

    fn preview(ops: &[Proposed<Doc>]) -> String {
        let mut out = Vec::new();
        for p in ops {
            if let DocOp::InsertBlocks { blocks, .. } = &p.op {
                for (id, b) in &blocks.blocks {
                    if blocks.top.contains(id) {
                        out.push(block_text(b));
                    }
                }
            }
        }
        for (_, old, new) in merged(ops) {
            if let (DocValue::Block(Some(old)), DocValue::Block(Some(new))) = (old, new)
                && let (Block::Paragraph(a), Block::Paragraph(b)) = (*old, *new)
                && a.text.text != b.text.text
            {
                out.push(b.text.text);
            }
        }
        words(&out.join("\n"))
    }

    fn places(ops: &[Proposed<Doc>]) -> Vec<BlockId> {
        let mut out = Vec::new();
        for p in ops {
            if let DocOp::InsertBlocks { blocks, .. } = &p.op {
                out.extend(&blocks.top);
            }
        }
        for change in ops.iter().flat_map(|p| &p.changes) {
            if let DocTarget::Block(id) | DocTarget::Following(id) = change.target {
                out.push(id);
            }
        }
        out
    }

    fn name(target: &DocTarget) -> &'static str {
        match target {
            DocTarget::Block(_) => "this text was",
            DocTarget::Following(_) | DocTarget::First(_) => "the paragraphs around it were",
            _ => "the document was",
        }
    }
}

fn shape_text(s: &Shape) -> String {
    match &s.kind {
        ShapeKind::Table(t) => t
            .rows
            .iter()
            .map(|r| {
                let cells: Vec<String> = r.cells.iter().map(|c| c.text.to_plain()).collect();
                cells.join(" | ")
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => s.text().map(|t| t.to_plain()).unwrap_or_default(),
    }
}

impl Page for Presentation {
    type Place = SlideId;

    fn rows(ops: &[Proposed<Presentation>]) -> Vec<CardRow> {
        let mut rows = Vec::new();
        for p in ops {
            match &p.op {
                SlideOp::InsertSlide { slide, .. } => {
                    for text in slide.shapes.iter().map(shape_text) {
                        for l in text.lines().filter(|l| !l.trim().is_empty()) {
                            rows.push(row("New", "", l));
                        }
                    }
                }
                SlideOp::DeleteSlide { .. } => {
                    for change in &p.changes {
                        if let SlideValue::Shape(Some(s)) = &change.old {
                            let text = shape_text(s);
                            if !text.trim().is_empty() {
                                rows.push(row("Delete", &text, "(deleted)"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for (_, old, new) in merged(ops) {
            if let (SlideValue::Shape(Some(a)), SlideValue::Shape(Some(b))) = (old, new)
                && a != b
            {
                let (old, new) = (shape_text(&a), shape_text(&b));
                if old == new {
                    rows.push(row("Format", &old, "new format"));
                } else {
                    text_rows("Text", &old, &new, &mut rows);
                }
            }
        }
        rows
    }

    fn preview(ops: &[Proposed<Presentation>]) -> String {
        let mut out = Vec::new();
        for p in ops {
            if let SlideOp::InsertSlide { slide, .. } = &p.op {
                out.extend(slide.shapes.iter().map(shape_text));
            }
        }
        for (_, old, new) in merged(ops) {
            if let (SlideValue::Shape(Some(_)), SlideValue::Shape(Some(b))) = (old, new) {
                out.push(shape_text(&b));
            }
        }
        out.retain(|t| !t.trim().is_empty());
        words(&out.join("\n"))
    }

    fn places(ops: &[Proposed<Presentation>]) -> Vec<SlideId> {
        let mut out = Vec::new();
        for p in ops {
            if let SlideOp::InsertSlide { id, .. } = &p.op {
                out.push(*id);
            }
            for change in &p.changes {
                if let SlideTarget::Shape(id, _) | SlideTarget::Slide(id) = change.target {
                    out.push(id);
                }
            }
        }
        out
    }

    fn name(target: &SlideTarget) -> &'static str {
        match target {
            SlideTarget::Order => "the order of the slides was",
            SlideTarget::Slide(_) | SlideTarget::ShapeOrder(_) => "this slide was",
            SlideTarget::Shape(..) => "this text was",
        }
    }

    fn minds(op: &SlideOp, target: &SlideTarget) -> bool {
        Presentation::minds(op, target)
    }

    fn placed(&self, p: &Proposed<Presentation>) -> SlideOp {
        Presentation::placed(self, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_has_no_empty_box_on_its_card() {
        let shown = |old: &str, new: &str| {
            let r = row("Text", old, new);
            (r.old.to_string(), r.new.to_string())
        };
        let own = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            shown("29 million.", "29 million.\u{fffc}"),
            own("29 million.", "29 million. (with a note or picture)")
        );
        assert_eq!(shown("", "29 million.\u{fffc}"), own("", "29 million."));
        assert_eq!(shown("", "\u{fffc}"), own("", "(a note or picture)"));
        assert_eq!(shown("a\tb", "a\nc"), own("a b", "a c"));
    }
}
