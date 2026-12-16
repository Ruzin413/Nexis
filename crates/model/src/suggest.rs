//! Suggestions: groups of operations that are shown but not yet applied.
//!
//! A suggestion is checked when it is made: its operations are applied to the
//! document and undone at once, and the content each operation reads or
//! overwrites is recorded before and after. Accepting compares that recorded
//! content with the document as it is then, so an edit made in between is
//! reported as a conflict instead of being overwritten.
//!
//! Operations are addressed the way the document addresses them, such as by
//! cell position. Each operation's recorded content is the state left by the
//! operations before it in the group, so accepting a later operation alone
//! conflicts if it depended on an earlier one that was not applied.

use std::fmt::Debug;

use crate::history::{Document, History, Transaction, roll_back};

/// What suggestions need from a document beyond [`Document`].
pub trait Inspect: Document {
    /// A place in the document, such as a cell.
    type Target: Clone + PartialEq + Debug;
    /// The content of a target.
    type Value: Clone + PartialEq + Debug;
    /// The targets whose content `op` depends on or replaces, as the document
    /// is now. Content only moved by `op` need not be listed.
    fn targets(&self, op: &Self::Op) -> Vec<Self::Target>;
    fn read(&self, target: &Self::Target) -> Self::Value;
    /// Whether the content is still what a suggestion was based on.
    fn same(then: &Self::Value, now: &Self::Value) -> bool {
        then == now
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SuggestionId(pub u64);

/// The content of one target before and after an operation, for display.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<T, V> {
    pub target: T,
    pub old: V,
    pub new: V,
}

/// One operation of a suggestion and what it changes.
pub struct Proposed<D: Inspect> {
    pub op: D::Op,
    pub changes: Vec<Change<D::Target, D::Value>>,
}

pub struct Suggestion<D: Inspect> {
    id: SuggestionId,
    label: String,
    author: String,
    ops: Vec<Proposed<D>>,
}

impl<D: Inspect> Suggestion<D> {
    pub fn id(&self) -> SuggestionId {
        self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Who made it, such as a user name or an AI model.
    pub fn author(&self) -> &str {
        &self.author
    }

    /// The pending operations in order, with old and new content.
    pub fn ops(&self) -> &[Proposed<D>] {
        &self.ops
    }
}

/// Content changed since the suggestion was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict<T, V> {
    pub suggestion: SuggestionId,
    /// Index of the operation within the suggestion.
    pub op: usize,
    pub target: T,
    /// The content when the suggestion was made.
    pub expected: V,
    pub found: V,
}

#[derive(Debug, thiserror::Error)]
pub enum SuggestError<E: std::error::Error, T: Debug, V: Debug> {
    #[error("there is no suggestion {0:?}")]
    NotFound(SuggestionId),
    #[error("suggestion {id:?} has no operation {op}")]
    NoOperation { id: SuggestionId, op: usize },
    #[error("operation {op} cannot be applied: {error}")]
    Failed { op: usize, error: E },
    #[error("{:?} changed since the suggestion was made", .0.target)]
    Conflict(Box<Conflict<T, V>>),
}

/// [`SuggestError`] for document type `D`.
pub type SuggestionError<D> =
    SuggestError<<D as Document>::Error, <D as Inspect>::Target, <D as Inspect>::Value>;

/// The pending suggestions of one document.
pub struct Suggestions<D: Inspect> {
    list: Vec<Suggestion<D>>,
    next_id: u64,
}

impl<D: Inspect> Default for Suggestions<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D: Inspect> Suggestions<D> {
    pub fn new() -> Self {
        Self {
            list: Vec::new(),
            next_id: 1,
        }
    }

