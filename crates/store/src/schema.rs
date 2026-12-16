//! Schema and migrations.
//!
//! Every migration is one entry in [`MIGRATIONS`], in order, and each one runs
//! inside a transaction that also records the new `PRAGMA user_version`, so a
//! failure leaves the file exactly as it was.

use rusqlite::Connection;

use crate::{Result, SCHEMA_VERSION, map_sqlite};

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

const MIGRATIONS: [&str; SCHEMA_VERSION as usize] = [V1, V2];

pub(crate) fn migrate(conn: &mut Connection, from: i64) -> Result<()> {
    let start = usize::try_from(from).unwrap_or(0).min(MIGRATIONS.len());

    for (index, sql) in MIGRATIONS.iter().enumerate().skip(start) {
        let version = index as i64 + 1;
        let tx = conn.transaction().map_err(map_sqlite)?;
        tx.execute_batch(sql).map_err(map_sqlite)?;
        tx.pragma_update(None, "user_version", version)
            .map_err(map_sqlite)?;
        tx.commit().map_err(map_sqlite)?;
    }

    Ok(())
}
