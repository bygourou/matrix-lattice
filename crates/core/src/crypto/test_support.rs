//! Shared helpers for the crypto tests (a logged-in client on a mock server).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use matrix_sdk::Client;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

use crate::api::Event;
use crate::api::crypto::CryptoEvt;
use crate::ctx::CoreCtx;
use crate::ports::CoreConfig;
use crate::test_util::{RecordingOpener, test_config};

/// Global account data of one mock account. The mock server reads and writes it, and a
/// test can copy it to a second account (a second device of the same user).
#[derive(Clone, Debug, Default)]
pub(super) struct AccountData(Arc<Mutex<HashMap<String, Value>>>);

impl AccountData {
    /// An account that already holds `entries`, e.g. a snapshot taken on another device.
    pub(super) fn seeded(entries: HashMap<String, Value>) -> Self {
        Self(Arc::new(Mutex::new(entries)))
    }

    /// Everything stored so far.
    pub(super) fn snapshot(&self) -> HashMap<String, Value> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Value>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Serves `PUT` and `GET` on `/user/{id}/account_data/{type}` from this store.
    async fn mount(&self, server: &MatrixMockServer) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/[^/]+/account_data/[^/]+$",
            ))
            .respond_with(AccountDataHandler {
                data: self.clone(),
                write: true,
            })
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/[^/]+/account_data/[^/]+$",
            ))
            .respond_with(AccountDataHandler {
                data: self.clone(),
                write: false,
            })
            .mount(server.server())
            .await;
    }
}

/// Answers one account data request from the shared store.
struct AccountDataHandler {
    data: AccountData,
    write: bool,
}

impl Respond for AccountDataHandler {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        // Event types are plain names (`m.secret_storage.key.<id>`): the last path segment.
        let event_type = request
            .url
            .path()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        if self.write {
            return match serde_json::from_slice::<Value>(&request.body) {
                Ok(content) => {
                    self.data.lock().insert(event_type, content);
                    ResponseTemplate::new(200).set_body_json(json!({}))
                }
                Err(_) => ResponseTemplate::new(400),
            };
        }
        let stored = self.data.lock().get(&event_type).cloned();
        match stored {
            Some(content) => ResponseTemplate::new(200).set_body_json(content),
            None => ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Account data not found"
            })),
        }
    }
}

/// A logged-in client on a fresh mock server, with its account data store.
/// The server is returned too: it must stay alive as long as the client is used.
pub(super) async fn logged_in(data: AccountData) -> (MatrixMockServer, Client, AccountData) {
    logged_in_with_backup(data, false).await
}

/// Like [`logged_in`], but the server holds a key backup (set up on another client) when
/// `backup_on_server` is set.
pub(super) async fn logged_in_with_backup(
    data: AccountData,
    backup_on_server: bool,
) -> (MatrixMockServer, Client, AccountData) {
    let server = MatrixMockServer::new().await;
    data.mount(&server).await;
    server.mock_upload_keys().ok().mount().await;
    server.mock_query_keys().ok().mount().await;
    server.mock_upload_cross_signing_keys().ok().mount().await;
    server
        .mock_upload_cross_signing_signatures()
        .ok()
        .mount()
        .await;
    server.mock_add_room_keys_version().ok().mount().await;
    server.mock_delete_room_keys_version().ok().mount().await;
    if backup_on_server {
        server.mock_room_keys_version().exists().mount().await;
    } else {
        server.mock_room_keys_version().none().mount().await;
    }
    let client = server.client_builder().build().await;
    (server, client, data)
}

/// A context whose client is `client`, and the receiver for the events it emits.
/// Subscribe before the command runs: events sent without a receiver are lost.
pub(super) fn ctx_with_client(
    dir: &Path,
    client: Option<Client>,
) -> (CoreCtx, broadcast::Receiver<Event>) {
    ctx_with_opener(dir, client, Arc::new(RecordingOpener::default()))
}

/// Like `ctx_with_client`, with the URL opener the test keeps to read what was opened.
pub(super) fn ctx_with_opener(
    dir: &Path,
    client: Option<Client>,
    opener: Arc<RecordingOpener>,
) -> (CoreCtx, broadcast::Receiver<Event>) {
    let (events, rx) = broadcast::channel(256);
    let config = CoreConfig {
        url_opener: opener,
        ..test_config(dir)
    };
    let ctx = CoreCtx::new(config, events);
    ctx.set_client(client);
    (ctx, rx)
}

/// Everything already queued on the receiver, in order. Call it after the command has
/// returned: the events are then all sent.
pub(super) fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    events
}

/// The recovery key of the first `RecoveryKey` event, if any.
pub(super) fn recovery_key_of(events: &[Event]) -> Option<String> {
    events.iter().find_map(|event| match event {
        Event::Crypto(CryptoEvt::RecoveryKey { key, .. }) => Some(key.expose().to_owned()),
        _ => None,
    })
}
