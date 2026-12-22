//! Tracked edits of table rows and columns, and accepting or rejecting
//! them.
//!
//! No operation changes the tracking of a cell. A row whose tracking
//! changes is taken out and put back with the same ids, which every reader
//! of operations already understands.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use crate::doc::*;

use super::track::Only;
use super::{DocOp, Fragment, RowContent};

/// What becomes of a row or cell.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Keep,
    Change,
    Remove,
}

impl Doc {
    fn table_or_err(&self, id: BlockId) -> Result<&Table, DocError> {
        self.table(id).ok_or(match self.block(id) {
            Some(_) => DocError::NotTable(id),
            None => DocError::NoBlock(id),
        })
    }

    /// A row with a copy of everything in it.
    fn row_content(&self, row: Row) -> RowContent {
        let blocks = row
            .cells
            .iter()
            .flat_map(|c| self.blocks_from(&c.blocks))
            .filter_map(|b| Some((b, self.block(b)?.clone())))
            .collect();
        RowContent { row, blocks }
    }

    fn replace_row(&self, table: BlockId, index: usize, row: Row) -> [DocOp; 2] {
        [
            DocOp::DeleteRow { table, index },
            DocOp::InsertRow {
                table,
                index,
                row: self.row_content(row),
            },
        ]
    }

    /// Operations that take a table out. A container that would be left
    /// without a paragraph gets an empty one.
    fn delete_table(&self, table: BlockId) -> Vec<DocOp> {
        let mut ops = Vec::new();
        if let Some(parent) = self.parent(table) {
            let mut kids = self.children(parent).unwrap_or_default().iter();
            if !kids.any(|b| self.paragraph(*b).is_some()) {
                ops.push(DocOp::insert_paragraph(
                    parent,
                    Some(table),
                    self.unused_block_id(table),
                    Paragraph::default(),
                ));
            }
        }
        ops.push(DocOp::DeleteBlocks {
            first: table,
            count: 1,
        });
        ops
    }

    fn row_segments(&self, row: &Row) -> Vec<Segment> {
        let ids = row.cells.iter().flat_map(|c| self.cell_paragraphs(c));
        self.whole_segments(ids.collect())
    }

    /// Inserts a row as a tracked insertion.
    pub fn tracked_insert_row(
        &self,
        table: BlockId,
        index: usize,
        mut row: RowContent,
        by: &Revision,
    ) -> Vec<DocOp> {
        let by = Arc::new(by.clone());
        for c in &mut row.row.cells {
            c.track(|t| {
                t.row_inserted = Some(by.clone());
                t.row_deleted = None;
            });
        }
        vec![DocOp::InsertRow { table, index, row }]
    }

    /// Deletes rows as a tracked deletion: they stay, marked, and so does
    /// their text. Rows that `by` inserted go away at once.
    pub fn tracked_delete_rows(
        &self,
        table: BlockId,
        rows: Range<usize>,
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let t = self.table_or_err(table)?;
        if rows.end > t.rows.len() {
            return Err(DocError::NoRowOrColumn(rows.end));
        }
        let text = t.rows[rows.clone()].iter();
        let text: Vec<_> = text.map(|r| self.row_segments(r)).collect();
        let (mut ops, gone) = self.delete_rows(table, t, rows, by);
        for s in text {
            if !s.iter().any(|s| gone.contains(&s.block)) {
                ops.extend(self.delete_segments(&s, by));
            }
        }
        Ok(ops)
    }

    /// Deletes rows but not the text in them. Returns the paragraphs that
    /// went away too.
    fn delete_rows(
        &self,
        table: BlockId,
        t: &Table,
        rows: Range<usize>,
        by: &Revision,
    ) -> (Vec<DocOp>, HashSet<BlockId>) {
        let revision = Arc::new(by.clone());
        let own = |r: &Row| r.inserted().is_some_and(|r| r.author == by.author);
        let mut gone = HashSet::new();
        if !t.rows.is_empty() && rows.len() == t.rows.len() && t.rows.iter().all(own) {
            for r in &t.rows {
                gone.extend(self.row_segments(r).iter().map(|s| s.block));
            }
            return (self.delete_table(table), gone);
        }
        let mut ops = Vec::new();
        for index in rows.rev() {
            let row = &t.rows[index];
            if own(row) {
                ops.push(DocOp::DeleteRow { table, index });
                gone.extend(self.row_segments(row).iter().map(|s| s.block));
            } else if row.deleted().is_none() {
                let mut new = row.clone();
                for c in &mut new.cells {
                    c.track(|t| t.row_deleted = Some(revision.clone()));
                }
                ops.extend(self.replace_row(table, index, new));
            }
        }
        (ops, gone)
    }

