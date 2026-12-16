//! Settings: JSON values by key, with secrets kept out.

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::{Result, Store, StoreError, map_sqlite};

/// Names that mark a key as holding a secret.
const SECRET_MARKERS: [&str; 5] = ["api_key", "apikey", "token", "secret", "password"];

impl Store {
    /// Stores a JSON value under `key`, replacing any earlier value.
    ///
    /// Keys that look like they hold a secret are refused: the API key and
    /// anything like it belongs in the operating system's credential store,
    /// not in this file.
    pub fn set_setting(&mut self, key: &str, value: &Value) -> Result<()> {
        refuse_secret_key(key)?;
        let text = serde_json::to_string(value)?;
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, text],
            )
            .map_err(map_sqlite)?;
        Ok(())
    }

    /// The JSON value stored under `key`, if any.
    pub fn get_setting(&self, key: &str) -> Result<Option<Value>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite)?;
        match text {
            Some(text) => Ok(Some(serde_json::from_str(&text)?)),
            None => Ok(None),
        }
    }

    /// Removes a setting. Returns whether it existed.
    pub fn remove_setting(&mut self, key: &str) -> Result<bool> {
        let removed = self
            .conn
            .execute("DELETE FROM settings WHERE key = ?1", params![key])
            .map_err(map_sqlite)?;
        Ok(removed > 0)
    }
}

/// `max_tokens` is the token budget of a request, which is an ordinary
/// setting. Everything else that mentions a token does is a secret.
fn refuse_secret_key(key: &str) -> Result<()> {
    let scanned = key.to_lowercase().replace("max_tokens", "");
    if SECRET_MARKERS.iter().any(|marker| scanned.contains(marker)) {
        return Err(StoreError::SecretKey(key.to_owned()));
    }
    Ok(())
}
