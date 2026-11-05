//! Account settings sync (7.2b): mirrors the global account data `im.vector.web.settings`
//! into the store, and writes account changes back to the server.
//!
//! Lifecycle: one task per core, started once by `start` (or by the first store access, see
//! `ensure_started`). It does not end on logout: it stays alive and idle, waiting for the next
//! client. On each client change it drops the echo handler of the previous client and forgets
//! the account settings (store and pending writes, with a `Changed` per removed key). On a new
//! client it attaches the echo handler, fetches the server content, retries a failed fetch with
//! a backoff, and then follows the echoes. Aborting the task (core stop) also drops the handler.
//!
//! Local account writes are kept as `pending` until the server echoes them, or until a PUT that
//! carried them succeeded (`acked`). Pending writes are laid over every server content, so a
//! stale fetch cannot undo a write that has not reached the server. Every PUT is preceded by a
//! fetch under the writer lock, so two quick writes cannot drop each other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEvent, AnyGlobalAccountDataEventContent, GlobalAccountDataEventType,
};
use matrix_sdk::ruma::serde::Raw;
use serde_json::{Map, Value};
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::watch;

use crate::api::settings::SettingLevel;
use crate::api::{Event, SettingsEvt};
use crate::ctx::CoreCtx;

use super::{SettingsError, SettingsStore};

/// The global account data type that holds the account settings.
const ACCOUNT_TYPE: &str = "im.vector.web.settings";
/// Key of the sync task in the core task registry.
const TASK_KEY: &str = "settings.account_sync";
/// Longest wait between two attempts to fetch the server content.
const MAX_RETRY: Duration = Duration::from_secs(60);

/// A flat object: setting name → value.
type Values = Map<String, Value>;
/// Local account writes not yet confirmed by the server. `None` removes the key.
type Pending = BTreeMap<String, Option<Value>>;

/// Account settings sync state, shared by the command handler and the sync task.
#[derive(Debug, Default)]
pub(super) struct AccountSync {
    started: AtomicBool,
    /// Serialises every fetch-merge-write against the server: one at a time.
    writer: AsyncMutex<()>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Local writes laid over the server content.
    pending: Pending,
    /// Pending keys whose value was in a successful PUT. They are dropped at the next server
    /// content, which then wins.
    acked: BTreeSet<String>,
    /// Bumped by every echo and every forget. A fetch that started before a bump is stale.
    generation: u64,
}

/// What `record` replaced, to put it back when the write fails.
pub(super) struct Recorded {
    entry: Option<Option<Value>>,
    acked: bool,
}

impl AccountSync {
    /// Starts the sync task on first use. Called on every settings store access, so the sync
    /// also starts when the core has no startup hook for the settings area.
    pub(super) fn ensure_started(self: &Arc<Self>, ctx: &CoreCtx, store: Arc<SettingsStore>) {
        if self.started.swap(true, Ordering::AcqRel) {
            return;
        }
        let task = tokio::spawn(run(Arc::clone(self), ctx.clone(), store));
        ctx.replace_task(TASK_KEY, task.abort_handle());
    }

    /// Records a local account write (`None` removes the key) until the server has it.
    pub(super) fn record(&self, key: &str, value: Option<Value>) -> Recorded {
        let mut state = self.lock();
        let entry = state.pending.insert(key.to_owned(), value);
        let acked = state.acked.remove(key);
        Recorded { entry, acked }
    }

    /// Puts back what `record` replaced, after a failed write.
    pub(super) fn restore(&self, key: &str, recorded: Recorded) {
        let mut state = self.lock();
        match recorded.entry {
            Some(value) => {
                state.pending.insert(key.to_owned(), value);
            }
            None => {
                state.pending.remove(key);
            }
        }
        if recorded.acked {
            state.acked.insert(key.to_owned());
        }
    }

    /// Writes the account settings: fetch and merge the server content, then PUT the full flat
    /// object, unknown keys kept. With no client nothing is written: the writes stay pending
    /// and the sync task pushes them after the next login.
    pub(super) async fn push(
        &self,
        ctx: &CoreCtx,
        store: &SettingsStore,
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().await;
        let Some(client) = ctx.client() else {
            return Ok(());
        };
        self.merge(ctx, &client, store).await?;
        self.write(&client, store).await
    }