    /// Marks the rows of the tables between two places outside them as
    /// deleted. Returns the paragraphs that went away.
    pub(crate) fn delete_tables_between(
        &self,
        segments: &[Segment],
        by: &Revision,
    ) -> (Vec<DocOp>, HashSet<BlockId>) {
        let mut ops = Vec::new();
        let mut gone = HashSet::new();
        let ends = [segments.first(), segments.last()];
        let ends = ends.map(|s| self.tables_around(s.map_or(&[], std::slice::from_ref)));
        for id in self.tables_around(segments) {
            let inside = |t: &BlockId| ends.iter().any(|e| e.contains(t));
            let Some(t) = self.table(id).filter(|_| !inside(&id)) else {
                continue;
            };
            let first = t.rows.first().map(|r| self.row_segments(r));
            if first.is_some_and(|s| s.iter().any(|s| gone.contains(&s.block))) {
                continue;
            }
            let (more, less) = self.delete_rows(id, t, 0..t.rows.len(), by);
            ops.extend(more);
            gone.extend(less);
        }
        (ops, gone)
    }

    /// Inserts a column as a tracked insertion of its cells. The arguments
    /// are those of [`DocOp::InsertColumn`].
    pub fn tracked_insert_column(
        &self,
        table: BlockId,
        index: usize,
        width: Twips,
        mut cells: Vec<Cell>,
        blocks: Vec<(BlockId, Block)>,
        by: &Revision,
    ) -> Vec<DocOp> {
        let by = Arc::new(by.clone());
        let rows = self.table(table).map_or(&[][..], |t| &t.rows);
        for (i, c) in cells.iter_mut().enumerate() {
            let row = rows.get(i);
            c.track(|t| {
                t.inserted = Some(by.clone());
                // The new cell goes where its row goes.
                t.row_inserted = row.and_then(Row::inserted).cloned();
                t.row_deleted = row.and_then(Row::deleted).cloned();
            });
        }
        vec![DocOp::InsertColumn {
            table,
            index,
            width,
            cells,
            blocks,
        }]
    }

    /// Deletes a column as a tracked deletion of its cells. A column that
    /// `by` inserted goes away at once. As with [`DocOp::DeleteColumn`] the
    /// table must have no merged cells.
    pub fn tracked_delete_column(
        &self,
        table: BlockId,
        index: usize,
        by: &Revision,
    ) -> Result<Vec<DocOp>, DocError> {
        let t = self.table_or_err(table)?;
        if !t.is_simple() {
            return Err(DocError::TableNotSimple);
        }
        if index >= t.grid.len() {
            return Err(DocError::NoRowOrColumn(index));
        }
        let own = |r: &Row| {
            let t = r.cells[index].tracked.as_deref();
            let who = t.and_then(|t| t.inserted.as_ref());
            who.is_some_and(|r| r.author == by.author)
        };
        if t.rows.iter().all(own) {
            return Ok(match t.grid.len() {
                1 => self.delete_table(table),
                _ => vec![DocOp::DeleteColumn { table, index }],
            });
        }
        let revision = Arc::new(by.clone());
        let mut ops = Vec::new();
        for (i, row) in t.rows.iter().enumerate() {
            let cell = &row.cells[index];
            if cell.tracked.as_ref().is_none_or(|t| t.deleted.is_none()) {
                let mut new = row.clone();
                new.cells[index].track(|t| t.deleted = Some(revision.clone()));
                ops.extend(self.replace_row(table, i, new));
            }
        }
        for row in &t.rows {
            let ids = self.cell_paragraphs(&row.cells[index]);
            ops.extend(self.delete_segments(&self.whole_segments(ids), by));
        }
        Ok(ops)
    }

