//! Tracked changes of table rows, cells and table formatting.
//!
//! Everything is kept on the cells ([`Cell::tracked`]): a row is inserted
//! or deleted when its cells say so. So whoever draws a cell sees from the
//! cell alone whether it is inserted or deleted.

use std::collections::HashSet;

use super::*;

/// Tracked changes of a cell and of what it is part of.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct CellTrack {
    /// Who inserted the whole row. The same on every cell of the row.
    pub row_inserted: Option<Arc<Revision>>,
    pub row_deleted: Option<Arc<Revision>>,
    /// Who inserted this cell alone, as part of a column for example.
    pub inserted: Option<Arc<Revision>>,
    pub deleted: Option<Arc<Revision>>,
    /// Tracked changes of formatting. That of a row is kept on one of its
    /// cells and that of a table on one of the table's: the first one when
    /// it was made. See [`Row::change`] and [`Table::change`].
    pub changes: Vec<TableChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableLevel {
    Table,
    Row,
    Cell,
}

/// A tracked change of the formatting of a table, row or cell.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableChange {
    pub level: TableLevel,
    pub revision: Revision,
    /// The markup of the formatting before the change, in the place of the
    /// `origin` it goes back to.
    pub origin: Option<Arc<str>>,
    /// The column widths before, for a table.
    pub grid: Option<Vec<Twips>>,
    /// Span, vertical merge and width before, for a cell.
    pub cell: Option<(u32, Option<VMerge>, Option<Twips>)>,
}

impl CellTrack {
    pub fn is_empty(&self) -> bool {
        *self == CellTrack::default()
    }
}

impl Cell {
    /// Who inserted this cell, alone or with its row.
    pub fn inserted(&self) -> Option<&Revision> {
        let t = self.tracked.as_deref()?;
        t.row_inserted.as_deref().or(t.inserted.as_deref())
    }

    /// Who deleted this cell, alone or with its row. It stays until that
    /// is accepted.
    pub fn deleted(&self) -> Option<&Revision> {
        let t = self.tracked.as_deref()?;
        t.row_deleted.as_deref().or(t.deleted.as_deref())
    }

    /// The tracked change of formatting that is kept here for `level`.
    pub fn change(&self, level: TableLevel) -> Option<&TableChange> {
        let all = &self.tracked.as_deref()?.changes;
        all.iter().find(|c| c.level == level)
    }

    /// Changes what is tracked on the cell.
    pub(crate) fn track(&mut self, f: impl FnOnce(&mut CellTrack)) {
        let mut t = self.tracked.as_deref().cloned().unwrap_or_default();
        f(&mut t);
        self.tracked = (!t.is_empty()).then(|| Arc::new(t));
    }
}

impl CellTrack {
    /// Whether the cell went in or out by the same hand, so that `kind`,
    /// an insertion or deletion of text in it by `author`, goes with it.
    pub(crate) fn takes_along(&self, kind: ChangeKind, author: &str) -> bool {
        let who = match kind {
            ChangeKind::Inserted => [&self.row_inserted, &self.inserted],
            ChangeKind::Deleted => [&self.row_deleted, &self.deleted],
            _ => return false,
        };
        who.into_iter().flatten().any(|r| r.author == author)
    }
}

impl Row {
    fn tracks(&self) -> impl Iterator<Item = &CellTrack> {
        self.cells.iter().filter_map(|c| c.tracked.as_deref())
    }

    /// Who inserted the row.
    pub fn inserted(&self) -> Option<&Arc<Revision>> {
        self.tracks().find_map(|t| t.row_inserted.as_ref())
    }

    /// The tracked change of the row's own formatting.
    pub fn change(&self) -> Option<&TableChange> {
        self.cells.iter().find_map(|c| c.change(TableLevel::Row))
    }

    /// Who deleted the row. It stays until that is accepted.
    pub fn deleted(&self) -> Option<&Arc<Revision>> {
        self.tracks().find_map(|t| t.row_deleted.as_ref())
    }
}

impl Table {
    /// The tracked change of the table's own formatting.
    pub fn change(&self) -> Option<&TableChange> {
        let mut cells = self.rows.iter().flat_map(|r| &r.cells);
        cells.find_map(|c| c.change(TableLevel::Table))
    }

    pub fn is_tracked(&self) -> bool {
        let mut cells = self.rows.iter().flat_map(|r| &r.cells);
        cells.any(|c| c.tracked.is_some())
    }
}