    /// Merges the server content, then pushes the writes queued while there was no client.
    async fn refresh(
        &self,
        ctx: &CoreCtx,
        client: &Client,
        store: &SettingsStore,
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().await;
        self.merge(ctx, client, store).await?;
        if self.lock().pending.is_empty() {
            return Ok(());
        }
        self.write(client, store).await
    }

    /// Fetches the server content and applies it over the pending writes. A response that
    /// started before a newer echo or forget is dropped: that newer data is already applied.
    async fn merge(
        &self,
        ctx: &CoreCtx,
        client: &Client,
        store: &SettingsStore,
    ) -> Result<(), SettingsError> {
        let started = self.lock().generation;
        let server = fetch(client).await?;
        let mut state = self.lock();
        if state.generation == started {
            apply_locked(ctx, store, &mut state, server);
        }
        Ok(())
    }

    /// PUTs the store content with the pending writes laid over it. The writes sent are marked
    /// acked once the PUT succeeded (a write recorded meanwhile is not, unless it has the same
    /// value).
    async fn write(&self, client: &Client, store: &SettingsStore) -> Result<(), SettingsError> {
        let (raw, sent) = {
            let state = self.lock();
            let content = build_content(store.account_content(), &state.pending);
            (to_raw(&content)?, state.pending.clone())
        };
        client
            .account()
            .set_account_data_raw(account_type(), raw)
            .await?;
        let mut state = self.lock();
        for (key, value) in sent {
            if state.pending.get(&key) == Some(&value) {
                state.acked.insert(key);
            }
        }
        Ok(())
    }

    /// Forgets the account settings of the previous client: the store, the pending writes.
    fn forget(&self, ctx: &CoreCtx, store: &SettingsStore) {
        let mut state = self.lock();
        state.generation += 1;
        state.pending.clear();
        state.acked.clear();
        let changes = store.apply_account_data(Values::new());
        emit_changes(ctx, changes);
    }

    /// Registers the sync echo handler on `client`. Dropping the returned guard removes it.
    fn attach(
        self: &Arc<Self>,
        client: &Client,
        ctx: &CoreCtx,
        store: &Arc<SettingsStore>,
    ) -> Attachment {
        let (sync, ctx, store) = (Arc::clone(self), ctx.clone(), Arc::clone(store));
        let handle = client.add_event_handler(move |raw: Raw<AnyGlobalAccountDataEvent>| {
            let (sync, ctx, store) = (Arc::clone(&sync), ctx.clone(), Arc::clone(&store));
            async move { sync.on_echo(&ctx, &store, &raw) }
        });
        Attachment {
            client: client.clone(),
            handle: Some(handle),
        }
    }

