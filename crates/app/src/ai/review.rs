//! Suggestions from the AI, tracked as cards until they are accepted or
//! rejected.
//!
//! Each request works on a copy of the workbook taken when it starts (a
//! batch). A suggestion is addressed by cell position, so it is only safe to
//! accept while positions still mean what they meant in that copy:
//!
//! - Inserting, deleting, moving or renaming rows, columns or sheets makes
//!   every pending suggestion outdated, except those that build on the
//!   structural suggestion just accepted from the same batch.
//! - Editing a cell a suggestion was based on makes it outdated.
//! - Accepting still compares every cell with what the suggestion expects,
//!   so a change these checks miss is a conflict, never a wrong write.

use std::collections::{BTreeMap, HashSet};

use ed_ai_tools::{cell_title, quote_sheet, row_title};
use ed_grid::format::general_number;
use ed_grid::nav::{Rect, cell_name, has_content};
use ed_grid::{AcceptError, Book, PendingCell, ProposedCells, Waiting};
use ed_model::history::Document;
use ed_model::sheet::{Cell, CellRef, CellValue, Workbook};
use ed_model::sheet_ops::{Axis, MAX_COLS, MAX_ROWS, SheetOp, SheetTarget, SheetValue};
use ed_model::suggest::{Inspect, Proposed, Suggestion, SuggestionId, Suggestions};
use ed_ui::chat::{Card, CardRow, CardState, Drawing};

use super::review_places::Places;

/// Changed cells listed on a card; the rest are counted.
const ROWS_SHOWN: usize = 5;
/// Changed cells whose names are looked up.
const NAMED: usize = 20;

struct Batch {
    /// The workbook as the request saw it before proposing anything.
    snapshot: Workbook,
    /// The book's structure version when the copy was taken.
    structure: u64,
    /// `None` until the request ends.
    list: Option<Suggestions<Workbook>>,
}

struct Tracked {
    batch: usize,
    id: SuggestionId,
    label: String,
    /// What the changed cells are called, by the headings around them.
    names: Names,
    state: CardState,
    message: Option<String>,
    /// The structure version this suggestion's positions are valid in.
    expected: u64,
    /// Earlier structural suggestions of the batch it builds on that are
    /// not accepted yet.
    needs: Vec<SuggestionId>,
    structural: bool,
    picture: Option<Drawing>,
}

/// What the cells of a change are, in words.
#[derive(Default)]
struct Names {
    /// Of the change as a whole.
    title: Option<String>,
    cells: BTreeMap<CellRef, String>,
}

impl Names {
    /// "Number of guests (B3)", or only "B3".
    fn of(&self, at: CellRef) -> String {
        match self.cells.get(&at) {
            Some(name) => format!("{name} ({})", cell_name(at)),
            None => cell_name(at),
        }
    }
}

impl Tracked {
    fn title(&self) -> &str {
        self.names.title.as_deref().unwrap_or(&self.label)
    }
}

/// The cards of one conversation. A card's id is its index.
#[derive(Default)]
pub struct Review {
    batches: Vec<Batch>,
    cards: Vec<Tracked>,
}

impl Review {
    /// Starts a batch for a request working on `snapshot`.
    pub fn open_batch(&mut self, snapshot: Workbook, structure: u64) -> usize {
        self.batches.push(Batch {
            snapshot,
            structure,
            list: None,
        });
        self.batches.len() - 1
    }

    /// A suggestion reported while the request runs. It can be reviewed
    /// once [`Review::fill`] has its content.
    pub fn add(&mut self, batch: usize, id: SuggestionId, label: &str) -> u64 {
        let expected = self.batches.get(batch).map_or(u64::MAX, |b| b.structure);
        self.cards.push(Tracked {
            batch,
            id,
            label: label.to_owned(),
            names: Names::default(),
            state: CardState::Waiting,
            message: None,
            expected,
            needs: Vec::new(),
            structural: false,
            picture: None,
        });
        (self.cards.len() - 1) as u64
    }

    /// How a suggestion of the batch would look.
    pub fn set_picture(&mut self, batch: usize, id: SuggestionId, picture: Drawing) {
        let mut all = self.cards.iter_mut();
        if let Some(c) = all.find(|c| c.batch == batch && c.id == id) {
            c.picture = Some(picture);
        }
    }

