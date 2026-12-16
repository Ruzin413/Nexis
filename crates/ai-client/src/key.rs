//! API keys, kept in the operating system's credential store.

use std::fmt;

use crate::error::Error;

pub const KEYRING_SERVICE: &str = "Nexis";
/// The account OpenRouter's key has always been saved under. It is still
/// OpenRouter's account: see [`crate::Provider::key_account`].
pub const KEYRING_USER: &str = "openrouter-api-key";

/// An API key. Its `Debug` output never shows the key.
///
/// A key read for a service is bound to that service's host, and
/// [`crate::run`] and [`crate::list_models`] refuse to send it anywhere else.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey {
    secret: String,
    host: Option<String>,
}

impl ApiKey {
    /// A key not bound to a host.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            secret: key.into().trim().to_owned(),
            host: None,
        }
    }

    /// A key that may only be sent to `host`.
    pub fn for_host(key: impl Into<String>, host: &str) -> Self {
        Self {
            host: Some(host.trim().to_ascii_lowercase()),
            ..Self::new(key)
        }
    }

    pub fn expose_secret(&self) -> &str {
        &self.secret
    }

    pub fn is_empty(&self) -> bool {
        self.secret.is_empty()
    }

    /// The host this key may be sent to, if it is bound to one.
    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// Read the key saved under `account`, bound to `host`. `Ok(None)`
    /// means none has been saved.
    pub fn load(account: &str, host: &str) -> Result<Option<Self>, Error> {
        let entry = entry(account, "read")?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(Self::for_host(secret, host)).filter(|key| !key.is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(Error::KeyStore {
                message: "could not read the key from the system credential store.".to_owned(),
            }),
        }
    }

    /// Save the key under `account`.
    pub fn store(&self, account: &str) -> Result<(), Error> {
        entry(account, "save")?
            .set_password(&self.secret)
            .map_err(|_| Error::KeyStore {
                message: "could not save the key in the system credential store.".to_owned(),
            })
    }

    /// Delete the key saved under `account`, if there is one.
    pub fn delete(account: &str) -> Result<(), Error> {
        match entry(account, "delete")?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(Error::KeyStore {
                message: "could not delete the key from the system credential store.".to_owned(),
            }),
        }
    }
}

fn entry(account: &str, action: &str) -> Result<keyring::Entry, Error> {
    keyring::Entry::new(KEYRING_SERVICE, account).map_err(|_| Error::KeyStore {
        message: format!("could not open the system credential store to {action} the key."),
    })
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiKey")
            .field("secret", &"<redacted>")
            .field("host", &self.host)
            .finish()
    }
}
