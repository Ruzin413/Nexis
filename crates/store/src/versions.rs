//! Earlier versions of files: what was in a file each time it was saved.

use rusqlite::{OptionalExtension, params};

use crate::paths::path_key;
use crate::{Result, Store, column, map_sqlite};

/// How many versions of one file are kept.
pub const KEPT: u32 = 30;
/// Saves closer together than this are one version, in milliseconds.
pub const APART: i64 = 10 * 60 * 1000;
/// What all versions together may take, in bytes. The oldest go first.
pub const ROOM: u64 = 400 << 20;

/// A version without its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: i64,
    pub saved_at: i64,
    /// Size of the file in bytes.
    pub size: u64,
}

impl Store {
    /// Keeps what a file holds since `saved_at`. The same content again is
    /// not kept twice, and of several saves within [`APART`] only the first
    /// and the last are.
    pub fn keep_version(&mut self, path: &str, bytes: &[u8], saved_at: i64) -> Result<()> {
        self.keep_version_within(path, bytes, saved_at, ROOM)
    }

    fn keep_version_within(
        &mut self,
        path: &str,
        bytes: &[u8],
        saved_at: i64,
        room: u64,
    ) -> Result<()> {
        if bytes.len() as u64 > room / 4 {
            return Ok(());
        }
        let key = path_key(path);
        let tx = self.conn.transaction().map_err(map_sqlite)?;
        let same: Option<bool> = tx
            .query_row(
                "SELECT bytes = ?2 FROM versions WHERE path_key = ?1 \
                 ORDER BY saved_at DESC, id DESC LIMIT 1",
                params![key, bytes],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite)?;
        if same == Some(true) {
            return Ok(());
        }
        let last: Vec<(i64, i64)> = {
            let mut read = tx
                .prepare(
                    "SELECT id, saved_at FROM versions WHERE path_key = ?1 \
                     ORDER BY saved_at DESC, id DESC LIMIT 2",
                )
                .map_err(map_sqlite)?;
            read.query_map(params![key], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(map_sqlite)?
                .collect::<rusqlite::Result<_>>()
                .map_err(map_sqlite)?
        };
        // The first of a busy time stays: it is what was there before.
        if let [(id, newest), (_, before)] = last[..]
            && saved_at - newest < APART
            && newest - before < APART
        {
            tx.execute("DELETE FROM versions WHERE id = ?1", params![id])
                .map_err(map_sqlite)?;
        }
        tx.execute(
            "INSERT INTO versions (path_key, saved_at, size, bytes) VALUES (?1, ?2, ?3, ?4)",
            params![key, saved_at, bytes.len() as i64, bytes],
        )
        .map_err(map_sqlite)?;
        tx.execute(
            "DELETE FROM versions WHERE path_key = ?1 AND id NOT IN \
             (SELECT id FROM versions WHERE path_key = ?1 \
              ORDER BY saved_at DESC, id DESC LIMIT ?2)",
            params![key, KEPT],
        )
        .map_err(map_sqlite)?;
        // Of all files: from the newest on, as many as there is room for.
        tx.execute(
            "DELETE FROM versions WHERE id IN (SELECT id FROM \
             (SELECT id, SUM(size) OVER (ORDER BY saved_at DESC, id DESC) AS taken \
              FROM versions) WHERE taken > ?1)",
            params![room as i64],
        )
        .map_err(map_sqlite)?;
        tx.commit().map_err(map_sqlite)
    }

    /// The versions of a file, the newest first.
    pub fn versions(&self, path: &str) -> Result<Vec<Version>> {
        let mut read = self
            .conn
            .prepare(
                "SELECT id, saved_at, size FROM versions WHERE path_key = ?1 \
                 ORDER BY saved_at DESC, id DESC",
            )
            .map_err(map_sqlite)?;
        let mut rows = read.query(params![path_key(path)]).map_err(map_sqlite)?;
        let mut versions = Vec::new();
        while let Some(row) = rows.next().map_err(map_sqlite)? {
            let size: i64 = column(row, 2)?;
            versions.push(Version {
                id: column(row, 0)?,
                saved_at: column(row, 1)?,
                size: size.max(0) as u64,
            });
        }
        Ok(versions)
    }

    /// The content of a version.
    pub fn version_bytes(&self, id: i64) -> Result<Option<Vec<u8>>> {
        self.conn
            .query_row(
                "SELECT bytes FROM versions WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite)
    }

    /// Forgets the versions of a file. Returns how many there were.
    pub fn delete_versions(&mut self, path: &str) -> Result<usize> {
        self.conn
            .execute(
                "DELETE FROM versions WHERE path_key = ?1",
                params![path_key(path)],
            )
            .map_err(map_sqlite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn times(store: &Store, path: &str) -> Vec<i64> {
        let all = store.versions(path).unwrap();
        all.iter().map(|v| v.saved_at / MIN).collect()
    }

    // Only Windows takes names that differ in case for one file.
    #[cfg(windows)]
    #[test]
    fn versions_come_back_as_they_were_whatever_the_case_of_the_path() {
        let mut s = Store::in_memory().unwrap();
        s.keep_version("C:\\Ä.docx", b"one", 0).unwrap();
        s.keep_version("c:\\ä.DOCX", b"two!", 20 * MIN).unwrap();
        s.keep_version("C:\\Ä.docx", b"two!", 40 * MIN).unwrap();
        let all = s.versions("C:\\ä.docx").unwrap();
        assert_eq!(times(&s, "C:\\ä.docx"), [20, 0], "the same is kept once");
        assert_eq!((all[0].size, all[1].size), (4, 3));
        assert_eq!(s.version_bytes(all[1].id).unwrap().unwrap(), b"one");
        assert_eq!(s.version_bytes(99).unwrap(), None);
        assert_eq!(times(&s, "C:\\b.docx"), [0; 0]);
        assert_eq!(s.delete_versions("C:\\ä.docx").unwrap(), 2);
        assert_eq!(times(&s, "C:\\ä.docx"), [0; 0]);
    }

    #[test]
    fn many_saves_in_a_short_time_leave_the_first_and_the_last() {
        let mut s = Store::in_memory().unwrap();
        for i in 0..8 {
            s.keep_version("a", &[i as u8], i * 2 * MIN).unwrap();
        }
        // 0, then the last before ten minutes had gone by, then the newest.
        let kept = times(&s, "a");
        assert_eq!(kept.first(), Some(&14));
        assert_eq!(kept.last(), Some(&0));
        assert!(kept.len() <= 3, "{kept:?}");
    }

    #[test]
    fn the_oldest_make_room() {
        let mut s = Store::in_memory().unwrap();
        for i in 0..i64::from(KEPT) + 5 {
            s.keep_version("a", &i.to_le_bytes(), i * 20 * MIN).unwrap();
        }
        assert_eq!(times(&s, "a").len(), KEPT as usize);
        assert_eq!(times(&s, "a").last(), Some(&100));
        let mut s = Store::in_memory().unwrap();
        for i in 0..6u8 {
            let path = if i % 2 == 0 { "a" } else { "b" };
            s.keep_version_within(path, &[i; 25], i64::from(i) * 20 * MIN, 100)
                .unwrap();
        }
        assert_eq!(
            (times(&s, "a"), times(&s, "b")),
            (vec![80, 40], vec![100, 60])
        );
        s.keep_version_within("a", &[9; 26], 999 * MIN, 100)
            .unwrap();
        assert_eq!(
            times(&s, "a"),
            [80, 40],
            "one that is too large is not kept"
        );
    }
}