    /// The request ended with these suggestions. Returns the cards made for
    /// suggestions that were not reported while it ran.
    pub fn fill(&mut self, batch: usize, list: Suggestions<Workbook>, book: &Book) -> Vec<u64> {
        let Some(b) = self.batches.get_mut(batch) else {
            return Vec::new();
        };
        let known: HashSet<SuggestionId> = self
            .cards
            .iter()
            .filter(|c| c.batch == batch)
            .map(|c| c.id)
            .collect();
        let mut added = Vec::new();
        let missing: Vec<(SuggestionId, String)> = list
            .iter()
            .filter(|s| !known.contains(&s.id()))
            .map(|s| (s.id(), s.label().to_owned()))
            .collect();
        b.list = Some(list);
        for (id, label) in missing {
            added.push(self.add(batch, id, &label));
        }
        let list = self.batches[batch].list.as_ref();
        let mut ids: Vec<usize> = (0..self.cards.len())
            .filter(|&i| self.cards[i].batch == batch)
            .collect();
        ids.sort_by_key(|&i| self.cards[i].id);
        let mut structural_before = Vec::new();
        for i in ids {
            let card = &mut self.cards[i];
            if card.state != CardState::Waiting {
                continue;
            }
            match list.and_then(|l| l.get(card.id)) {
                Some(s) => {
                    card.structural = s.ops().iter().any(|p| is_structural(&p.op));
                    card.needs = structural_before.clone();
                    if card.structural {
                        structural_before.push(card.id);
                    }
                    card.state = CardState::Pending;
                }
                None => {
                    card.state = CardState::Outdated;
                    card.message = Some("This suggestion was not kept.".to_owned());
                }
            }
        }
        self.name_cells(batch);
        self.check(book);
        added
    }

    /// Finds out what the cells of each card of a batch are called once the
    /// change is made: the headings may be new as well.
    fn name_cells(&mut self, batch: usize) {
        let Some(b) = self.batches.get(batch) else {
            return;
        };
        let Some(list) = &b.list else { return };
        let mut wb = b.snapshot.clone();
        for s in list.iter() {
            let applied = s.ops().iter().all(|p| wb.apply(&p.op).is_ok());
            if !applied {
                return;
            }
            let mut names = Names::default();
            let mut changed: Vec<Change> = Vec::new();
            for c in s.ops().iter().flat_map(|p| &p.changes) {
                let (SheetTarget::Cell { sheet, at }, SheetValue::Cell(old), SheetValue::Cell(new)) =
                    (&c.target, &c.old, &c.new)
                else {
                    continue;
                };
                if old == new {
                    continue;
                }
                match changed.iter_mut().find(|c| (c.0, c.1) == (*sheet, *at)) {
                    Some(c) => c.3 = new.as_ref(),
                    None => changed.push((*sheet, *at, old.as_ref(), new.as_ref())),
                }
                if changed.len() > NAMED {
                    break;
                }
            }
            // A table that is all new says itself what it is.
            let one_row = changed.iter().all(|c| c.1.row == changed[0].1.row);
            let named = changed.iter().take(NAMED).filter(|(.., old, _)| {
                changed.len() > 1 && (one_row || old.is_some_and(has_content))
            });
            for (sheet, at, ..) in named {
                let name = cell_title(&wb, *sheet, *at);
                names.cells.extend(name.map(|n| (*at, n)));
            }
            let only_cells = s.label().starts_with("Set ");
            names.title = only_cells
                .then(|| title_of(&wb, s.label(), &changed))
                .flatten();
            let mut cards = self.cards.iter_mut();
            if let Some(c) = cards.find(|c| c.batch == batch && c.id == s.id()) {
                c.names = names;
            }
        }
    }

    /// Marks suggestions outdated after the book changed. Call after every
    /// change to the book.
    pub fn check(&mut self, book: &Book) {
        let version = book.structure_version();
        for i in 0..self.cards.len() {
            if self.cards[i].state != CardState::Pending {
                continue;
            }
            if let Some(reason) = self.outdated_reason(i, book, version) {
                let card = &mut self.cards[i];
                card.state = CardState::Outdated;
                card.message = Some(reason);
            }
        }
    }