    /// Records `ops` as a suggestion. They are applied to `doc` to check them
    /// and to record their changes, then undone; `doc` ends as it was. If one
    /// fails, nothing is recorded and the error names it.
    pub fn propose(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        author: impl Into<String>,
        ops: Vec<D::Op>,
    ) -> Result<SuggestionId, SuggestionError<D>> {
        let mut inverses = Vec::with_capacity(ops.len());
        let mut proposed = Vec::with_capacity(ops.len());
        for (index, op) in ops.into_iter().enumerate() {
            let targets = doc.targets(&op);
            let old: Vec<_> = targets.iter().map(|t| doc.read(t)).collect();
            match doc.apply(&op) {
                Ok(inverse) => inverses.push(inverse),
                Err(error) => {
                    roll_back(doc, inverses);
                    return Err(SuggestError::Failed { op: index, error });
                }
            }
            let changes = targets
                .into_iter()
                .zip(old)
                .map(|(target, old)| {
                    let new = doc.read(&target);
                    Change { target, old, new }
                })
                .collect();
            proposed.push(Proposed { op, changes });
        }
        roll_back(doc, inverses);
        let id = SuggestionId(self.next_id);
        self.next_id += 1;
        self.list.push(Suggestion {
            id,
            label: label.into(),
            author: author.into(),
            ops: proposed,
        });
        Ok(id)
    }

    pub fn get(&self, id: SuggestionId) -> Option<&Suggestion<D>> {
        self.list.iter().find(|s| s.id == id)
    }

    /// Pending suggestions, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Suggestion<D>> {
        self.list.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Applies the suggestion as one undo step labelled with its label and
    /// removes it. On a conflict or error nothing changes and it stays.
    pub fn accept(
        &mut self,
        id: SuggestionId,
        doc: &mut D,
        history: &mut History<D>,
    ) -> Result<(), SuggestionError<D>> {
        let pos = self.position(id)?;
        let s = &self.list[pos];
        history.transact(doc, s.label.clone(), |tx| {
            s.ops
                .iter()
                .enumerate()
                .try_for_each(|(i, p)| check_and_apply(tx, id, i, p))
        })?;
        self.list.remove(pos);
        Ok(())
    }

    /// Applies one operation of a suggestion as its own undo step and removes
    /// it; the others stay pending. On a conflict or error nothing changes.
    pub fn accept_op(
        &mut self,
        id: SuggestionId,
        op: usize,
        doc: &mut D,
        history: &mut History<D>,
    ) -> Result<(), SuggestionError<D>> {
        let pos = self.position(id)?;
        let s = &self.list[pos];
        let p = s.ops.get(op).ok_or(SuggestError::NoOperation { id, op })?;
        history.transact(doc, s.label.clone(), |tx| check_and_apply(tx, id, op, p))?;
        self.remove_op(pos, op);
        Ok(())
    }

    /// Applies every suggestion, oldest first, as one undo step. On a
    /// conflict or error nothing changes and all stay pending.
    pub fn accept_all(
        &mut self,
        doc: &mut D,
        history: &mut History<D>,
    ) -> Result<(), SuggestionError<D>> {
        let list = &self.list;
        history.transact(doc, "Accept all suggestions", |tx| {
            list.iter().try_for_each(|s| {
                s.ops
                    .iter()
                    .enumerate()
                    .try_for_each(|(i, p)| check_and_apply(tx, s.id, i, p))
            })
        })?;
        self.list.clear();
        Ok(())
    }

    /// Drops a suggestion. Returns false if there is none with `id`.
    pub fn reject(&mut self, id: SuggestionId) -> bool {
        let before = self.list.len();
        self.list.retain(|s| s.id != id);
        self.list.len() != before
    }

    /// Drops one operation of a suggestion; the others stay pending.
    pub fn reject_op(&mut self, id: SuggestionId, op: usize) -> bool {
        match self.position(id) {
            Ok(pos) if op < self.list[pos].ops.len() => {
                self.remove_op(pos, op);
                true
            }
            _ => false,
        }
    }

    pub fn reject_all(&mut self) {
        self.list.clear();
    }

    fn position(&self, id: SuggestionId) -> Result<usize, SuggestionError<D>> {
        self.list
            .iter()
            .position(|s| s.id == id)
            .ok_or(SuggestError::NotFound(id))
    }