/// The tracked changes of tables between two positions.
#[derive(Default)]
pub(crate) struct TableChanges {
    /// The changes to list before the text of a paragraph.
    pub before: HashMap<BlockId, Vec<Change>>,
    /// For each paragraph the tracked cells around it: what the people who
    /// inserted or deleted those did to the text goes with the cells.
    pub cells: HashMap<BlockId, Vec<Arc<CellTrack>>>,
}

impl Doc {
    /// The paragraphs in a cell, in tables in it too.
    pub(crate) fn cell_paragraphs(&self, cell: &Cell) -> Vec<BlockId> {
        let mut ids = self.blocks_from(&cell.blocks);
        ids.retain(|b| self.paragraph(*b).is_some());
        ids
    }

    /// The tables that hold any of the paragraphs, outer ones first.
    pub(crate) fn tables_around(&self, segments: &[Segment]) -> Vec<BlockId> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for s in segments {
            let at = out.len();
            let mut block = s.block;
            while let Some(Container::Cell(c)) = self.parent(block)
                && let Some(t) = self.cell_table(c)
                && seen.insert(t)
            {
                out.insert(at, t);
                block = t;
            }
        }
        out
    }

    /// The paragraphs that `segments` cover whole.
    pub(crate) fn whole(&self, segments: &[Segment]) -> HashSet<BlockId> {
        let whole = |s: &&Segment| {
            let len = self.paragraph(s.block).map_or(0, |p| p.text.len());
            s.mark || (s.from == 0 && s.to == len)
        };
        segments.iter().filter(whole).map(|s| s.block).collect()
    }

    pub(crate) fn table_changes(&self, segments: &[Segment]) -> TableChanges {
        let mut out = TableChanges::default();
        let tables = self.tables_around(segments).into_iter();
        let tracked: Vec<&Table> = tables
            .filter_map(|t| self.table(t))
            .filter(|t| t.is_tracked())
            .collect();
        if tracked.is_empty() {
            return out;
        }
        let whole = self.whole(segments);
        let list = |out: &mut TableChanges, ids: &[BlockId], kind, r: &Revision| {
            let (Some(first), Some(last)) = (ids.first(), ids.last()) else {
                return;
            };
            if !ids.iter().all(|b| whole.contains(b)) {
                return;
            }
            out.before.entry(*first).or_default().push(Change {
                kind,
                moved: r.moved,
                start: Pos::new(*first, 0),
                end: Pos::new(*last, self.paragraph(*last).map_or(0, |p| p.text.len())),
                mark: true,
                author: r.author.clone(),
                date: r.date.clone(),
            });
        };
        for t in tracked {
            let cells: Vec<Vec<Vec<BlockId>>> = t
                .rows
                .iter()
                .map(|r| r.cells.iter().map(|c| self.cell_paragraphs(c)).collect())
                .collect();
            let change = |out: &mut TableChanges, c: Option<&TableChange>, ids: &[BlockId]| {
                if let Some(c) = c {
                    list(out, ids, ChangeKind::TableFormatted, &c.revision);
                }
            };
            if let Some(c) = t.change() {
                change(&mut out, Some(c), &cells.concat().concat());
            }
            // Neighbouring rows by one author are one change.
            for (kind, which) in [
                (
                    ChangeKind::RowInserted,
                    Row::inserted as fn(&Row) -> Option<&Arc<Revision>>,
                ),
                (ChangeKind::RowDeleted, Row::deleted),
            ] {
                let mut open: Option<(&Arc<Revision>, Vec<BlockId>)> = None;
                for (row, ids) in t.rows.iter().zip(&cells) {
                    let now = which(row);
                    if let Some((r, all)) = &mut open {
                        if now.is_some_and(|n| n.author == r.author) {
                            all.extend(ids.concat());
                            continue;
                        }
                        list(&mut out, all, kind, r);
                    }
                    open = now.map(|r| (r, ids.concat()));
                }
                if let Some((r, all)) = open {
                    list(&mut out, &all, kind, r);
                }
            }
            for (row, ids) in t.rows.iter().zip(&cells) {
                if let Some(c) = row.change() {
                    change(&mut out, Some(c), &ids.concat());
                }
                for (cell, ids) in row.cells.iter().zip(ids) {
                    let Some(track) = &cell.tracked else {
                        continue;
                    };
                    for b in ids {
                        out.cells.entry(*b).or_default().push(track.clone());
                    }
                    if let Some(r) = &track.inserted {
                        list(&mut out, ids, ChangeKind::CellInserted, r);
                    }
                    if let Some(r) = &track.deleted {
                        list(&mut out, ids, ChangeKind::CellDeleted, r);
                    }
                    change(&mut out, cell.change(TableLevel::Cell), ids);
                }
            }
        }
        out
    }
}
