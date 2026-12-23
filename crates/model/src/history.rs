//! Operation log: every edit, human or AI, is an operation.

/// A document that changes only through operations.
pub trait Document {
    type Op: Clone + std::fmt::Debug;
    type Error: std::error::Error;
    /// Apply `op` and return the operation that undoes it. On error the
    /// document is unchanged.
    fn apply(&mut self, op: &Self::Op) -> Result<Self::Op, Self::Error>;
}

/// Applies `ops` in order, all or nothing. Returns the operations that undo
/// them, in the order they must be applied.
pub(crate) fn apply_all<D: Document>(doc: &mut D, ops: &[D::Op]) -> Result<Vec<D::Op>, D::Error> {
    let mut inverses = Vec::with_capacity(ops.len());
    for op in ops {
        match doc.apply(op) {
            Ok(inverse) => inverses.push(inverse),
            Err(error) => {
                roll_back(doc, inverses);
                return Err(error);
            }
        }
    }
    inverses.reverse();
    Ok(inverses)
}

/// Undoes operations whose inverses were collected in application order.
pub(crate) fn roll_back<D: Document>(doc: &mut D, inverses: Vec<D::Op>) {
    for op in inverses.iter().rev() {
        if let Err(error) = doc.apply(op) {
            panic!("an inverse operation failed, so the Document implementation is wrong: {error}");
        }
    }
}

struct Step<Op> {
    /// Unique per state, so the saved state can be recognised.
    id: u64,
    label: String,
    /// Operations that revert this step, in application order.
    ops: Vec<Op>,
}

/// Undo and redo stacks for one document.
///
/// Every change goes through a transaction: a labelled group of operations
/// that is applied completely or not at all and is undone as one step.
pub struct History<D: Document> {
    undo: Vec<Step<D::Op>>,
    redo: Vec<Step<D::Op>>,
    next_id: u64,
    /// Id of the top undo step when saved (`None` for an empty stack), or
    /// `None` when the saved state is not known.
    saved: Option<Option<u64>>,
    /// Merge key of the top undo step while it may still grow.
    merging: Option<u64>,
}