    /// Handles a global account data event from sync. Only `im.vector.web.settings` counts.
    fn on_echo(&self, ctx: &CoreCtx, store: &SettingsStore, raw: &Raw<AnyGlobalAccountDataEvent>) {
        if raw.get_field::<String>("type").ok().flatten().as_deref() != Some(ACCOUNT_TYPE) {
            return;
        }
        match raw.get_field::<Values>("content") {
            Ok(Some(server)) => {
                let mut state = self.lock();
                state.generation += 1;
                apply_locked(ctx, store, &mut state, server);
            }
            _ => tracing::warn!("account settings echo has no object content"),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The echo handler of one client. Dropping it unregisters the handler, so the handler (which
/// holds a core context) goes with the task, whether it ends or is aborted.
struct Attachment {
    client: Client,
    handle: Option<EventHandlerHandle>,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
        }
    }
}

/// The sync task. See the module doc for its lifecycle.
async fn run(sync: Arc<AccountSync>, ctx: CoreCtx, store: Arc<SettingsStore>) {
    let mut changes = ctx.client_changes();
    let mut attached: Option<Attachment> = None;
    loop {
        let current = changes.borrow_and_update().clone();
        if attached.take().is_some() {
            sync.forget(&ctx, &store);
        }
        let Some(client) = current else {
            if changes.changed().await.is_err() {
                return;
            }
            continue;
        };
        attached = Some(sync.attach(&client, &ctx, &store));
        if !settle(&sync, &ctx, &store, &client, &mut changes).await {
            return;
        }
    }
}

/// Follows one client: merges its server content, retrying a failed fetch with a backoff,
/// then waits for the client to change. A change at any point ends the wait without applying
/// anything more from this client. Returns `false` when the core is gone.
async fn settle(
    sync: &AccountSync,
    ctx: &CoreCtx,
    store: &SettingsStore,
    client: &Client,
    changes: &mut watch::Receiver<Option<Client>>,
) -> bool {
    let mut attempt = 0;
    loop {
        let outcome = tokio::select! {
            outcome = sync.refresh(ctx, client, store) => outcome,
            changed = changes.changed() => return changed.is_ok(),
        };
        match outcome {
            Ok(()) => return changes.changed().await.is_ok(),
            Err(err) => {
                attempt += 1;
                tracing::warn!(error = %err, attempt, "account settings fetch failed, retrying");
                tokio::select! {
                    _ = tokio::time::sleep(retry_delay(attempt)) => {}
                    changed = changes.changed() => return changed.is_ok(),
                }
            }
        }
    }
}

/// Delay before the `attempt`-th retry of a failed fetch: 1 s, doubling, at most `MAX_RETRY`.
fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.saturating_sub(1).min(6)).min(MAX_RETRY)
}

/// Applies server content to the store, over the pending writes, and emits the changes. The
/// caller holds the state lock, so the store is changed in the same order as the state.
fn apply_locked(ctx: &CoreCtx, store: &SettingsStore, state: &mut State, server: Values) {
    reconcile(&mut state.pending, &mut state.acked, &server);
    let content = build_content(server, &state.pending);
    let changes = store.apply_account_data(content);
    emit_changes(ctx, changes);
}

/// The server content of the account settings. No content is an empty object.
async fn fetch(client: &Client) -> Result<Values, SettingsError> {
    match client.account().fetch_account_data(account_type()).await? {
        None => Ok(Values::new()),
        Some(content) => content
            .deserialize_as_unchecked()
            .map_err(|err| SettingsError::Malformed(err.to_string())),
    }
}

fn to_raw(content: &Values) -> Result<Raw<AnyGlobalAccountDataEventContent>, SettingsError> {
    let json = serde_json::value::to_raw_value(content)
        .map_err(|err| SettingsError::Malformed(err.to_string()))?;
    Ok(Raw::from_json(json))
}

fn account_type() -> GlobalAccountDataEventType {
    GlobalAccountDataEventType::from(ACCOUNT_TYPE.to_owned())
}

/// Emits one account `Changed` event per changed key.
pub(super) fn emit_changes(ctx: &CoreCtx, changes: Vec<(String, Option<Value>)>) {
    for (key, value) in changes {
        ctx.emit(Event::Settings(SettingsEvt::Changed {
            key,
            level: SettingLevel::Account,
            value,
        }));
    }
}

/// Drops the pending writes the server content has (acked, or the same value).
fn reconcile(pending: &mut Pending, acked: &mut BTreeSet<String>, server: &Values) {
    pending.retain(|key, value| !acked.contains(key) && server.get(key) != value.as_ref());
    acked.retain(|key| pending.contains_key(key));
}