    fn remove_op(&mut self, pos: usize, op: usize) {
        let ops = &mut self.list[pos].ops;
        ops.remove(op);
        if ops.is_empty() {
            self.list.remove(pos);
        }
    }
}

fn check_and_apply<D: Inspect>(
    tx: &mut Transaction<'_, D>,
    id: SuggestionId,
    index: usize,
    p: &Proposed<D>,
) -> Result<(), SuggestionError<D>> {
    for change in &p.changes {
        let found = tx.doc().read(&change.target);
        if !D::same(&found, &change.old) {
            return Err(SuggestError::Conflict(Box::new(Conflict {
                suggestion: id,
                op: index,
                target: change.target.clone(),
                expected: change.old.clone(),
                found,
            })));
        }
    }
    tx.apply(&p.op)
        .map_err(|error| SuggestError::Failed { op: index, error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::{Cell, CellRef, CellValue, Sheet, Workbook};
    use crate::sheet_ops::{Axis, SheetOp, SheetTarget, SheetValue};

    fn at(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn num(n: f64) -> Cell {
        Cell {
            value: CellValue::Number(n),
            ..Cell::default()
        }
    }

    fn workbook() -> Workbook {
        let cells = [
            (at(0, 0), num(1.0)),
            (at(1, 0), num(2.0)),
            (at(3, 0), num(4.0)),
        ];
        let sheet = Sheet {
            name: "Sheet1".into(),
            cells: cells.into_iter().collect(),
            ..Sheet::default()
        };
        Workbook {
            sheets: vec![sheet],
            ..Workbook::default()
        }
    }

    fn value(wb: &Workbook, p: CellRef) -> Option<&CellValue> {
        wb.sheets[0].cells.get(&p).map(|c| &c.value)
    }

    fn setup(
        ops: Vec<SheetOp>,
    ) -> (
        Workbook,
        History<Workbook>,
        Suggestions<Workbook>,
        SuggestionId,
    ) {
        let mut wb = workbook();
        let mut s = Suggestions::new();
        let id = s.propose(&mut wb, "Fill totals", "model-x", ops).unwrap();
        assert_eq!(wb, workbook());
        (wb, History::new(), s, id)
    }

    #[test]
    fn preview_shows_old_and_new() {
        let (_, _, s, id) = setup(vec![
            SheetOp::set_cell(0, at(0, 0), num(10.0)),
            SheetOp::set_cell(0, at(2, 0), num(3.0)),
            SheetOp::clear_cell(0, at(1, 0)),
        ]);
        let sug = s.get(id).unwrap();
        assert_eq!((sug.label(), sug.author()), ("Fill totals", "model-x"));
        let cells: Vec<_> = sug.ops().iter().map(|p| p.changes[1].clone()).collect();
        let change = |p, old: Option<Cell>, new: Option<Cell>| Change {
            target: SheetTarget::Cell { sheet: 0, at: p },
            old: SheetValue::Cell(old),
            new: SheetValue::Cell(new),
        };
        assert_eq!(
            cells,
            vec![
                change(at(0, 0), Some(num(1.0)), Some(num(10.0))),
                change(at(2, 0), None, Some(num(3.0))),
                change(at(1, 0), Some(num(2.0)), None),
            ]
        );
    }

    #[test]
    fn recalculation_is_not_a_conflict_but_a_new_formula_is() {
        let formula = |text: &str, result| Cell {
            formula: Some(text.into()),
            ..num(result)
        };
        for (now, conflicts) in [
            (formula("A1+1", 99.0), false),
            (formula("A1+2", 2.0), true),
            (num(2.0), true),
        ] {
            let mut wb = workbook();
            wb.sheets[0].cells.insert(at(1, 0), formula("A1+1", 2.0));
            let mut s = Suggestions::new();
            let ops = vec![SheetOp::set_cell(0, at(1, 0), num(7.0))];
            let id = s.propose(&mut wb, "x", "y", ops).unwrap();
            wb.sheets[0].cells.insert(at(1, 0), now);
            let result = s.accept(id, &mut wb, &mut History::new());
            assert_eq!(result.is_err(), conflicts);
        }
    }

    #[test]
    fn a_style_can_be_proposed_in_a_workbook_without_styles() {
        let mut wb = workbook();
        assert!(wb.styles.is_empty());
        let mut s = Suggestions::new();
        s.propose(
            &mut wb,
            "x",
            "y",
            vec![SheetOp::AddStyle(Default::default())],
        )
        .unwrap();
        assert_eq!(wb, workbook());
    }

    #[test]
    fn accept_undo_redo() {
        let (mut wb, mut h, mut s, id) = setup(vec![
            SheetOp::set_cell(0, at(0, 0), num(10.0)),
            SheetOp::set_cell(0, at(2, 0), num(3.0)),
        ]);
        h.apply(&mut wb, "Type", &SheetOp::set_cell(0, at(5, 5), num(6.0)))
            .unwrap();
        s.accept(id, &mut wb, &mut h).unwrap();
        assert!(s.is_empty());
        assert_eq!(value(&wb, at(0, 0)), Some(&CellValue::Number(10.0)));
        assert_eq!(value(&wb, at(2, 0)), Some(&CellValue::Number(3.0)));
        assert_eq!(h.undo_label(), Some("Fill totals"));
        // One undo step takes back the whole suggestion, not the earlier edit.
        h.undo(&mut wb).unwrap();
        assert_eq!(value(&wb, at(0, 0)), Some(&CellValue::Number(1.0)));
        assert_eq!(value(&wb, at(2, 0)), None);
        assert_eq!(value(&wb, at(5, 5)), Some(&CellValue::Number(6.0)));
        h.redo(&mut wb).unwrap();
        assert_eq!(value(&wb, at(0, 0)), Some(&CellValue::Number(10.0)));
        assert_eq!(value(&wb, at(2, 0)), Some(&CellValue::Number(3.0)));
    }

    #[test]
    fn edited_cell_conflicts_and_nothing_changes() {
        let (mut wb, mut h, mut s, id) = setup(vec![
            SheetOp::set_cell(0, at(2, 0), num(3.0)),
            SheetOp::set_cell(0, at(0, 0), num(10.0)),
        ]);
        h.apply(&mut wb, "Type", &SheetOp::set_cell(0, at(0, 0), num(7.0)))
            .unwrap();
        let before = wb.clone();
        let err = s.accept(id, &mut wb, &mut h).unwrap_err();
        let SuggestError::Conflict(c) = err else {
            panic!("expected a conflict, got {err:?}")
        };
        assert_eq!(c.suggestion, id);
        assert_eq!(c.op, 1);
        assert_eq!(
            c.target,
            SheetTarget::Cell {
                sheet: 0,
                at: at(0, 0)
            }
        );
        assert_eq!(c.expected, SheetValue::Cell(Some(num(1.0))));
        assert_eq!(c.found, SheetValue::Cell(Some(num(7.0))));
        assert_eq!(wb, before);
        assert_eq!(h.undo_label(), Some("Type"));
        assert!(s.get(id).is_some());
        // The op that does not conflict can still be accepted alone.
        s.accept_op(id, 0, &mut wb, &mut h).unwrap();
        assert_eq!(value(&wb, at(2, 0)), Some(&CellValue::Number(3.0)));
        assert_eq!(s.get(id).unwrap().ops().len(), 1);
        assert!(matches!(
            s.accept_all(&mut wb, &mut h),
            Err(SuggestError::Conflict(_))
        ));
        s.reject_all();
        assert!(s.is_empty());
    }

    #[test]
    fn deleting_rows_conflicts_when_their_content_changed() {
        let (mut wb, mut h, mut s, id) = setup(vec![SheetOp::delete(0, Axis::Rows, 1, 2)]);
        // An edit outside the rows to delete is no conflict...
        h.apply(&mut wb, "Type", &SheetOp::set_cell(0, at(9, 0), num(1.0)))
            .unwrap();
        // ...but one inside is.
        h.apply(&mut wb, "Type", &SheetOp::set_cell(0, at(2, 3), num(1.0)))
            .unwrap();
        let err = s.accept(id, &mut wb, &mut h).unwrap_err();
        assert!(
            matches!(err, SuggestError::Conflict(c) if matches!(c.target, SheetTarget::Band { .. }))
        );
        h.undo(&mut wb).unwrap();
        s.accept(id, &mut wb, &mut h).unwrap();
        assert_eq!(value(&wb, at(1, 0)), Some(&CellValue::Number(4.0)));
    }

    #[test]
    fn renamed_sheet_conflicts() {
        let (mut wb, mut h, mut s, id) = setup(vec![SheetOp::set_cell(0, at(9, 9), num(1.0))]);
        h.apply(&mut wb, "Rename", &SheetOp::rename_sheet(0, "Other"))
            .unwrap();
        let err = s.accept(id, &mut wb, &mut h).unwrap_err();
        assert!(matches!(err, SuggestError::Conflict(c) if c.target == SheetTarget::SheetName(0)));
    }

    #[test]
    fn single_ops_and_dependent_ops() {
        // Op 1 was checked against the sheet after op 0 inserted a row.
        let (mut wb, mut h, mut s, id) = setup(vec![
            SheetOp::insert(0, Axis::Rows, 0, 1),
            SheetOp::set_cell(0, at(0, 0), num(9.0)),
        ]);
        let err = s.accept_op(id, 1, &mut wb, &mut h).unwrap_err();
        assert!(matches!(err, SuggestError::Conflict(c) if c.op == 1));
        assert_eq!(wb, workbook());
        assert!(!h.can_undo());
        s.accept_op(id, 0, &mut wb, &mut h).unwrap();
        s.accept_op(id, 0, &mut wb, &mut h).unwrap();
        assert!(s.is_empty());
        assert_eq!(value(&wb, at(0, 0)), Some(&CellValue::Number(9.0)));
        assert_eq!(value(&wb, at(1, 0)), Some(&CellValue::Number(1.0)));
        h.undo(&mut wb).unwrap();
        h.undo(&mut wb).unwrap();
        assert_eq!(wb, workbook());
    }

    #[test]
    fn reject_single_op_and_whole_suggestion() {
        let (mut wb, mut h, mut s, id) = setup(vec![
            SheetOp::set_cell(0, at(0, 0), num(10.0)),
            SheetOp::set_cell(0, at(1, 0), num(20.0)),
        ]);
        let other = s
            .propose(
                &mut wb,
                "Other",
                "user",
                vec![SheetOp::set_cell(0, at(7, 0), num(1.0))],
            )
            .unwrap();
        assert!(s.reject_op(id, 0));
        assert!(!s.reject_op(id, 5));
        s.accept_all(&mut wb, &mut h).unwrap();
        assert_eq!(value(&wb, at(0, 0)), Some(&CellValue::Number(1.0)));
        assert_eq!(value(&wb, at(1, 0)), Some(&CellValue::Number(20.0)));
        assert_eq!(value(&wb, at(7, 0)), Some(&CellValue::Number(1.0)));
        assert_eq!(h.undo_label(), Some("Accept all suggestions"));
        assert!(!s.reject(other));
        assert!(matches!(
            s.accept(other, &mut wb, &mut h),
            Err(SuggestError::NotFound(_))
        ));
    }

    #[test]
    fn invalid_proposal_names_the_failing_op() {
        let mut wb = workbook();
        let mut s = Suggestions::new();
        let ops = vec![
            SheetOp::set_cell(0, at(0, 0), num(5.0)),
            SheetOp::set_cell(3, at(0, 0), num(5.0)),
        ];
        let err = s.propose(&mut wb, "Bad", "model-x", ops).unwrap_err();
        assert!(matches!(err, SuggestError::Failed { op: 1, .. }));
        assert_eq!(wb, workbook());
        assert!(s.is_empty());
    }
}