    /// Accepts or rejects the changes of tables that `segments` cover.
    /// Returns the paragraphs that went away.
    pub(crate) fn settle_tables(
        &self,
        segments: &[Segment],
        accept: bool,
        only: &Only,
    ) -> (Vec<DocOp>, HashSet<BlockId>) {
        let mut ops = Vec::new();
        let mut gone: HashSet<BlockId> = HashSet::new();
        let tables = self.tables_around(segments);
        let tracked = |t: &BlockId| self.table(*t).is_some_and(Table::is_tracked);
        if !tables.iter().any(tracked) {
            return (ops, gone);
        }
        let whole = self.whole(segments);
        for id in tables {
            let Some(t) = self.table(id).filter(|t| t.is_tracked()) else {
                continue;
            };
            let plan = TablePlan::new(self, t, accept, only, &whole);
            if t.rows
                .iter()
                .flat_map(|r| self.row_segments(r))
                .any(|s| gone.contains(&s.block))
            {
                // It is in a row or cell that goes.
                continue;
            }
            gone.extend(plan.gone.iter().copied());
            ops.extend(plan.ops(self, id, t));
        }
        (ops, gone)
    }
}

/// What accepting or rejecting changes makes of a table.
struct TablePlan {
    rows: Vec<(Fate, Vec<Fate>, Row)>,
    /// The table's own properties before a change that is rejected.
    old: Option<TableChange>,
    gone: HashSet<BlockId>,
}

impl TablePlan {
    fn new(doc: &Doc, t: &Table, accept: bool, only: &Only, whole: &HashSet<BlockId>) -> Self {
        let mut old = None;
        let mut gone = HashSet::new();
        let ids: Vec<Vec<Vec<BlockId>>> = t
            .rows
            .iter()
            .map(|r| r.cells.iter().map(|c| doc.cell_paragraphs(c)).collect())
            .collect();
        let covered = |ids: &[BlockId]| ids.iter().all(|b| whole.contains(b));
        let whole_table = ids.iter().flatten().all(|c| covered(c));
        // Clears a mark and says whether what it is on goes away.
        let settle = |mark: &mut Option<Arc<Revision>>, kind, inserted: bool| {
            let Some(r) = mark.take_if(|r| only.wants(kind, r)) else {
                return Fate::Keep;
            };
            drop(r);
            match inserted != accept {
                true => Fate::Remove,
                false => Fate::Change,
            }
        };
        let worse = |a: Fate, b: Fate| match (a, b) {
            (Fate::Remove, _) | (_, Fate::Remove) => Fate::Remove,
            (Fate::Change, _) | (_, Fate::Change) => Fate::Change,
            _ => Fate::Keep,
        };
        let mut rows = Vec::new();
        for (r, row) in t.rows.iter().enumerate() {
            let whole_row = ids[r].iter().all(|c| covered(c));
            let mut new = row.clone();
            let mut row_fate = Fate::Keep;
            let mut fates = Vec::new();
            let mut row_origin = None;
            for (c, cell) in new.cells.iter_mut().enumerate() {
                let mut fate = Fate::Keep;
                let mut origin = None;
                if cell.tracked.is_some() {
                    cell.track(|t| {
                        if whole_row {
                            let a = settle(&mut t.row_inserted, ChangeKind::RowInserted, true);
                            let b = settle(&mut t.row_deleted, ChangeKind::RowDeleted, false);
                            row_fate = worse(row_fate, worse(a, b));
                        }
                        if covered(&ids[r][c]) {
                            let a = settle(&mut t.inserted, ChangeKind::CellInserted, true);
                            let b = settle(&mut t.deleted, ChangeKind::CellDeleted, false);
                            fate = worse(a, b);
                        }
                        t.changes.retain(|change| {
                            let covered = match change.level {
                                TableLevel::Table => whole_table,
                                TableLevel::Row => whole_row,
                                TableLevel::Cell => covered(&ids[r][c]),
                            };
                            if !covered || !only.wants(ChangeKind::TableFormatted, &change.revision)
                            {
                                return true;
                            }
                            row_fate = worse(row_fate, Fate::Change);
                            if !accept {
                                match change.level {
                                    TableLevel::Table => old = Some(change.clone()),
                                    TableLevel::Row => row_origin = Some(change.origin.clone()),
                                    TableLevel::Cell => origin = Some(change.clone()),
                                }
                            }
                            false
                        });
                    });
                }
                if let Some(o) = origin {
                    cell.origin = o.origin;
                    if let Some((span, v_merge, width)) = o.cell {
                        (cell.span, cell.v_merge, cell.width) = (span, v_merge, width);
                    }
                }
                fates.push(fate);
            }
            if let Some(o) = row_origin {
                new.origin = o;
            }
            if fates.iter().all(|f| *f == Fate::Remove) {
                row_fate = Fate::Remove;
            }
            for (cell, fate) in ids[r].iter().zip(&fates) {
                if row_fate == Fate::Remove || *fate == Fate::Remove {
                    gone.extend(cell.iter().copied());
                }
            }
            rows.push((row_fate, fates, new));
        }
        TablePlan { rows, old, gone }
    }