    fn outdated_reason(&self, i: usize, book: &Book, version: u64) -> Option<String> {
        let card = &self.cards[i];
        let dropped = card.needs.iter().any(|need| {
            self.find(card.batch, *need)
                .is_some_and(|c| matches!(c.state, CardState::Rejected | CardState::Outdated))
        });
        if dropped {
            return Some(
                "Outdated: it builds on a change that was rejected or is outdated.".into(),
            );
        }
        if card.expected != version {
            return Some(
                "Outdated: rows, columns or sheets changed since this was suggested.".into(),
            );
        }
        let batch = &self.batches[card.batch];
        let suggestion = batch.list.as_ref()?.get(card.id)?;
        let mut seen = HashSet::new();
        for p in suggestion.ops() {
            for change in &p.changes {
                let SheetTarget::Cell { sheet, at } = change.target else {
                    continue;
                };
                if !seen.insert((sheet, at)) {
                    continue;
                }
                // Content the request itself proposed earlier is checked
                // when accepting; only content from the user's sheet counts.
                let from_sheet = Workbook::same(&change.old, &batch.snapshot.read(&change.target));
                if from_sheet && !Workbook::same(&change.old, &book.workbook().read(&change.target))
                {
                    return Some(format!(
                        "Outdated: {} was changed since this was suggested.",
                        place(book.workbook(), sheet, at)
                    ));
                }
            }
        }
        None
    }

    fn find(&self, batch: usize, id: SuggestionId) -> Option<&Tracked> {
        self.cards.iter().find(|c| c.batch == batch && c.id == id)
    }

    fn suggestion(&self, i: usize) -> Option<&Suggestion<Workbook>> {
        let card = self.cards.get(i)?;
        self.batches.get(card.batch)?.list.as_ref()?.get(card.id)
    }

