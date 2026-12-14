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

/// A staged classic `/sync` server for tests: `/versions` without the
/// simplified sliding sync feature, so sync detection picks the classic
/// backend, and `/sync` answering `bodies[stage]` (the last body repeats)
/// with a fresh `next_batch` per hit. A small response delay keeps the
/// classic sync loop from spinning hot against the mock.
#[cfg(test)]
pub(crate) mod classic_sync {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::Client;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::Value;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    /// The staged server; see the module doc.
    pub(crate) struct ClassicSync {
        server: MatrixMockServer,
        stage: Arc<AtomicUsize>,
        bodies: Arc<Mutex<Vec<Value>>>,
    }

    impl ClassicSync {
        /// A server answering `bodies[0]` first; `bodies` must not be empty.
        pub(crate) async fn new(bodies: Vec<Value>) -> Self {
            let server = MatrixMockServer::new().await;
            // No `with_simplified_sliding_sync`: detection must pick classic.
            server.mock_versions().ok().mount().await;
            let stage = Arc::new(AtomicUsize::new(0));
            let hits = Arc::new(AtomicU64::new(0));
            let bodies = Arc::new(Mutex::new(bodies));
            let answer_stage = Arc::clone(&stage);
            let answer_hits = Arc::clone(&hits);
            let answer_bodies = Arc::clone(&bodies);
            Mock::given(method("GET"))
                .and(path("/_matrix/client/v3/sync"))
                .respond_with(move |_: &wiremock::Request| {
                    let index = answer_stage.load(Ordering::SeqCst);
                    let mut body = {
                        let bodies = answer_bodies.lock().unwrap();
                        bodies
                            .get(index)
                            .or_else(|| bodies.last())
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({}))
                    };
                    let next = answer_hits.fetch_add(1, Ordering::SeqCst) + 1;
                    body["next_batch"] = Value::String(format!("tok-{next}"));
                    ResponseTemplate::new(200)
                        .set_delay(Duration::from_millis(20))
                        .set_body_json(body)
                })
                .mount(server.server())
                .await;
            Self {
                server,
                stage,
                bodies,
            }
        }

        /// The mock server, for building a custom client on it.
        pub(crate) fn server(&self) -> &MatrixMockServer {
            &self.server
        }

        /// A logged-in client of the mock server.
        pub(crate) async fn client(&self) -> Client {
            self.server.client_builder().build().await
        }

        /// Answers the syncs from the `stage`-th body on.
        pub(crate) fn advance(&self, stage: usize) {
            self.stage.store(stage, Ordering::SeqCst);
        }

        /// Replaces the body answered at `stage`, e.g. to stamp a message
        /// with the current time just before advancing to that stage.
        pub(crate) fn set_body(&self, stage: usize, body: Value) {
            let mut bodies = self.bodies.lock().unwrap();
            if stage >= bodies.len() {
                bodies.resize_with(stage + 1, || Value::Null);
            }
            bodies[stage] = body;
        }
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
