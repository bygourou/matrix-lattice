//! Helpers for tests: in-memory fakes of the [`ports`](crate::ports) traits.
//! Never used in production code.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::broadcast::{self, error::RecvError};

use crate::api::Event;
use crate::ports::{AccountSlot, CoreConfig, PortError, SecretStore, UrlOpener};
use crate::shared::SharedStores;

/// In-memory [`SecretStore`] for tests; never touches a real keyring.
#[derive(Debug, Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(map.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.remove(key);
        Ok(())
    }
}

/// [`SecretStore`] over [`MemorySecrets`] that counts the reads: a test checks that a path never
/// touches the keyring.
#[derive(Debug, Default)]
pub struct CountingSecrets {
    inner: MemorySecrets,
    gets: AtomicUsize,
}

impl CountingSecrets {
    /// The number of `get` calls so far.
    pub fn gets(&self) -> usize {
        self.gets.load(Ordering::SeqCst)
    }
}

impl SecretStore for CountingSecrets {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        self.inner.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        self.inner.set(key, value)
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        self.inner.delete(key)
    }
}

/// [`UrlOpener`] that records the URLs instead of opening them.
#[derive(Debug, Default)]
pub struct RecordingOpener(Mutex<Vec<url::Url>>);

impl RecordingOpener {
    /// Returns every URL opened so far, in order.
    pub fn opened(&self) -> Vec<url::Url> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl UrlOpener for RecordingOpener {
    fn open(&self, url: &url::Url) -> Result<(), PortError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(url.clone());
        Ok(())
    }
}

/// Builds a [`CoreConfig`] under `dir` (`dir/data`, `dir/cache`) with fresh fakes and fresh
/// [`SharedStores`]. To put two cores of one test on the same stores, clone the `shared` of one
/// config into the other: `CoreConfig { shared: first.shared.clone(), ..test_config(dir) }`.
pub fn test_config(dir: &Path) -> CoreConfig {
    let data_dir = dir.join("data");
    CoreConfig {
        shared: SharedStores::new(&data_dir),
        data_dir,
        cache_dir: dir.join("cache"),
        secrets: Arc::new(MemorySecrets::default()),
        url_opener: Arc::new(RecordingOpener::default()),
        proxy: None,
        account: AccountSlot::FirstSaved,
    }
}

/// Waits for the first event matching `pred` and skips the others, for at most `timeout`.
/// `None` on timeout or once the broadcast is closed. Use this instead of sleeps.
pub async fn await_event(
    rx: &mut broadcast::Receiver<Event>,
    timeout: Duration,
    mut pred: impl FnMut(&Event) -> bool,
) -> Option<Event> {
    let wait = async {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if pred(&event) {
                        return Some(event);
                    }
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            }
        }
    };
    tokio::time::timeout(timeout, wait).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{RequestId, SessionEvt};

    #[tokio::test]
    async fn await_event_skips_non_matching_and_times_out() {
        let (tx, mut rx) = broadcast::channel(8);
        let wanted = RequestId::next();
        tx.send(Event::Session(SessionEvt::Pong {
            request: RequestId::next(),
        }))
        .unwrap();
        tx.send(Event::Session(SessionEvt::Pong { request: wanted }))
            .unwrap();

        let got = await_event(
            &mut rx,
            Duration::from_secs(1),
            |evt| matches!(evt, Event::Session(SessionEvt::Pong { request }) if *request == wanted),
        )
        .await;
        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::Pong { request: wanted }))
        );

        let none = await_event(&mut rx, Duration::from_millis(10), |_| true).await;
        assert_eq!(none, None);
    }

    #[test]
    fn memory_secrets_set_get_delete() {
        let secrets = MemorySecrets::default();
        assert_eq!(secrets.get("user/key").unwrap(), None);
        secrets.set("user/key", "value").unwrap();
        assert_eq!(secrets.get("user/key").unwrap().as_deref(), Some("value"));
        secrets.delete("user/key").unwrap();
        assert_eq!(secrets.get("user/key").unwrap(), None);
        assert!(secrets.delete("user/key").is_ok());
    }

    #[test]
    fn recording_opener_records_urls() {
        let opener = RecordingOpener::default();
        let first = url::Url::parse("https://example.org/a").unwrap();
        let second = url::Url::parse("https://example.org/b").unwrap();
        opener.open(&first).unwrap();
        opener.open(&second).unwrap();
        assert_eq!(opener.opened(), vec![first, second]);
    }

    #[test]
    fn test_config_uses_subdirs() {
        let dir = Path::new("lattice-test-root");
        let config = test_config(dir);
        assert_eq!(config.data_dir, dir.join("data"));
        assert_eq!(config.cache_dir, dir.join("cache"));
    }
}
