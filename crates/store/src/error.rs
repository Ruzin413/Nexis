use thiserror::Error;

/// Everything that can go wrong in the store.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// The file is not a SQLite database, or its contents are damaged.
    #[error("the store file is not a readable SQLite database: {0}")]
    Corrupt(String),

    /// The file was written by a newer build. It is left as it is.
    #[error(
        "the store was written by a newer version of the app (schema {found}, \
         this build reads up to {supported}); update the app to open it"
    )]
    NewerSchema { found: i64, supported: i64 },

    /// The key looks like it belongs in the credential store.
    #[error(
        "the setting {0:?} looks like it holds a secret; API keys belong in the \
         operating system's credential store"
    )]
    SecretKey(String),

    #[error("chat {0} does not exist")]
    NoSuchChat(i64),

    #[error("unknown message role {0:?} in the store")]
    UnknownRole(String),

    /// A row holds a value this build has no meaning for.
    #[error("the store holds a row this build cannot read: {0}")]
    UnexpectedRow(String),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}
