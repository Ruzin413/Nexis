//! Schema and migrations.
//!
//! Every migration is one entry in [`MIGRATIONS`], in order, and each one runs
//! inside a transaction that also records the new `PRAGMA user_version`, so a
//! failure leaves the file exactly as it was.

use std::collections::HashSet;

use rusqlite::{Connection, TransactionBehavior, params};

use crate::paths::path_key;
use crate::{
    Result, SCHEMA_VERSION, StoreError, check_schema_version, map_sqlite, read_schema_version,
};

/// Version 1: chats, messages, settings, recent files and recovery copies.
const V1: &str = "
CREATE TABLE chats (
    id            INTEGER PRIMARY KEY,
    title         TEXT    NOT NULL,
    document_path TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE messages (
    id                INTEGER PRIMARY KEY,
    chat_id           INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    role              TEXT    NOT NULL,
    content           TEXT    NOT NULL,
    tool_calls        TEXT,
    tool_call_id      TEXT,
    model             TEXT,
    prompt_tokens     INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE recent_files (
    path      TEXT PRIMARY KEY COLLATE NOCASE,
    opened_at INTEGER NOT NULL,
    pinned    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE autosave (
    doc_kind         INTEGER NOT NULL,
    doc_key          TEXT    NOT NULL,
    doc_label        TEXT    NOT NULL,
    bytes            BLOB    NOT NULL,
    saved_at         INTEGER NOT NULL,
    file_modified_at INTEGER,
    PRIMARY KEY (doc_kind, doc_key)
);
";

/// Version 2: what each message cost, and an index for reading a chat.
const V2: &str = "
ALTER TABLE messages ADD COLUMN cost REAL NOT NULL DEFAULT 0;
CREATE INDEX messages_by_chat ON messages (chat_id, id);
";

/// Version 3: recent files and recovery copies keyed the way Windows compares
/// paths. `COLLATE NOCASE` only folds ASCII, so `Ä.docx` and `ä.docx` were two
/// files.
fn v3(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE recent_files_v3 (
             path_key  TEXT    PRIMARY KEY,
             path      TEXT    NOT NULL,
             opened_at INTEGER NOT NULL,
             pinned    INTEGER NOT NULL DEFAULT 0
         );",
    )
    .map_err(map_sqlite)?;
    {
        let mut read = conn
            .prepare("SELECT path, opened_at, pinned FROM recent_files ORDER BY opened_at, rowid")
            .map_err(map_sqlite)?;
        let rows = read
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(map_sqlite)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_sqlite)?;
        // Oldest first, so of two spellings of one file the newer one wins.
        let mut write = conn
            .prepare(
                "INSERT INTO recent_files_v3 (path_key, path, opened_at, pinned) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(path_key) DO UPDATE SET path = excluded.path, \
                    opened_at = MAX(opened_at, excluded.opened_at), \
                    pinned = MAX(pinned, excluded.pinned)",
            )
            .map_err(map_sqlite)?;
        for (path, opened_at, pinned) in rows {
            write
                .execute(params![path_key(&path), path, opened_at, pinned])
                .map_err(map_sqlite)?;
        }
    }
    conn.execute_batch(
        "DROP TABLE recent_files;
         ALTER TABLE recent_files_v3 RENAME TO recent_files;",
    )
    .map_err(map_sqlite)?;

    // Park every path key on a value no path can have, then give each copy
    // its new key, newest first; an older copy of the same file is dropped.
    conn.execute(
        "UPDATE autosave SET doc_key = char(0) || rowid WHERE doc_kind = 0",
        [],
    )
    .map_err(map_sqlite)?;
    let copies = {
        let mut read = conn
            .prepare(
                "SELECT rowid, doc_label FROM autosave WHERE doc_kind = 0 \
                 ORDER BY saved_at DESC, rowid DESC",
            )
            .map_err(map_sqlite)?;
        read.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(map_sqlite)?
    };
    let mut taken = HashSet::new();
    for (rowid, label) in copies {
        let key = path_key(&label);
        if taken.insert(key.clone()) {
            conn.execute(
                "UPDATE autosave SET doc_key = ?2 WHERE rowid = ?1",
                params![rowid, key],
            )
        } else {
            conn.execute("DELETE FROM autosave WHERE rowid = ?1", params![rowid])
        }
        .map_err(map_sqlite)?;
    }
    Ok(())
}

/// Version 4: earlier versions of files.
const V4: &str = "
CREATE TABLE versions (
    id       INTEGER PRIMARY KEY,
    path_key TEXT    NOT NULL,
    saved_at INTEGER NOT NULL,
    size     INTEGER NOT NULL,
    bytes    BLOB    NOT NULL
);
CREATE INDEX versions_by_file ON versions (path_key, saved_at);
";

enum Step {
    Sql(&'static str),
    Code(fn(&Connection) -> Result<()>),
}

const MIGRATIONS: [Step; SCHEMA_VERSION as usize] =
    [Step::Sql(V1), Step::Sql(V2), Step::Code(v3), Step::Sql(V4)];

/// Brings the file up to [`SCHEMA_VERSION`], one version per transaction.
///
/// Each transaction takes the write lock before it reads the version, so two
/// processes opening the same new file cannot both run a migration.
///
/// A file already at that version is only read: waiting for the write lock
/// here would hold up the app's start while another Nexis writes a big copy.
pub(crate) fn migrate(conn: &mut Connection) -> Result<()> {
    if read_schema_version(conn)? == SCHEMA_VERSION {
        return Ok(());
    }
    loop {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite)?;
        let found: i64 = tx
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(map_sqlite)?;
        check_schema_version(found)?;
        let Ok(index) = usize::try_from(found) else {
            return Err(StoreError::Corrupt(format!("schema version {found}")));
        };
        let Some(step) = MIGRATIONS.get(index) else {
            return Ok(());
        };
        match step {
            Step::Sql(sql) => tx.execute_batch(sql).map_err(map_sqlite)?,
            Step::Code(run) => run(&tx)?,
        }
        tx.pragma_update(None, "user_version", found + 1)
            .map_err(map_sqlite)?;
        tx.commit().map_err(map_sqlite)?;
    }
}
