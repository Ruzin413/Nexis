//! The list of recently opened files.

use rusqlite::params;

use crate::paths::path_key;
use crate::{Result, Store, map_sqlite};

/// One file in the recent list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub path: String,
    pub opened_at: i64,
    pub pinned: bool,
}

impl Store {
    /// Records that `path` was opened at `opened_at`.
    ///
    /// Windows compares file names without regard to case, so a path that
    /// differs only in case from an entry already in the list updates that
    /// entry instead of adding a second one.
    pub fn touch_recent_file(&mut self, path: &str, opened_at: i64) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO recent_files (path_key, path, opened_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(path_key) DO UPDATE SET opened_at = excluded.opened_at",
                params![path_key(path), path, opened_at],
            )
            .map_err(map_sqlite)?;
        Ok(())
    }

    /// The recent list: pinned files first, then the most recently opened.
    pub fn list_recent_files(&self, limit: u32) -> Result<Vec<RecentFile>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path, opened_at, pinned FROM recent_files \
                 ORDER BY pinned DESC, opened_at DESC LIMIT ?1",
            )
            .map_err(map_sqlite)?;
        let files = stmt
            .query_map(params![limit], |row| {
                Ok(RecentFile {
                    path: row.get(0)?,
                    opened_at: row.get(1)?,
                    pinned: row.get::<_, i64>(2)? != 0,
                })
            })
            .map_err(map_sqlite)?
            .collect::<rusqlite::Result<Vec<RecentFile>>>()
            .map_err(map_sqlite)?;
        Ok(files)
    }

    /// Pins or unpins a file. Returns whether the file was in the list.
    pub fn set_recent_file_pinned(&mut self, path: &str, pinned: bool) -> Result<bool> {
        let changed = self
            .conn
            .execute(
                "UPDATE recent_files SET pinned = ?2 WHERE path_key = ?1",
                params![path_key(path), i64::from(pinned)],
            )
            .map_err(map_sqlite)?;
        Ok(changed > 0)
    }

    /// Removes a file from the list. Returns whether it was there.
    pub fn remove_recent_file(&mut self, path: &str) -> Result<bool> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM recent_files WHERE path_key = ?1",
                params![path_key(path)],
            )
            .map_err(map_sqlite)?;
        Ok(removed > 0)
    }
}
