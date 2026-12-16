//! Where the API key is kept. The app uses the operating system's credential
//! store; tests and the fake-server mode keep it in memory, so they never
//! touch the real one.

use std::cell::RefCell;

use ed_ai_client::ApiKey;

pub trait KeyStore {
    /// `Ok(None)` when no key is saved. Errors are plain words without the key.
    fn load(&self) -> Result<Option<ApiKey>, String>;
    fn save(&self, key: &ApiKey) -> Result<(), String>;
    fn remove(&self) -> Result<(), String>;
}

/// The Windows Credential Manager, through [`ApiKey`].
pub struct SystemKeys;

impl KeyStore for SystemKeys {
    fn load(&self) -> Result<Option<ApiKey>, String> {
        ApiKey::load().map_err(|e| e.to_string())
    }

    fn save(&self, key: &ApiKey) -> Result<(), String> {
        key.store().map_err(|e| e.to_string())
    }

    fn remove(&self) -> Result<(), String> {
        ApiKey::delete().map_err(|e| e.to_string())
    }
}

/// A key held only while the program runs.
#[derive(Default)]
pub struct MemoryKeys(RefCell<Option<ApiKey>>);

impl MemoryKeys {
    pub fn with(key: ApiKey) -> Self {
        Self(RefCell::new(Some(key)))
    }
}

impl KeyStore for MemoryKeys {
    fn load(&self) -> Result<Option<ApiKey>, String> {
        Ok(self.0.borrow().clone())
    }

    fn save(&self, key: &ApiKey) -> Result<(), String> {
        *self.0.borrow_mut() = Some(key.clone());
        Ok(())
    }

    fn remove(&self) -> Result<(), String> {
        *self.0.borrow_mut() = None;
        Ok(())
    }
}
