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
mod recent;
mod schema;
mod settings;

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode};

pub use autosave::{DocId, RecoveryCopy, RecoveryEntry};
pub use chat::{Chat, Message, NewMessage, Role};
pub use error::StoreError;
pub use recent::RecentFile;

/// The schema version this build writes into `PRAGMA user_version`.
pub const SCHEMA_VERSION: i64 = 2;

/// How long a writer waits for another connection to release the lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

type Result<T> = std::result::Result<T, StoreError>;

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
        let conn = Connection::open(path).map_err(map_sqlite)?;
        Store::configure(conn)
    }

    /// Opens a store that lives only in memory. Useful for tests and for a
    /// first run before the real file is available.
    pub fn in_memory() -> Result<Store> {
        let conn = Connection::open_in_memory().map_err(map_sqlite)?;
        Store::configure(conn)
    }

    fn configure(mut conn: Connection) -> Result<Store> {
        conn.busy_timeout(BUSY_TIMEOUT).map_err(map_sqlite)?;

        // Read the version first: a file we cannot read, or one from a newer
        // build, must be rejected before anything writes to it.
        let found = read_schema_version(&conn)?;
        if found > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema {
                found,
                supported: SCHEMA_VERSION,
            });
        }

        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(map_sqlite)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(map_sqlite)?;

        schema::migrate(&mut conn, found)?;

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
