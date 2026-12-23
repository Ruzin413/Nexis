//! Application data in one SQLite file. See Plan.md.
//!
//! The store holds chat history, settings, the recent-file list and crash
//! recovery copies. Documents themselves stay ordinary .docx, .xlsx and .pdf
//! files on disk and are never copied in here; only recovery copies of unsaved
//! edits land in the database.
//!
//! API keys must never be stored here. They belong in the operating system's
//! credential store, and [`Store::set_setting`] refuses keys that look like
//! they hold one.
//!
//! Times are Unix milliseconds handed in by the caller, so tests are
//! deterministic and nothing in this crate reads the clock.

mod autosave;
mod chat;
mod error;
mod paths;
mod recent;
mod schema;
mod settings;
mod versions;

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode};

pub use autosave::{DocId, RecoveryCopy, RecoveryEntry};
pub use chat::{Chat, Message, NewMessage, Role};
pub use error::StoreError;
pub use recent::RecentFile;
pub use versions::Version;

/// The schema version this build writes into `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 4;

/// How long a writer waits for another connection to release the lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

type Result<T> = std::result::Result<T, StoreError>;

/// A moment on this PC's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTime {
    /// Such as `2026-12-23`.
    pub date: String,
    /// Such as `05:45`.
    pub time: String,
}

/// The local time at `unix_ms`. SQLite knows the time zone, which Rust's
/// standard library does not.
pub fn local_time(unix_ms: i64) -> Option<LocalTime> {
    let read = |row: &rusqlite::Row| {
        Ok(LocalTime {
            date: row.get(0)?,
            time: row.get(1)?,
        })
    };
    Connection::open_in_memory()
        .and_then(|conn| {
            conn.query_row(
                "SELECT date(?1, 'unixepoch', 'localtime'), strftime('%H:%M', ?1, 'unixepoch', 'localtime')",
                [unix_ms.div_euclid(1000)],
                read,
            )
        })
        .ok()
}

/// The app's data file. One connection, configured for the settings below.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens the store at `path`, creating it if it does not exist yet.
    ///
    /// A file written by a newer version of the app is refused and left
    /// untouched. A file that is not a SQLite database is refused as
    /// [`StoreError::Corrupt`] and is also left untouched.
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        let path = path.as_ref();
        let conn = Connection::open(path).map_err(map_sqlite)?;
        let new = read_schema_version(&conn)? == 0;
        let store = Store::configure(conn, true)?;
        if new {
            // See `configure`: nobody waits for the disk here.
            let path = path.to_owned();
            std::thread::spawn(move || {
                let file = std::fs::File::options().write(true).open(path);
                file.and_then(|f| f.sync_all())
            });
        }
        Ok(store)
    }

    /// Opens a second connection to a file this process has just opened with
    /// [`Store::open`], without reading every page for damage again.
    pub fn open_again(path: impl AsRef<Path>) -> Result<Store> {
        let conn = Connection::open(path).map_err(map_sqlite)?;
        Store::configure(conn, false)
    }

    /// Opens a store that lives only in memory. Useful for tests and for a
    /// first run before the real file is available.
    pub fn in_memory() -> Result<Store> {
        let conn = Connection::open_in_memory().map_err(map_sqlite)?;
        Store::configure(conn, false)
    }

    fn configure(mut conn: Connection, check: bool) -> Result<Store> {
        conn.busy_timeout(BUSY_TIMEOUT).map_err(map_sqlite)?;

        // Everything up to the migration only reads: a file we cannot read,
        // one from a newer build or one with damaged pages must be refused
        // before anything writes to it.
        let version = read_schema_version(&conn)?;
        check_schema_version(version)?;
        if check {
            check_integrity(&conn)?;
        }

        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(map_sqlite)?;
        // A busy disk can take seconds to confirm a write, and the window
        // waits for a new file at the very first start. There is nothing in
        // it yet that could be lost.
        // Afterwards the write-ahead log keeps the file sound even when the
        // power fails; only the last moments before it can be missing. The
        // app itself ending badly loses nothing.
        let sync = if version == 0 { "OFF" } else { "NORMAL" };
        conn.pragma_update(None, "synchronous", sync)
            .map_err(map_sqlite)?;
        use_write_ahead_log(&conn)?;
        schema::migrate(&mut conn)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(map_sqlite)?;

        Ok(Store { conn })
    }

    /// The schema version recorded in the file.
    pub fn schema_version(&self) -> Result<i64> {
        read_schema_version(&self.conn)
    }
}

fn read_schema_version(conn: &Connection) -> Result<i64> {
    conn.pragma_query_one::<i64>(None, "user_version")
        .map_err(map_sqlite)
}

pub(crate) fn check_schema_version(found: i64) -> Result<()> {
    if found > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    if found < 0 {
        return Err(StoreError::Corrupt(format!("schema version {found}")));
    }
    Ok(())
}

/// Switches the file to write-ahead logging. SQLite does not wait for the
/// busy timeout here, so when another connection is opening the same new file
/// at this moment the switch is retried until [`BUSY_TIMEOUT`] runs out.
fn use_write_ahead_log(conn: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Ok(()) => return Ok(()),
            Err(rusqlite::Error::SqliteFailure(inner, _))
                if inner.code == ErrorCode::DatabaseBusy && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(map_sqlite(error)),
        }
    }
}

/// Reads every page once. A damaged file fails here instead of half way
/// through some later query.
fn check_integrity(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("PRAGMA quick_check").map_err(map_sqlite)?;
    let problems = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(map_sqlite)?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(map_sqlite)?;
    if problems.len() == 1 && problems[0] == "ok" {
        return Ok(());
    }
    Err(StoreError::Corrupt(problems.join("; ")))
}

/// Keeps the detail of a SQLite error, but reports a damaged file as damage
/// rather than as a generic database error.
pub(crate) fn map_sqlite(error: rusqlite::Error) -> StoreError {
    if let rusqlite::Error::SqliteFailure(inner, _) = &error
        && matches!(
            inner.code,
            ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt
        )
    {
        return StoreError::Corrupt(error.to_string());
    }
    StoreError::Sqlite(error)
}

/// Reads one column of a row, keeping the crate's error type.
pub(crate) fn column<T: rusqlite::types::FromSql>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> Result<T> {
    row.get(index).map_err(map_sqlite)
}
