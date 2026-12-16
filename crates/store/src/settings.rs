//! Settings: JSON values by key, with secrets kept out.

use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::{Result, Store, StoreError, map_sqlite};

/// Names that mark a key as holding a secret, compared after the key is
/// lower-cased and stripped of everything but letters and digits, so that
/// `api_key`, `Api-Key` and `apiKey` all match.
const SECRET_MARKERS: [&str; 7] = [
    "apikey",
    "accesskey",
    "privatekey",
    "token",
    "secret",
    "password",
    "passwd",
];

impl Store {
    /// Stores a JSON value under `key`, replacing any earlier value.
    ///
    /// Keys that look like they hold a secret are refused: the API key and
    /// anything like it belongs in the operating system's credential store,
    /// not in this file.
    pub fn set_setting(&mut self, key: &str, value: &Value) -> Result<()> {
        refuse_secret_key(key)?;
        refuse_secret_keys_inside(key, value)?;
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
/// setting. Everything else that mentions a token is a secret.
fn refuse_secret_key(key: &str) -> Result<()> {
    let scanned: String = key
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let scanned = scanned.replace("maxtokens", "");
    if SECRET_MARKERS.iter().any(|marker| scanned.contains(marker)) {
        return Err(StoreError::SecretKey(key.to_owned()));
    }
    Ok(())
}

/// A secret can hide one level down too: `{"provider": {"api_key": ...}}`.
fn refuse_secret_keys_inside(path: &str, value: &Value) -> Result<()> {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let inner_path = format!("{path}.{key}");
                refuse_secret_key(key).map_err(|_| StoreError::SecretKey(inner_path.clone()))?;
                refuse_secret_keys_inside(&inner_path, inner)?;
            }
        }
        Value::Array(items) => {
            for (index, inner) in items.iter().enumerate() {
                refuse_secret_keys_inside(&format!("{path}[{index}]"), inner)?;
            }
        }
        _ => {}
    }
    Ok(())
}
