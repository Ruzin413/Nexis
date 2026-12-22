//! A login in the browser, waited for on its own thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use ed_ai_client::{ApiKey, Error, Provider, SIGN_IN_TIMEOUT, SignIn};
use ed_ui::ai_settings::SignInState;

use super::settings;

/// Dropping it ends the wait.
pub struct SigningIn {
    provider: Provider,
    cancel: Arc<AtomicBool>,
    waiting: Option<Receiver<Result<ApiKey, Error>>>,
    failed: Option<String>,
}

impl Drop for SigningIn {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Whether the service has such a login.
pub fn offered(provider: &Provider) -> bool {
    provider.id == ed_ai_client::DEFAULT_PROVIDER
}

/// Starts to wait, and has `open` show the page where the user agrees.
pub fn start(provider: Provider, open: impl FnOnce(&str)) -> SigningIn {
    let cancel = Arc::new(AtomicBool::new(false));
    let (waiting, failed) = match SignIn::start(provider.clone()) {
        Ok(sign_in) => {
            open(sign_in.url());
            let (tx, rx) = channel();
            let cancel = cancel.clone();
            thread::spawn(move || {
                let _ = tx.send(sign_in.finish(&cancel, SIGN_IN_TIMEOUT));
            });
            (Some(rx), None)
        }
        Err(e) => (None, Some(e.to_string())),
    };
    SigningIn {
        provider,
        cancel,
        waiting,
        failed,
    }
}

impl SigningIn {
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// How it stands for the service `id`.
    pub fn state(&self, id: &str) -> SignInState {
        match &self.failed {
            _ if self.provider.id != id => SignInState::Offered,
            Some(why) => SignInState::Failed(why.clone().into()),
            None if self.is_waiting() => SignInState::Waiting,
            None => SignInState::Offered,
        }
    }

    /// The service and its key, once the user agreed.
    pub fn poll(&mut self) -> Option<(String, ApiKey)> {
        let result = match self.waiting.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(Error::ConnectionLost),
        };
        self.waiting = None;
        match result {
            Ok(key) => return Some((self.provider.id.clone(), key)),
            Err(Error::Cancelled) => {
                self.failed = Some("You did not agree in the browser.".to_owned())
            }
            Err(Error::Timeout) => {
                self.failed = Some("The browser did not answer in time. Try again.".to_owned())
            }
            Err(e) => self.failed = Some(settings::explain(&e, &self.provider)),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::ai::fake;

    fn wait(login: &mut SigningIn) -> Option<(String, ApiKey)> {
        let end = Instant::now() + Duration::from_secs(20);
        while login.is_waiting() && Instant::now() < end {
            if let Some(key) = login.poll() {
                return Some(key);
            }
            thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn agreeing_in_the_browser_gives_the_services_key() {
        let server = fake::start(Duration::ZERO).unwrap();
        let provider = Provider {
            base_url: server.base,
            ..Provider::openrouter()
        };
        assert!(offered(&provider));
        let mut login = start(provider.clone(), fake::browse);
        assert_eq!(login.state("openrouter"), SignInState::Waiting);
        assert_eq!(login.state("openai"), SignInState::Offered);
        let (id, key) = wait(&mut login).expect("a key");
        assert_eq!(id, "openrouter");
        assert_eq!(key.expose_secret(), "fake-signed-in");
        assert_eq!(key.host(), provider.host().as_deref());
        assert_eq!(login.state("openrouter"), SignInState::Offered);
    }

    #[test]
    fn a_login_that_ends_without_a_key_says_so() {
        let server = fake::start(Duration::ZERO).unwrap();
        let provider = Provider {
            base_url: server.base,
            ..Provider::openrouter()
        };
        let mut login = start(provider, |_| {});
        login.cancel.store(true, Ordering::Relaxed);
        assert!(wait(&mut login).is_none());
        assert!(matches!(login.state("openrouter"), SignInState::Failed(_)));
    }
}
