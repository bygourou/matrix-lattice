use std::time::Duration;

use matrix_sdk::ruma::api::client::sync::sync_events::msc4186 as v5;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use tokio::sync::broadcast;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::{RequestId, RoomsCmd};
use crate::ctx::AreaHandler;
use crate::rooms::RoomsHandler;
use crate::test_util::{self, await_event};

#[test]
fn may_install_refuses_occupied_slot_or_stop_during_build() {
    assert!(may_install(false, 3, 3));
    assert!(!may_install(true, 3, 3));
    assert!(!may_install(false, 3, 4));
}

#[tokio::test]
async fn start_without_client_reports_auth_error() {
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let state = RoomsState::default();

    start(&state, &ctx).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(evt, Event::Error { .. })
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::Auth,
        })
    );
    assert!(state.sync.borrow().is_none());
}

/// A client on a mock server that answers the sliding sync endpoints. The server must
/// stay alive as long as the client is used.
async fn sliding_sync_client() -> (MatrixMockServer, Client) {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    server
        .mock_sliding_sync()
        .ok(v5::Response::new("0".to_owned()))
        .mount()
        .await;
    let client = server.client_builder().build().await;
    (server, client)
}

#[tokio::test]
async fn start_emits_running() {
    let (_server, client) = sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let state = RoomsState::default();
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));

    start(&state, &ctx).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));

    stop(&state, &ctx).await;

    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));
    assert!(state.sync.borrow().is_none());
}

#[tokio::test]
async fn client_changes_start_and_stop_sync_without_command() {
    let (_server, client) = sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    // The first command starts the client watcher; the Pong only proves it was dispatched.
    let handler = RoomsHandler::default();
    handler
        .handle(
            RoomsCmd::Ping {
                request: RequestId::next(),
            },
            &ctx,
        )
        .await;
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));
    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));

    ctx.set_client(Some(client));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));

    ctx.set_client(None);
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));
    assert!(handler.state.sync.borrow().is_none());
}

#[tokio::test]
async fn new_client_without_logout_gets_its_own_service() {
    let (_first_server, first) = sliding_sync_client().await;
    let (_second_server, second) = sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let handler = RoomsHandler::default();
    handler
        .handle(
            RoomsCmd::Ping {
                request: RequestId::next(),
            },
            &ctx,
        )
        .await;
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));

    ctx.set_client(Some(first));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running.clone()));
    let before = handler
        .state
        .sync
        .borrow()
        .clone()
        .expect("service of the first client");

    // No `None` in between: the watcher may see only the second value.
    ctx.set_client(Some(second));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));
    let after = handler
        .state
        .sync
        .borrow()
        .clone()
        .expect("service of the second client");
    assert!(!Arc::ptr_eq(&before, &after));
}

#[tokio::test]
async fn sync_starts_for_a_client_set_before_any_command() {
    let (_server, client) = sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let handler = RoomsHandler::default();
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));
    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));

    // Start hook only: no command or list subscription reaches the handler.
    AreaHandler::start(&handler, &ctx);
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));

    ctx.set_client(None);
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));
    assert!(handler.state.sync.borrow().is_none());
}

/// A client whose sliding sync answers only after 3 s: the window in which its
/// backend is installed but has not answered yet.
async fn slow_sliding_sync_client() -> (MatrixMockServer, Client) {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    Mock::given(method("POST"))
        .and(path_regex("simplified_msc3575/sync"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(3))
                .set_body_json(serde_json::json!({ "pos": "0" })),
        )
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;
    (server, client)
}

/// Starts the client watcher for `ctx` and returns the handler (the Ping only proves
/// the command was dispatched, which is what starts the watcher).
async fn watcher_with(ctx: &CoreCtx) -> RoomsHandler {
    let handler = RoomsHandler::default();
    handler
        .handle(
            RoomsCmd::Ping {
                request: RequestId::next(),
            },
            ctx,
        )
        .await;
    handler
}

#[tokio::test]
async fn synced_flips_on_the_first_response_and_resets_when_the_client_goes() {
    let (_server, client) = sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let handler = watcher_with(&ctx).await;
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));
    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));

    assert!(!handler.state.synced.borrow().answered);
    ctx.set_client(Some(client));
    // `Running` is published only after a response, and `synced` flips with that response.
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));
    assert!(handler.state.synced.borrow().answered);

    ctx.set_client(None);
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));
    // The client is gone: its answer no longer counts.
    assert!(!handler.state.synced.borrow().answered);
}