impl<D: Document> Default for History<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D: Document> History<D> {
    /// An empty history whose current state counts as saved.
    pub fn new() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved: Some(None),
            merging: None,
        }
    }

    /// Runs `f` as one undo step. If `f` returns an error, every operation it
    /// applied is undone and the history is unchanged. A transaction that
    /// applies nothing leaves no step.
    pub fn transact<T, E>(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        f: impl FnOnce(&mut Transaction<'_, D>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run(doc, label.into(), None, f)
    }

    /// Like [`History::transact`], but joins the previous step if that was
    /// also made with `key` and nothing ended the merge in between: undo,
    /// redo, saving, [`History::end_merge`] or an edit with another key.
    /// Use it for consecutive typing in one cell or paragraph.
    pub fn transact_merging<T, E>(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        key: u64,
        f: impl FnOnce(&mut Transaction<'_, D>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.run(doc, label.into(), Some(key), f)
    }

    /// Applies one operation as one undo step.
    pub fn apply(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        op: &D::Op,
    ) -> Result<(), D::Error> {
        self.transact(doc, label, |tx| tx.apply(op))
    }

    /// Applies `ops` in order as one undo step, all or nothing.
    pub fn apply_ops(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        ops: &[D::Op],
    ) -> Result<(), D::Error> {
        self.transact(doc, label, |tx| ops.iter().try_for_each(|op| tx.apply(op)))
    }

    /// The next edit starts a new step, even with the same merge key.
    pub fn end_merge(&mut self) {
        self.merging = None;
    }

    /// Undoes the last step. Returns false when there is nothing to undo.
    /// On error the document and the history are unchanged.
    pub fn undo(&mut self, doc: &mut D) -> Result<bool, D::Error> {
        move_step(doc, &mut self.undo, &mut self.redo).inspect(|_| self.merging = None)
    }

    /// Redoes the last undone step. Returns false when there is nothing to
    /// redo. On error the document and the history are unchanged.
    pub fn redo(&mut self, doc: &mut D) -> Result<bool, D::Error> {
        move_step(doc, &mut self.redo, &mut self.undo).inspect(|_| self.merging = None)
    }

    /// Undoes everything and gives the operations that do it again, the
    /// first one first. The history is empty then.
    pub fn take_forward(&mut self, doc: &mut D) -> Result<Vec<D::Op>, D::Error> {
        self.redo.clear();
        while self.undo(doc)? {}
        let steps = std::mem::take(&mut self.redo).into_iter().rev();
        Ok(steps.flat_map(|s| s.ops).collect())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Label of the step [`History::undo`] would undo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    /// Label of the step [`History::redo`] would redo.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// How many steps [`History::undo`] can undo.
    pub fn steps(&self) -> usize {
        self.undo.len()
    }

    /// Makes one step of all but the first `keep` steps.
    pub fn join_steps(&mut self, keep: usize, label: impl Into<String>) {
        if self.undo.len() <= keep {
            return;
        }
        let joined = self.undo.split_off(keep);
        let id = joined.last().map_or(0, |s| s.id);
        self.undo.push(Step {
            id,
            label: label.into(),
            ops: joined.into_iter().rev().flat_map(|s| s.ops).collect(),
        });
        self.merging = None;
    }

    /// Records the current state as the saved one.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.top_id());
        self.merging = None;
    }

    /// No state counts as saved, for example after the file was lost.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// Whether the document differs from the last saved state.
    pub fn is_modified(&self) -> bool {
        self.saved != Some(self.top_id())
    }

    fn top_id(&self) -> Option<u64> {
        self.undo.last().map(|s| s.id)
    }

    fn run<T, E>(
        &mut self,
        doc: &mut D,
        label: String,
        key: Option<u64>,
        f: impl FnOnce(&mut Transaction<'_, D>) -> Result<T, E>,
    ) -> Result<T, E> {
        let mut tx = Transaction {
            doc,
            inverses: Vec::new(),
        };
        let result = f(&mut tx);
        let Transaction { doc, inverses } = tx;
        match result {
            Err(error) => {
                roll_back(doc, inverses);
                Err(error)
            }
            Ok(value) => {
                if !inverses.is_empty() {
                    self.record(label, key, inverses);
                }
                Ok(value)
            }
        }
    }

    fn record(&mut self, label: String, key: Option<u64>, mut ops: Vec<D::Op>) {
        ops.reverse();
        self.redo.clear();
        let id = self.next_id;
        self.next_id += 1;
        match self.undo.last_mut() {
            // `merging` is cleared on save, so the saved step never grows.
            Some(top) if key.is_some() && key == self.merging => {
                ops.append(&mut top.ops);
                top.ops = ops;
                top.id = id;
                top.label = label;
            }
            _ => self.undo.push(Step { id, label, ops }),
        }
        self.merging = key;
    }
}

fn move_step<D: Document>(
    doc: &mut D,
    from: &mut Vec<Step<D::Op>>,
    to: &mut Vec<Step<D::Op>>,
) -> Result<bool, D::Error> {
    let Some(step) = from.pop() else {
        return Ok(false);
    };
    match apply_all(doc, &step.ops) {
        Ok(ops) => {
            to.push(Step { ops, ..step });
            Ok(true)
        }
        Err(error) => {
            from.push(step);
            Err(error)
        }
    }
}

/// Operations applied inside [`History::transact`].
pub struct Transaction<'a, D: Document> {
    doc: &'a mut D,
    inverses: Vec<D::Op>,
}

impl<D: Document> Transaction<'_, D> {
    /// Applies `op`. On error the document is unchanged and the transaction
    /// may continue; returning the error from the closure rolls it all back.
    pub fn apply(&mut self, op: &D::Op) -> Result<(), D::Error> {
        let inverse = self.doc.apply(op)?;
        self.inverses.push(inverse);
        Ok(())
    }

    /// The document as it is now, with this transaction's operations applied.
    pub fn doc(&self) -> &D {
        self.doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of numbers; ops write one slot or fail on a missing slot.
    #[derive(Debug, Clone, PartialEq)]
    struct Slots(Vec<i32>);

    #[derive(Debug, Clone)]
    struct Set(usize, i32);

    #[derive(Debug, PartialEq, thiserror::Error)]
    #[error("no slot {0}")]
    struct NoSlot(usize);

    impl Document for Slots {
        type Op = Set;
        type Error = NoSlot;
        fn apply(&mut self, op: &Set) -> Result<Set, NoSlot> {
            let slot = self.0.get_mut(op.0).ok_or(NoSlot(op.0))?;
            let old = std::mem::replace(slot, op.1);
            Ok(Set(op.0, old))
        }
    }

    fn setup() -> (Slots, History<Slots>) {
        (Slots(vec![0; 4]), History::new())
    }

    #[test]
    fn failed_transaction_leaves_no_trace() {
        let (mut doc, mut h) = setup();
        h.apply(&mut doc, "first", &Set(0, 9)).unwrap();
        h.undo(&mut doc).unwrap();
        // A redo step exists; a failed edit must not clear it.
        let err = h.apply_ops(&mut doc, "bad", &[Set(1, 5), Set(2, 6), Set(7, 1)]);
        assert_eq!(err, Err(NoSlot(7)));
        assert_eq!(doc, Slots(vec![0; 4]));
        assert!(!h.can_undo());
        assert_eq!(h.redo_label(), Some("first"));
        assert!(!h.is_modified());
    }

    #[test]
    fn transaction_is_one_step_and_undoes_in_reverse() {
        let (mut doc, mut h) = setup();
        h.apply_ops(&mut doc, "fill", &[Set(0, 1), Set(0, 2), Set(1, 3)])
            .unwrap();
        assert_eq!(doc, Slots(vec![2, 3, 0, 0]));
        assert_eq!(h.undo_label(), Some("fill"));
        assert!(h.undo(&mut doc).unwrap());
        assert_eq!(doc, Slots(vec![0; 4]));
        assert!(!h.can_undo());
        assert!(h.redo(&mut doc).unwrap());
        assert_eq!(doc, Slots(vec![2, 3, 0, 0]));
        assert!(!h.redo(&mut doc).unwrap());
    }

    #[test]
    fn steps_join_into_one() {
        let (mut doc, mut h) = setup();
        let start = doc.clone();
        h.apply(&mut doc, "a", &Set(0, 7)).unwrap();
        let after_a = doc.clone();
        h.apply(&mut doc, "b", &Set(0, 8)).unwrap();
        h.apply(&mut doc, "c", &Set(0, 9)).unwrap();
        let end = doc.clone();
        h.join_steps(5, "nothing");
        assert_eq!(h.steps(), 3);
        h.join_steps(1, "b and c");
        assert_eq!((h.steps(), h.undo_label()), (2, Some("b and c")));
        assert!(h.undo(&mut doc).unwrap());
        assert_eq!(doc, after_a);
        assert!(h.redo(&mut doc).unwrap());
        assert_eq!(doc, end);
        assert!(h.undo(&mut doc).unwrap() && h.undo(&mut doc).unwrap());
        assert_eq!(doc, start);
    }

    #[test]
    fn closure_error_rolls_back() {
        let (mut doc, mut h) = setup();
        let r: Result<(), &str> = h.transact(&mut doc, "x", |tx| {
            tx.apply(&Set(0, 1)).unwrap();
            // A failed op inside may be handled; the transaction goes on.
            assert!(tx.apply(&Set(9, 1)).is_err());
            assert_eq!(tx.doc().0[0], 1);
            Err("changed my mind")
        });
        assert_eq!(r, Err("changed my mind"));
        assert_eq!(doc, Slots(vec![0; 4]));
        assert!(!h.can_undo());
    }

    #[test]
    fn empty_transaction_adds_no_step() {
        let (mut doc, mut h) = setup();
        h.apply_ops(&mut doc, "nothing", &[]).unwrap();
        assert!(!h.can_undo());
        assert!(!h.is_modified());
    }

    #[test]
    fn new_edit_clears_redo() {
        let (mut doc, mut h) = setup();
        h.apply(&mut doc, "a", &Set(0, 1)).unwrap();
        h.apply(&mut doc, "b", &Set(1, 2)).unwrap();
        h.undo(&mut doc).unwrap();
        assert!(h.can_redo());
        h.apply(&mut doc, "c", &Set(2, 3)).unwrap();
        assert!(!h.can_redo());
        assert_eq!(doc, Slots(vec![1, 0, 3, 0]));
    }

    #[test]
    fn merging_typing() {
        let (mut doc, mut h) = setup();
        for v in 1..=3 {
            h.transact_merging(&mut doc, "typing", 7, |tx| tx.apply(&Set(0, v)))
                .unwrap();
        }
        // Another key starts a new step.
        h.transact_merging(&mut doc, "typing", 8, |tx| tx.apply(&Set(1, 5)))
            .unwrap();
        h.transact_merging(&mut doc, "typing", 8, |tx| tx.apply(&Set(1, 6)))
            .unwrap();
        h.end_merge();
        h.transact_merging(&mut doc, "typing", 8, |tx| tx.apply(&Set(1, 7)))
            .unwrap();
        assert_eq!(doc, Slots(vec![3, 7, 0, 0]));
        h.undo(&mut doc).unwrap();
        assert_eq!(doc, Slots(vec![3, 6, 0, 0]));
        h.undo(&mut doc).unwrap();
        assert_eq!(doc, Slots(vec![3, 0, 0, 0]));
        h.undo(&mut doc).unwrap();
        assert_eq!(doc, Slots(vec![0; 4]));
        assert!(!h.can_undo());
        // Redo restores the merged step whole.
        h.redo(&mut doc).unwrap();
        assert_eq!(doc, Slots(vec![3, 0, 0, 0]));
    }

    #[test]
    fn merge_ends_at_undo_and_at_save() {
        let (mut doc, mut h) = setup();
        h.transact_merging(&mut doc, "t", 1, |tx| tx.apply(&Set(0, 1)))
            .unwrap();
        h.mark_saved();
        h.transact_merging(&mut doc, "t", 1, |tx| tx.apply(&Set(0, 2)))
            .unwrap();
        assert!(h.is_modified());
        h.undo(&mut doc).unwrap();
        assert_eq!(doc.0[0], 1);
        assert!(!h.is_modified());

        h.transact_merging(&mut doc, "t", 1, |tx| tx.apply(&Set(1, 1)))
            .unwrap();
        h.undo(&mut doc).unwrap();
        h.transact_merging(&mut doc, "t", 1, |tx| tx.apply(&Set(2, 1)))
            .unwrap();
        h.undo(&mut doc).unwrap();
        assert_eq!(doc, Slots(vec![1, 0, 0, 0]));
    }

    #[test]
    fn modified_through_undo_and_redo() {
        let (mut doc, mut h) = setup();
        assert!(!h.is_modified());
        h.apply(&mut doc, "a", &Set(0, 1)).unwrap();
        assert!(h.is_modified());
        h.undo(&mut doc).unwrap();
        assert!(!h.is_modified());
        h.redo(&mut doc).unwrap();
        assert!(h.is_modified());
        h.mark_saved();
        assert!(!h.is_modified());
        h.apply(&mut doc, "b", &Set(1, 1)).unwrap();
        assert!(h.is_modified());
        h.undo(&mut doc).unwrap();
        assert!(!h.is_modified());
        h.undo(&mut doc).unwrap();
        assert!(h.is_modified());
        h.redo(&mut doc).unwrap();
        assert!(!h.is_modified());
        // The saved state lies on the redo stack; a new edit drops it for good.
        h.undo(&mut doc).unwrap();
        h.apply(&mut doc, "c", &Set(2, 1)).unwrap();
        assert!(h.is_modified());
        h.undo(&mut doc).unwrap();
        assert!(h.is_modified());
        h.mark_unsaved();
        assert!(h.is_modified());
    }
}