    fn ops(mut self, doc: &Doc, id: BlockId, t: &Table) -> Vec<DocOp> {
        if self.rows.iter().all(|r| r.0 == Fate::Remove) {
            return doc.delete_table(id);
        }
        // Columns that go whole take their width along.
        let mut columns = Vec::new();
        if t.is_simple() && self.old.is_none() {
            let kept = |r: &&(Fate, Vec<Fate>, Row)| r.0 != Fate::Remove;
            let goes = |c: usize| {
                self.rows
                    .iter()
                    .filter(kept)
                    .all(|r| r.1[c] == Fate::Remove)
            };
            columns = (0..t.grid.len()).filter(|c| goes(*c)).collect();
            let single = self.rows.iter().filter(kept).any(|r| {
                let mut f = r.1.iter().enumerate();
                f.any(|(c, f)| *f == Fate::Remove && !columns.contains(&c))
            });
            if single {
                columns.clear();
            }
        }
        for (fate, cells, row) in &mut self.rows {
            for c in (0..cells.len()).rev() {
                match cells[c] {
                    Fate::Keep => {}
                    Fate::Remove if columns.contains(&c) => {}
                    Fate::Remove => {
                        row.cells.remove(c);
                        *fate = if *fate == Fate::Keep {
                            Fate::Change
                        } else {
                            *fate
                        };
                    }
                    Fate::Change => {
                        *fate = if *fate == Fate::Keep {
                            Fate::Change
                        } else {
                            *fate
                        };
                    }
                }
            }
        }
        if let Some(old) = self.old {
            let rows = self.rows.into_iter().filter(|r| r.0 != Fate::Remove);
            let table = Table {
                grid: old.grid.unwrap_or_else(|| t.grid.clone()),
                rows: rows.map(|r| r.2).collect(),
                origin: old.origin,
            };
            let cells = table.rows.iter().flat_map(|r| &r.cells);
            let inner = cells.flat_map(|c| doc.blocks_from(&c.blocks));
            let mut blocks: Vec<(BlockId, Block)> = inner
                .filter_map(|b| Some((b, doc.block(b)?.clone())))
                .collect();
            blocks.push((id, Block::Table(table)));
            let parent = doc.parent(id).unwrap_or(Container::Body);
            let index = doc.index_of(id).unwrap_or(0);
            let siblings = doc.children(parent).unwrap_or_default();
            return vec![
                DocOp::DeleteBlocks {
                    first: id,
                    count: 1,
                },
                DocOp::InsertBlocks {
                    parent,
                    after: index.checked_sub(1).map(|i| siblings[i]),
                    blocks: Fragment {
                        top: vec![id],
                        blocks,
                    },
                },
            ];
        }
        let mut ops = Vec::new();
        for (index, (fate, _, row)) in self.rows.into_iter().enumerate().rev() {
            match fate {
                Fate::Keep => {}
                Fate::Remove => ops.push(DocOp::DeleteRow { table: id, index }),
                Fate::Change => ops.extend(doc.replace_row(id, index, row)),
            }
        }
        for index in columns.into_iter().rev() {
            ops.push(DocOp::DeleteColumn { table: id, index });
        }
        ops
    }
}