#[tokio::test]
async fn synced_resets_on_client_change_without_logout() {
    let (_first_server, first) = sliding_sync_client().await;
    let (_second_server, second) = slow_sliding_sync_client().await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let handler = watcher_with(&ctx).await;
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));

    ctx.set_client(Some(first));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running.clone()));
    assert!(handler.state.synced.borrow().answered);
    let before = handler.state.sync.borrow().clone().expect("first backend");

    // No `None` in between: the watcher stops the first backend (resetting `synced`)
    // before installing the second. The second answers slowly, so its install is
    // observable while `synced` is still false.
    let mut seen = handler.state.sync.subscribe();
    ctx.set_client(Some(second));
    let installed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let current = seen.borrow_and_update().clone();
            if current
                .as_ref()
                .is_some_and(|backend| !Arc::ptr_eq(backend, &before))
            {
                return;
            }
            seen.changed().await.expect("sync slot change");
        }
    })
    .await;
    assert!(installed.is_ok(), "second backend never installed");
    assert!(
        !handler.state.synced.borrow().answered,
        "new backend installed but not yet answered: synced must be reset"
    );

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));
    let after = handler.state.sync.borrow().clone().expect("second backend");
    assert!(!Arc::ptr_eq(&before, &after));
    assert!(handler.state.synced.borrow().answered);
}

/// The query pairs of every recorded classic `/sync` request, in arrival order.
type RecordedQueries = Arc<std::sync::Mutex<Vec<Vec<(String, String)>>>>;

/// Records the query of every classic `/sync` request and answers with an empty
/// sync after `delay`.
struct ClassicSyncAnswer {
    queries: RecordedQueries,
    next_batch: Arc<std::sync::atomic::AtomicU64>,
    delay: Duration,
}

impl wiremock::Respond for ClassicSyncAnswer {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        self.queries.lock().unwrap().push(
            request
                .url
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect(),
        );
        let next = self
            .next_batch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let mut template = ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "next_batch": format!("tok-{next}"),
        }));
        if !self.delay.is_zero() {
            template = template.set_delay(self.delay);
        }
        template
    }
}

/// A client on a mock server without sliding sync: `/versions` answers plainly
/// and `/sync` is answered by the recorder. The server must stay alive as long
/// as the client is used. Returns the recorded queries alongside.
async fn classic_sync_client(delay: Duration) -> (MatrixMockServer, Client, RecordedQueries) {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    let queries = Arc::new(std::sync::Mutex::new(Vec::new()));
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/sync$"))
        .respond_with(ClassicSyncAnswer {
            queries: Arc::clone(&queries),
            next_batch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            delay,
        })
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;
    (server, client, queries)
}

#[tokio::test]
async fn classic_client_publishes_connecting_then_running() {
    let (_server, client, _queries) = classic_sync_client(Duration::from_secs(1)).await;
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let state = RoomsState::default();
    let connecting = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Connecting));
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));
    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));

    start(&state, &ctx).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == connecting).await;
    assert_eq!(got, Some(connecting));
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));

    let backend = state.sync.borrow().clone().expect("installed backend");
    assert_eq!(backend.mode(), SyncMode::Classic);
    assert!(state.synced.borrow().answered);

    stop(&state, &ctx).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));
    assert!(state.sync.borrow().is_none());
}

#[tokio::test]
async fn switch_to_classic_first_request_carries_no_since() {
    let (_server, client, queries) = classic_sync_client(Duration::ZERO).await;
    client
        .state_store()
        .set_custom_value(b"lattice.sync_mode", b"sliding".to_vec())
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (events, mut rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let state = RoomsState::default();
    let running = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running));
    let idle = Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle));

    start(&state, &ctx).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == running).await;
    assert_eq!(got, Some(running));

    stop(&state, &ctx).await;
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| *evt == idle).await;
    assert_eq!(got, Some(idle));

    let queries = queries.lock().unwrap().clone();
    let first = queries.first().expect("a classic /sync request");
    assert!(
        first.iter().all(|(key, _)| key != "since"),
        "first hit must carry no since: {first:?}"
    );
    let timeout = first
        .iter()
        .find(|(key, _)| key == "timeout")
        .map(|(_, value)| value.as_str());
    assert_eq!(timeout, Some("300000"));
}
