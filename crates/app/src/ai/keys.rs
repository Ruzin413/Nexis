//! Where API keys are kept: one per service. The app uses the operating
//! system's credential store; tests and the practice mode keep them in
//! memory, so they never touch the real one.
//!
//! A key is saved under the service's account name (see
//! [`Provider::key_account`]) and read back bound to the service's host, so
//! the client never sends it anywhere else.

use std::cell::RefCell;
use std::collections::HashMap;

use ed_ai_client::{ApiKey, Provider};

pub trait KeyStore {
    /// `Ok(None)` when no key is saved. Errors are plain words without the key.
    fn load(&self, provider: &Provider) -> Result<Option<ApiKey>, String>;
    fn save(&self, provider: &Provider, key: &ApiKey) -> Result<(), String>;
    fn remove(&self, provider: &Provider) -> Result<(), String>;
}

fn host(provider: &Provider) -> Result<String, String> {
    provider
        .host()
        .ok_or_else(|| "The service address is not valid.".to_owned())
}

/// The Windows Credential Manager, through [`ApiKey`].
pub struct SystemKeys;

impl KeyStore for SystemKeys {
    fn load(&self, provider: &Provider) -> Result<Option<ApiKey>, String> {
        ApiKey::load(&provider.key_account(), &host(provider)?).map_err(|e| e.to_string())
    }

    fn save(&self, provider: &Provider, key: &ApiKey) -> Result<(), String> {
        key.store(&provider.key_account())
            .map_err(|e| e.to_string())
    }

    fn remove(&self, provider: &Provider) -> Result<(), String> {
        ApiKey::delete(&provider.key_account()).map_err(|e| e.to_string())
    }
}

/// Keys held only while the program runs, by account name.
#[derive(Default)]
pub struct MemoryKeys(RefCell<HashMap<String, String>>);

impl MemoryKeys {
    /// Keys under account names, as the credential store holds them.
    pub fn with(accounts: &[(&str, &str)]) -> Self {
        Self(RefCell::new(
            accounts
                .iter()
                .map(|(account, key)| ((*account).to_owned(), (*key).to_owned()))
                .collect(),
        ))
    }

    /// The account names that hold a key.
    #[cfg(test)]
    pub fn accounts(&self) -> Vec<String> {
        let mut names: Vec<String> = self.0.borrow().keys().cloned().collect();
        names.sort();
        names
    }
}

impl KeyStore for MemoryKeys {
    fn load(&self, provider: &Provider) -> Result<Option<ApiKey>, String> {
        let host = host(provider)?;
        Ok(self
            .0
            .borrow()
            .get(&provider.key_account())
            .map(|secret| ApiKey::for_host(secret.as_str(), &host))
            .filter(|key| !key.is_empty()))
    }

    fn save(&self, provider: &Provider, key: &ApiKey) -> Result<(), String> {
        self.0
            .borrow_mut()
            .insert(provider.key_account(), key.expose_secret().to_owned());
        Ok(())
    }

    fn remove(&self, provider: &Provider) -> Result<(), String> {
        self.0.borrow_mut().remove(&provider.key_account());
        Ok(())
    }
}