    /// Applies one suggestion as one undo step. On a conflict the sheet is
    /// left alone and the message says what changed.
    pub fn accept(&mut self, card: u64, book: &mut Book) -> Result<(), String> {
        let i = card as usize;
        let Some(c) = self.cards.get(i) else {
            return Err("There is no such suggestion.".into());
        };
        if c.state != CardState::Pending {
            return Err("This suggestion can no longer be accepted.".into());
        }
        if let Some(need) = c.needs.first() {
            let label = self.find(c.batch, *need).map_or("", |n| n.label.as_str());
            let message =
                format!("Accept \u{201c}{label}\u{201d} first: this change builds on it.");
            self.cards[i].message = Some(message.clone());
            return Err(message);
        }
        let Some(suggestion) = self.suggestion(i) else {
            return Err("This suggestion can no longer be accepted.".into());
        };
        let ops: Vec<&Proposed<Workbook>> = suggestion.ops().iter().collect();
        let before = book.structure_version();
        let result = book.accept_proposed(suggestion.label(), &ops);
        match result {
            Ok(()) => {
                let after = book.structure_version();
                let (batch, id) = (self.cards[i].batch, self.cards[i].id);
                let card = &mut self.cards[i];
                card.state = CardState::Accepted;
                card.message = None;
                for other in self.cards.iter_mut().filter(|o| o.batch == batch) {
                    if let Some(at) = other.needs.iter().position(|n| *n == id) {
                        other.needs.remove(at);
                        if other.expected == before {
                            other.expected = after;
                        }
                    }
                }
                self.check(book);
                Ok(())
            }
            Err(e) => {
                let message = conflict_text(&e, book.workbook());
                self.cards[i].message = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Applies every suggestion that can be accepted now, oldest first, as
    /// one undo step. Returns how many. On a conflict nothing changes.
    pub fn accept_all(&mut self, book: &mut Book) -> Result<usize, String> {
        let mut chosen = Vec::new();
        let mut chosen_ids = HashSet::new();
        let mut moved_by: Option<usize> = None;
        for (i, c) in self.cards.iter().enumerate() {
            if c.state != CardState::Pending {
                continue;
            }
            // Once a batch moves cells, later batches' positions are stale.
            if moved_by.is_some_and(|b| b != c.batch) {
                continue;
            }
            if !c.needs.iter().all(|n| chosen_ids.contains(&(c.batch, *n))) {
                continue;
            }
            chosen.push(i);
            chosen_ids.insert((c.batch, c.id));
            if c.structural {
                moved_by = Some(c.batch);
            }
        }
        if chosen.is_empty() {
            return Ok(0);
        }
        let ops: Vec<&Proposed<Workbook>> = chosen
            .iter()
            .filter_map(|&i| self.suggestion(i))
            .flat_map(|s| s.ops().iter())
            .collect();
        let result = book.accept_proposed("Accept all suggestions", &ops);
        match result {
            Ok(()) => {
                for &i in &chosen {
                    self.cards[i].state = CardState::Accepted;
                    self.cards[i].message = None;
                    self.cards[i].needs.clear();
                }
                self.check(book);
                Ok(chosen.len())
            }
            Err(e) => Err(conflict_text(&e, book.workbook())),
        }
    }

    pub fn reject(&mut self, card: u64, book: &Book) {
        if let Some(c) = self.cards.get_mut(card as usize)
            && matches!(c.state, CardState::Pending | CardState::Outdated)
        {
            c.state = CardState::Rejected;
            self.check(book);
        }
    }

    pub fn reject_all(&mut self) {
        for c in &mut self.cards {
            if matches!(c.state, CardState::Pending | CardState::Outdated) {
                c.state = CardState::Rejected;
            }
        }
    }

    /// The cards that wait to be accepted.
    pub fn open_cards(&self) -> Vec<u64> {
        let open = |i: &usize| self.cards[*i].state == CardState::Pending;
        let all = (0..self.cards.len()).filter(open);
        all.filter(|i| self.suggestion(*i).is_some())
            .map(|i| i as u64)
            .collect()
    }

    /// A second book in which everything that waits and fits is accepted,
    /// with the cells each card changes; none when nothing fits.
    pub fn waiting(&self, book: &Book) -> Option<Waiting> {
        let version = book.structure_version();
        let mut second: Option<Book> = None;
        let mut done: HashSet<(usize, SuggestionId)> = HashSet::new();
        let mut places = Places::default();
        for (i, c) in self.cards.iter().enumerate() {
            let ready = c.needs.iter().all(|n| done.contains(&(c.batch, *n)));
            let fits = c.state == CardState::Pending && c.expected == version;
            let Some(s) = self.suggestion(i).filter(|_| ready && fits) else {
                continue;
            };
            let to = second.get_or_insert_with(|| Book::from_workbook(book.workbook().clone()));
            let ops: Vec<&Proposed<Workbook>> = s.ops().iter().collect();
            if to.accept_proposed(s.label(), &ops).is_err() {
                continue;
            }
            done.insert((c.batch, c.id));
            places.follow(i as u64, c.title().to_owned(), s.ops());
        }
        let Places {
            mut cards,
            moved,
            written,
            gone,
        } = places;
        let first = |c: &ProposedCells| {
            let at = c.places.first();
            at.map_or((usize::MAX, 0, 0), |(s, r)| (*s, r.top, r.left))
        };
        cards.sort_by_key(first);
        let book = second.filter(|_| !cards.is_empty())?;
        Some(Waiting {
            book,
            cards,
            moved,
            written,
            gone,
        })
    }

    /// The cells to highlight in the grid, with their proposed content.
    /// Only suggestions whose positions are valid now are shown.
    pub fn pending_cells(&self, book: &Book) -> Vec<PendingCell> {
        let version = book.structure_version();
        let mut cells: BTreeMap<(usize, CellRef), PendingCell> = BTreeMap::new();
        for (i, c) in self.cards.iter().enumerate() {
            if c.state != CardState::Pending || !c.needs.is_empty() || c.expected != version {
                continue;
            }
            let Some(s) = self.suggestion(i) else {
                continue;
            };
            for p in s.ops() {
                let sheet_named = p.changes.iter().find_map(|ch| match (&ch.target, &ch.old) {
                    (SheetTarget::SheetName(i), SheetValue::Name(name)) => Some((*i, name)),
                    _ => None,
                });
                for ch in &p.changes {
                    let (SheetTarget::Cell { sheet, at }, SheetValue::Cell(new)) =
                        (&ch.target, &ch.new)
                    else {
                        continue;
                    };
                    let name_now = book.sheet(*sheet).map(|s| &s.name);
                    let same_sheet = match sheet_named {
                        Some((i, name)) if i == *sheet => name.as_ref() == name_now,
                        _ => name_now.is_some(),
                    };
                    if !same_sheet {
                        continue;
                    }
                    let (text, right) = grid_text(new.as_ref());
                    cells.insert(
                        (*sheet, *at),
                        PendingCell {
                            sheet: *sheet,
                            at: *at,
                            text,
                            right,
                        },
                    );
                }
            }
        }
        cells.into_values().collect()
    }

    /// The cells a card changes, on the first sheet it touches.
    pub fn area(&self, card: u64) -> Option<(usize, Rect)> {
        let s = self.suggestion(card as usize)?;
        let mut found: Option<(usize, Rect)> = None;
        let mut grow = |sheet: usize, r: Rect| match &mut found {
            None => found = Some((sheet, r)),
            Some((s, area)) if *s == sheet => {
                area.top = area.top.min(r.top);
                area.left = area.left.min(r.left);
                area.bottom = area.bottom.max(r.bottom);
                area.right = area.right.max(r.right);
            }
            Some(_) => {}
        };
        for p in s.ops() {
            for ch in &p.changes {
                match ch.target {
                    SheetTarget::Cell { sheet, at } => grow(sheet, Rect::cell(at)),
                    SheetTarget::Band {
                        sheet,
                        axis,
                        at,
                        count,
                    } => {
                        let last = at.saturating_add(count.max(1) - 1);
                        let r = match axis {
                            Axis::Rows => Rect {
                                top: at,
                                bottom: last.min(MAX_ROWS - 1),
                                left: 0,
                                right: MAX_COLS - 1,
                            },
                            Axis::Cols => Rect {
                                top: 0,
                                bottom: MAX_ROWS - 1,
                                left: at,
                                right: last.min(MAX_COLS - 1),
                            },
                        };
                        grow(sheet, r)
                    }
                    _ => {}
                }
            }
        }
        found
    }

    /// What the chat shows for a card.
    pub fn card(&self, card: u64) -> Option<Card> {
        let c = self.cards.get(card as usize)?;
        let mut rows = Vec::new();
        let mut more = 0;
        if let Some(s) = self.suggestion(card as usize) {
            // First content before and last after, per cell, in order.
            let mut order: Vec<(usize, CellRef)> = Vec::new();
            let mut seen: BTreeMap<(usize, CellRef), (Option<Cell>, Option<Cell>)> =
                BTreeMap::new();
            for p in s.ops() {
                for ch in &p.changes {
                    let (
                        SheetTarget::Cell { sheet, at },
                        SheetValue::Cell(old),
                        SheetValue::Cell(new),
                    ) = (&ch.target, &ch.old, &ch.new)
                    else {
                        continue;
                    };
                    let key = (*sheet, *at);
                    match seen.get_mut(&key) {
                        Some(entry) => entry.1 = new.clone(),
                        None => {
                            order.push(key);
                            seen.insert(key, (old.clone(), new.clone()));
                        }
                    }
                }
            }
            let changed: Vec<_> = order
                .into_iter()
                .filter_map(|key| {
                    let (old, new) = &seen[&key];
                    // A picture shows what is new; what goes is told.
                    let told = c.picture.is_none() || old.as_ref().is_some_and(has_content);
                    (old != new && told).then(|| (key.1, old.clone(), new.clone()))
                })
                .collect();
            more = changed.len().saturating_sub(ROWS_SHOWN);
            rows = changed
                .into_iter()
                .take(ROWS_SHOWN)
                .map(|(at, old, new)| CardRow {
                    place: c.names.of(at).into(),
                    old: cell_text(old.as_ref()).into(),
                    new: new_text(old.as_ref(), new.as_ref()).into(),
                })
                .collect();
        }
        Some(Card {
            id: card,
            title: c.title().to_owned().into(),
            place: "".into(),
            rows,
            more,
            picture: c.picture.clone(),
            state: c.state,
            message: c.message.clone().map(Into::into),
        })
    }
}

/// A changed cell with its content before and after.
type Change<'c> = (usize, CellRef, Option<&'c Cell>, Option<&'c Cell>);

/// "Number of guests: 200 → 55" for one cell, "Total: D13, E13" for some of
/// one row.
fn title_of(wb: &Workbook, label: &str, changed: &[Change]) -> Option<String> {
    if let [(sheet, at, old, new)] = changed {
        let name = cell_title(wb, *sheet, *at)?;
        let (old, new) = (cell_text(*old), new_text(*old, *new));
        return Some(format!("{name}: {old} \u{2192} {new}"));
    }
    let (sheet, first, ..) = changed.first()?;
    let one_row = |c: &Change| c.0 == *sheet && c.1.row == first.row;
    if changed.len() > NAMED || !changed.iter().all(one_row) {
        return None;
    }
    let last = changed.last()?;
    let row = row_title(wb, *sheet, last.1)?;
    // "Set Sheet1!D13:E13"
    let place = label.strip_prefix("Set ")?;
    Some(format!("{row}: change {place}"))
}

fn is_structural(op: &SheetOp) -> bool {
    matches!(
        op,
        SheetOp::Insert { .. }
            | SheetOp::Delete { .. }
            | SheetOp::AddSheet { .. }
            | SheetOp::RemoveSheet { .. }
            | SheetOp::RenameSheet { .. }
            | SheetOp::MoveSheet { .. }
    )
}

/// `B3`, or `Sheet2!B3` in a workbook with several sheets.
fn place(wb: &Workbook, sheet: usize, at: CellRef) -> String {
    match wb.sheets.get(sheet) {
        Some(s) if wb.sheets.len() > 1 => format!("{}!{}", quote_sheet(&s.name), cell_name(at)),
        _ => cell_name(at),
    }
}

fn value_text(v: &CellValue) -> Option<String> {
    match v {
        CellValue::Empty => None,
        CellValue::Number(n) => Some(general_number(*n, 11).unwrap_or_else(|| n.to_string())),
        CellValue::Text(t) => Some(t.replace(['\n', '\r'], " ")),
        CellValue::Bool(b) => Some(if *b { "TRUE" } else { "FALSE" }.to_owned()),
        CellValue::Error(e) => Some(e.clone()),
    }
}

/// A cell's content as typed: its formula, else its value.
pub fn cell_text(cell: Option<&Cell>) -> String {
    let Some(c) = cell else {
        return "(empty)".to_owned();
    };
    match &c.formula {
        Some(f) => format!("={f}"),
        None => value_text(&c.value).unwrap_or_else(|| "(empty)".to_owned()),
    }
}

fn new_text(old: Option<&Cell>, new: Option<&Cell>) -> String {
    let text = cell_text(new);
    let same_content = |a: &Cell, b: &Cell| a.formula == b.formula && a.value == b.value;
    match (old, new) {
        (Some(a), Some(b)) if same_content(a, b) && a.style != b.style => {
            format!("{text}, new format")
        }
        (None, Some(b)) if b.formula.is_none() && b.value == CellValue::Empty => {
            "new format".to_owned()
        }
        _ => text,
    }
}

/// What the grid shows for a proposed cell: a formula's result when the
/// request computed one, else the formula; numbers to the right.
fn grid_text(cell: Option<&Cell>) -> (String, bool) {
    let Some(c) = cell else {
        return (String::new(), false);
    };
    let right = matches!(c.value, CellValue::Number(_));
    match (value_text(&c.value), &c.formula) {
        (Some(text), _) => (text, right),
        (None, Some(f)) => (format!("={f}"), false),
        (None, None) => (String::new(), false),
    }
}

/// Why accepting failed, in plain words.
pub fn conflict_text(e: &AcceptError, wb: &Workbook) -> String {
    let changed = match e {
        AcceptError::Conflict(changed) => changed,
        AcceptError::Failed(e) => return format!("Not accepted: {e}."),
    };
    match (&changed.target, &changed.expected, &changed.found) {
        (SheetTarget::Cell { sheet, at }, SheetValue::Cell(expected), SheetValue::Cell(found)) => {
            format!(
                "Not accepted: {} changed since this was suggested. It was {}, now {}.",
                place(wb, *sheet, *at),
                cell_text(expected.as_ref()),
                cell_text(found.as_ref())
            )
        }
        _ => "Not accepted: the sheet changed since this was suggested.".to_owned(),
    }
}
