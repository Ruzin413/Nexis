//! OpenRouter API key stored in the operating system credential store.

use std::fmt;

use crate::error::Error;

pub const KEYRING_SERVICE: &str = "ai-assisted-office-editor";
pub const KEYRING_USER: &str = "openrouter-api-key";

/// An OpenRouter API key. Its `Debug` output never shows the key.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into().trim().to_owned())
    }

    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Read the saved key. `Ok(None)` means no key has been saved yet.
    pub fn load() -> Result<Option<Self>, Error> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| Error::KeyStore {
                message: "could not open the system credential store to read the key.".to_owned(),
            })?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(Self::new(secret)).filter(|key| !key.is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(Error::KeyStore {
                message: "could not read the key from the system credential store.".to_owned(),
            }),
        }
    }

    /// Save the key in the operating system credential store.
    pub fn store(&self) -> Result<(), Error> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| Error::KeyStore {
                message: "could not open the system credential store to save the key.".to_owned(),
            })?;
        entry.set_password(&self.0).map_err(|_| Error::KeyStore {
            message: "could not save the key in the system credential store.".to_owned(),
        })
    }

    /// Delete the saved key, if there is one.
    pub fn delete() -> Result<(), Error> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| Error::KeyStore {
                message: "could not open the system credential store to delete the key.".to_owned(),
            })?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(Error::KeyStore {
                message: "could not delete the key from the system credential store.".to_owned(),
            }),
        }
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ApiKey").field(&"<redacted>").finish()
    }
}