/// `base` with the pending writes laid over it. Keys of `base` that are not pending stay.
fn build_content(mut base: Values, pending: &Pending) -> Values {
    for (key, value) in pending {
        match value {
            Some(value) => base.insert(key.clone(), value.clone()),
            None => base.remove(key),
        };
    }
    base
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use crate::api::{Area, RequestId, SettingsCmd};
    use crate::ctx::AreaHandler;
    use crate::settings::SettingsHandler;
    use crate::test_util::{self, await_event};

    use super::*;

    /// The account settings on a mock homeserver: GET serves `stored`, PUT replaces it and is
    /// recorded in `puts`. `failed_gets` GETs answer 500 first; `reject_put` makes PUT fail.
    #[derive(Clone, Default)]
    struct Endpoint {
        stored: Arc<Mutex<Option<Value>>>,
        puts: Arc<Mutex<Vec<Value>>>,
        failed_gets: Arc<Mutex<usize>>,
        reject_put: bool,
        get_delay: Duration,
    }

    impl Endpoint {
        fn seeded(content: Value) -> Self {
            Self {
                stored: Arc::new(Mutex::new(Some(content))),
                ..Self::default()
            }
        }

        fn last_put(&self) -> Option<Value> {
            self.puts.lock().unwrap().last().cloned()
        }

        /// Another device writes `content` on the server.
        fn set_stored(&self, content: Value) {
            *self.stored.lock().unwrap() = Some(content);
        }
    }

    /// Answers one request of the account data endpoint.
    struct Answer {
        endpoint: Endpoint,
        put: bool,
    }

    impl Answer {
        fn template(&self, request: &Request) -> ResponseTemplate {
            if !self.put {
                {
                    let mut failed = self.endpoint.failed_gets.lock().unwrap();
                    if *failed > 0 {
                        *failed -= 1;
                        return ResponseTemplate::new(500);
                    }
                }
                let stored = self.endpoint.stored.lock().unwrap().clone();
                return match stored {
                    Some(content) => ResponseTemplate::new(200).set_body_json(content),
                    None => ResponseTemplate::new(404).set_body_json(json!({
                        "errcode": "M_NOT_FOUND",
                        "error": "Account data not found"
                    })),
                };
            }
            if self.endpoint.reject_put {
                return ResponseTemplate::new(500).set_body_json(json!({
                    "errcode": "M_UNKNOWN",
                    "error": "rejected"
                }));
            }
            let content: Value = serde_json::from_slice(&request.body).unwrap();
            self.endpoint.set_stored(content.clone());
            self.endpoint.puts.lock().unwrap().push(content);
            ResponseTemplate::new(200).set_body_json(json!({}))
        }
    }

    impl Respond for Answer {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            self.template(request).set_delay(self.endpoint.get_delay)
        }
    }

    /// A logged-in client on a mock homeserver whose account settings are `endpoint`.
    /// The server must stay alive as long as the client is used.
    async fn setup(endpoint: &Endpoint) -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        for put in [true, false] {
            Mock::given(method(if put { "PUT" } else { "GET" }))
                .and(path_regex(
                    r"^/_matrix/client/v3/user/[^/]+/account_data/im\.vector\.web\.settings$",
                ))
                .respond_with(Answer {
                    endpoint: endpoint.clone(),
                    put,
                })
                .mount(server.server())
                .await;
        }
        let client = server.client_builder().build().await;
        (server, client)
    }

    /// A context on `client`, its event receiver, and the store of `dir`.
    fn core(
        dir: &tempfile::TempDir,
        client: Option<Client>,
    ) -> (CoreCtx, broadcast::Receiver<Event>, Arc<SettingsStore>) {
        let (events, rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(client);
        let store = SettingsStore::open(dir.path().join("settings.json")).unwrap();
        (ctx, rx, Arc::new(store))
    }

    /// Everything already queued on the receiver.
    fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    /// The next account `Changed` event.
    async fn next_change(rx: &mut broadcast::Receiver<Event>) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Settings(SettingsEvt::Changed { .. }))
        })
        .await
    }

    fn change(key: &str, value: Option<Value>) -> Event {
        Event::Settings(SettingsEvt::Changed {
            key: key.to_owned(),
            level: SettingLevel::Account,
            value,
        })
    }

    fn obj(value: Value) -> Values {
        value.as_object().unwrap().clone()
    }

    /// A global account data event as sync delivers it.
    fn echo(content: Value) -> Raw<AnyGlobalAccountDataEvent> {
        let event = json!({"type": ACCOUNT_TYPE, "content": content});
        Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
    }

    fn set(request: RequestId, key: &str, value: Value) -> SettingsCmd {
        SettingsCmd::Set {
            request,
            key: key.to_owned(),
            level: SettingLevel::Account,
            value,
        }
    }

    #[tokio::test]
    async fn initial_fetch_applies_server_settings_and_emits_changed() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark"}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));

        AccountSync::default()
            .refresh(&ctx, &client, &store)
            .await
            .unwrap();

        assert_eq!(drain(&mut rx), vec![change("theme", Some(json!("dark")))]);
        assert_eq!(
            store.get(&SettingLevel::Account, "theme"),
            Some(json!("dark"))
        );
    }

    #[tokio::test]
    async fn set_account_pushes_flat_object_keeping_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"unknown_key": {"x": 1}}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, _rx, _store) = core(&dir, Some(client));
        let handler = SettingsHandler::default();

        handler
            .handle(set(RequestId::next(), "theme", json!("dark")), &ctx)
            .await;

        assert_eq!(
            endpoint.last_put(),
            Some(json!({"unknown_key": {"x": 1}, "theme": "dark"}))
        );
    }

    #[tokio::test]
    async fn two_quick_sets_both_reach_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::default();
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, Some(client));
        let handler = Arc::new(SettingsHandler::default());
        let (first, second) = (RequestId::next(), RequestId::next());

        let spawn = |request: RequestId, key: &'static str, value: i64| {
            let (handler, ctx) = (Arc::clone(&handler), ctx.clone());
            tokio::spawn(async move { handler.handle(set(request, key, json!(value)), &ctx).await })
        };
        let (a, b) = (spawn(first, "a", 1), spawn(second, "b", 2));
        a.await.unwrap();
        b.await.unwrap();

        assert_eq!(endpoint.last_put(), Some(json!({"a": 1, "b": 2})));
        let events = drain(&mut rx);
        for request in [first, second] {
            assert!(events.contains(&Event::Settings(SettingsEvt::Done { request })));
        }
    }

    #[tokio::test]
    async fn echo_from_other_device_emits_changed() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::default();
        let (server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));
        let sync = Arc::new(AccountSync::default());
        let _attached = sync.attach(&client, &ctx, &store);

        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": ACCOUNT_TYPE,
                    "content": {"theme": "dark"}
                }));
                builder.add_custom_global_account_data(json!({
                    "type": "m.other",
                    "content": {"theme": "light"}
                }));
            })
            .await;

        assert_eq!(
            next_change(&mut rx).await,
            Some(change("theme", Some(json!("dark"))))
        );
        assert!(drain(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn unset_removes_key_on_server() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark", "zoom": 2}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, Some(client));
        let handler = SettingsHandler::default();
        let request = RequestId::next();

        handler
            .handle(
                SettingsCmd::Unset {
                    request,
                    key: "theme".to_owned(),
                    level: SettingLevel::Account,
                },
                &ctx,
            )
            .await;

        assert_eq!(endpoint.last_put(), Some(json!({"zoom": 2})));
        assert!(drain(&mut rx).contains(&Event::Settings(SettingsEvt::Done { request })));
    }

    #[tokio::test]
    async fn push_failure_answers_with_error_not_done() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint {
            reject_put: true,
            ..Endpoint::default()
        };
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, Some(client));
        let handler = SettingsHandler::default();
        let request = RequestId::next();

        handler
            .handle(set(request, "theme", json!("dark")), &ctx)
            .await;

        let events = drain(&mut rx);
        assert!(events.iter().any(|evt| matches!(
            evt,
            Event::Error { area: Area::Settings, request: Some(got), .. } if *got == request
        )));
        assert!(
            !events
                .iter()
                .any(|evt| matches!(evt, Event::Settings(SettingsEvt::Done { .. })))
        );
    }

    #[tokio::test]
    async fn failed_push_rolls_back_store_and_pending() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint {
            reject_put: true,
            ..Endpoint::seeded(json!({"theme": "dark"}))
        };
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, Some(client));
        let handler = SettingsHandler::default();
        let request = RequestId::next();

        // The first command starts the sync: wait until the server value is applied.
        handler
            .handle(
                SettingsCmd::GetAll {
                    request: RequestId::next(),
                    level: SettingLevel::Account,
                },
                &ctx,
            )
            .await;
        assert_eq!(
            next_change(&mut rx).await,
            Some(change("theme", Some(json!("dark"))))
        );

        handler
            .handle(set(request, "theme", json!("light")), &ctx)
            .await;

        let events = drain(&mut rx);
        assert!(events.iter().any(|evt| matches!(
            evt,
            Event::Error { area: Area::Settings, request: Some(got), .. } if *got == request
        )));
        assert!(events.contains(&change("theme", Some(json!("dark")))));
        assert!(handler.account.lock().pending.is_empty());

        let read = RequestId::next();
        handler
            .handle(
                SettingsCmd::GetAll {
                    request: read,
                    level: SettingLevel::Account,
                },
                &ctx,
            )
            .await;
        let all = drain(&mut rx).into_iter().find_map(|evt| match evt {
            Event::Settings(SettingsEvt::All {
                request, values, ..
            }) if request == read => Some(values),
            _ => None,
        });
        assert_eq!(
            all,
            Some(BTreeMap::from([("theme".to_owned(), json!("dark"))]))
        );
    }

    #[tokio::test]
    async fn echo_after_acked_write_takes_server_value_and_pushes_it() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark"}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, Some(client));
        let handler = SettingsHandler::default();

        handler
            .handle(set(RequestId::next(), "theme", json!("light")), &ctx)
            .await;
        assert_eq!(endpoint.last_put(), Some(json!({"theme": "light"})));
        drain(&mut rx);

        // Another device writes dark, and its echo reaches us.
        endpoint.set_stored(json!({"theme": "dark"}));
        let store = handler.open_store(&ctx).await.unwrap();
        handler
            .account
            .on_echo(&ctx, &store, &echo(json!({"theme": "dark"})));

        assert_eq!(
            store.get(&SettingLevel::Account, "theme"),
            Some(json!("dark"))
        );
        assert!(drain(&mut rx).contains(&change("theme", Some(json!("dark")))));

        handler
            .handle(set(RequestId::next(), "zoom", json!(2)), &ctx)
            .await;
        assert_eq!(
            endpoint.last_put(),
            Some(json!({"theme": "dark", "zoom": 2}))
        );
    }

    #[tokio::test]
    async fn stale_fetch_does_not_overwrite_newer_echo() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint {
            get_delay: Duration::from_millis(200),
            ..Endpoint::seeded(json!({"theme": "old"}))
        };
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));
        let sync = AccountSync::default();

        // The fetch starts first; the newer echo lands while it is in flight.
        let (refreshed, ()) = tokio::join!(sync.refresh(&ctx, &client, &store), async {
            sync.on_echo(&ctx, &store, &echo(json!({"theme": "new"})))
        },);

        refreshed.unwrap();
        assert_eq!(
            store.get(&SettingLevel::Account, "theme"),
            Some(json!("new"))
        );
        assert_eq!(drain(&mut rx), vec![change("theme", Some(json!("new")))]);
    }

    #[tokio::test]
    async fn logout_clears_store_and_pending_and_removes_handler() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark"}));
        let (server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));
        let sync = Arc::new(AccountSync::default());
        let task = tokio::spawn(run(Arc::clone(&sync), ctx.clone(), Arc::clone(&store)));

        assert_eq!(
            next_change(&mut rx).await,
            Some(change("theme", Some(json!("dark"))))
        );
        sync.record("zoom", Some(json!(2)));
        ctx.set_client(None);
        assert_eq!(next_change(&mut rx).await, Some(change("theme", None)));

        assert_eq!(store.get(&SettingLevel::Account, "theme"), None);
        assert!(sync.lock().pending.is_empty());
        // The handler is gone: an echo of the old account no longer reaches the store.
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": ACCOUNT_TYPE,
                    "content": {"theme": "light"}
                }));
            })
            .await;
        assert!(drain(&mut rx).is_empty());
        assert_eq!(store.get(&SettingLevel::Account, "theme"), None);

        // Re-login restarts the sync with the server content.
        ctx.set_client(Some(client));
        assert_eq!(
            next_change(&mut rx).await,
            Some(change("theme", Some(json!("dark"))))
        );
        task.abort();
    }

    #[tokio::test]
    async fn logout_during_fetch_applies_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint {
            get_delay: Duration::from_millis(200),
            ..Endpoint::seeded(json!({"theme": "dark"}))
        };
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));
        let sync = AccountSync::default();
        let mut changes = ctx.client_changes();

        let (alive, ()) = tokio::join!(settle(&sync, &ctx, &store, &client, &mut changes), async {
            ctx.set_client(None)
        },);

        assert!(alive);
        assert_eq!(store.get(&SettingLevel::Account, "theme"), None);
        assert!(drain(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn failed_fetch_is_retried_and_pending_pushed() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint {
            failed_gets: Arc::new(Mutex::new(1)),
            ..Endpoint::seeded(json!({"theme": "dark"}))
        };
        let (_server, client) = setup(&endpoint).await;
        let (ctx, _rx, store) = core(&dir, Some(client.clone()));
        let sync = AccountSync::default();
        sync.record("font", Some(json!("mono")));

        assert!(sync.refresh(&ctx, &client, &store).await.is_err());
        assert_eq!(endpoint.last_put(), None);

        sync.refresh(&ctx, &client, &store).await.unwrap();
        assert_eq!(
            endpoint.last_put(),
            Some(json!({"theme": "dark", "font": "mono"}))
        );
    }

    #[tokio::test]
    async fn queued_writes_are_pushed_after_the_fetch_merge() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark", "zoom": 2}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, _rx, store) = core(&dir, Some(client.clone()));
        let sync = AccountSync::default();
        sync.record("theme", Some(json!("light")));
        sync.record("font", Some(json!("mono")));

        sync.refresh(&ctx, &client, &store).await.unwrap();

        assert_eq!(
            endpoint.last_put(),
            Some(json!({"theme": "light", "zoom": 2, "font": "mono"}))
        );
    }

    #[tokio::test]
    async fn malformed_server_content_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!("not an object"));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, store) = core(&dir, Some(client.clone()));
        let sync = AccountSync::default();

        let result = sync.refresh(&ctx, &client, &store).await;

        assert!(matches!(result, Err(SettingsError::Malformed(_))));
        sync.on_echo(&ctx, &store, &echo(json!("not an object")));
        assert_eq!(store.get(&SettingLevel::Account, "theme"), None);
        assert!(drain(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn start_opens_store_and_starts_sync() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"theme": "dark"}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx, _store) = core(&dir, None);
        let handler = Arc::new(SettingsHandler::default());

        handler.start(&ctx);
        ctx.set_client(Some(client));

        assert_eq!(
            next_change(&mut rx).await,
            Some(change("theme", Some(json!("dark"))))
        );
    }

    #[test]
    fn reconcile_drops_only_the_writes_the_server_has() {
        let mut pending = Pending::from([
            ("theme".to_owned(), Some(json!("light"))),
            ("zoom".to_owned(), None),
            ("font".to_owned(), Some(json!("mono"))),
            ("acked".to_owned(), Some(json!(1))),
        ]);
        let mut acked = BTreeSet::from(["acked".to_owned()]);

        reconcile(
            &mut pending,
            &mut acked,
            &obj(json!({"theme": "light", "font": "sans", "acked": 0})),
        );

        assert_eq!(
            pending,
            Pending::from([("font".to_owned(), Some(json!("mono")))])
        );
        assert!(acked.is_empty());
    }

    #[test]
    fn merge_keeps_pending_local_keys_over_server() {
        let pending = Pending::from([("theme".to_owned(), Some(json!("light")))]);

        let merged = build_content(obj(json!({"theme": "dark", "zoom": 2})), &pending);

        assert_eq!(merged, obj(json!({"theme": "light", "zoom": 2})));
    }

    #[test]
    fn build_content_keeps_unknown_keys() {
        let base = obj(json!({"unknown": {"x": 1}, "theme": "dark"}));
        let pending = Pending::from([
            ("theme".to_owned(), None),
            ("zoom".to_owned(), Some(json!(2))),
        ]);

        let content = build_content(base, &pending);

        assert_eq!(content, obj(json!({"unknown": {"x": 1}, "zoom": 2})));
    }
}
