//! Crash recovery copies of open documents.
//!
//! One copy per document: saving again replaces it. A document is identified
//! either by its path (for a file that has been saved at least once) or by a
//! caller-chosen id (for a document that has never been saved).

use rusqlite::{Row, params};

use crate::paths::path_key;
use crate::{Result, Store, StoreError, column, map_sqlite};

/// Identifies the document a recovery copy belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DocId {
    /// A document saved at this path.
    Path(String),
    /// A document that has never been saved, under the caller's id.
    Unsaved(String),
}

impl DocId {
    pub fn path(path: impl Into<String>) -> DocId {
        DocId::Path(path.into())
    }

    pub fn unsaved(id: impl Into<String>) -> DocId {
        DocId::Unsaved(id.into())
    }

    fn kind(&self) -> i64 {
        match self {
            DocId::Path(_) => 0,
            DocId::Unsaved(_) => 1,
        }
    }

    /// The row key. Windows paths that differ only in case are one file, so a
    /// path key is case-folded; an unsaved id is kept exactly.
    fn key(&self) -> String {
        match self {
            DocId::Path(path) => path_key(path),
            DocId::Unsaved(id) => id.clone(),
        }
    }

    fn label(&self) -> &str {
        match self {
            DocId::Path(path) => path,
            DocId::Unsaved(id) => id,
        }
    }

    fn from_row(kind: i64, label: String) -> Result<DocId> {
        match kind {
            0 => Ok(DocId::Path(label)),
            1 => Ok(DocId::Unsaved(label)),
            other => Err(StoreError::UnexpectedRow(format!(
                "recovery copy with document kind {other}"
            ))),
        }
    }
}

/// A recovery copy read back from the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCopy {
    pub doc: DocId,
    pub bytes: Vec<u8>,
    pub saved_at: i64,
    /// The modification time of the original file when the copy was taken.
    pub file_modified_at: Option<i64>,
}

/// A recovery copy without its bytes, as listed in a recovery dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryEntry {
    pub doc: DocId,
    pub saved_at: i64,
    pub file_modified_at: Option<i64>,
    /// Size of the copy in bytes.
    pub size: u64,
}

impl Store {
    /// Stores the recovery copy of a document, replacing any earlier one.
    pub fn save_recovery(
        &mut self,
        doc: &DocId,
        bytes: &[u8],
        saved_at: i64,
        file_modified_at: Option<i64>,
    ) -> Result<()> {
        let tx = self.conn.transaction().map_err(map_sqlite)?;
        tx.execute(
            "INSERT INTO autosave (doc_kind, doc_key, doc_label, bytes, saved_at, file_modified_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(doc_kind, doc_key) DO UPDATE SET \
                doc_label = excluded.doc_label, \
                bytes = excluded.bytes, \
                saved_at = excluded.saved_at, \
                file_modified_at = excluded.file_modified_at",
            params![
                doc.kind(),
                doc.key(),
                doc.label(),
                bytes,
                saved_at,
                file_modified_at
            ],
        )
        .map_err(map_sqlite)?;
        tx.commit().map_err(map_sqlite)?;
        Ok(())
    }

    /// The recovery copy of a document, if there is one.
    pub fn load_recovery(&self, doc: &DocId) -> Result<Option<RecoveryCopy>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_kind, doc_label, bytes, saved_at, file_modified_at FROM autosave \
                 WHERE doc_kind = ?1 AND doc_key = ?2",
            )
            .map_err(map_sqlite)?;
        let mut rows = stmt
            .query(params![doc.kind(), doc.key()])
            .map_err(map_sqlite)?;
        match rows.next().map_err(map_sqlite)? {
            Some(row) => Ok(Some(RecoveryCopy {
                doc: doc_from_row(row)?,
                bytes: column(row, 2)?,
                saved_at: column(row, 3)?,
                file_modified_at: column(row, 4)?,
            })),
            None => Ok(None),
        }
    }

    /// Every recovery copy, newest first, without their bytes.
    pub fn list_recoveries(&self) -> Result<Vec<RecoveryEntry>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT doc_kind, doc_label, LENGTH(bytes), saved_at, file_modified_at \
                 FROM autosave ORDER BY saved_at DESC, doc_kind, doc_label",
            )
            .map_err(map_sqlite)?;
        let mut rows = stmt.query([]).map_err(map_sqlite)?;

        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(map_sqlite)? {
            entries.push(RecoveryEntry {
                doc: doc_from_row(row)?,
                saved_at: column(row, 3)?,
                file_modified_at: column(row, 4)?,
                size: byte_len(row, 2)?,
            });
        }
        Ok(entries)
    }

    /// Deletes the recovery copy of a document. Returns whether there was one.
    pub fn delete_recovery(&mut self, doc: &DocId) -> Result<bool> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM autosave WHERE doc_kind = ?1 AND doc_key = ?2",
                params![doc.kind(), doc.key()],
            )
            .map_err(map_sqlite)?;
        Ok(removed > 0)
    }
}

fn doc_from_row(row: &Row<'_>) -> Result<DocId> {
    let kind: i64 = column(row, 0)?;
    let label: String = column(row, 1)?;
    DocId::from_row(kind, label)
}

fn byte_len(row: &Row<'_>, index: usize) -> Result<u64> {
    let len: i64 = column(row, index)?;
    u64::try_from(len)
        .map_err(|_| StoreError::UnexpectedRow(format!("recovery copy of {len} bytes")))
}
