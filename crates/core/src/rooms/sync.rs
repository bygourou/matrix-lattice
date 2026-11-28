//! 2.1 Sync service: builds and starts the `SyncService`, publishes its state, and
//! restarts it after an error with a capped exponential backoff.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedRoomId, RoomId as SdkRoomId};
use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::watch;
use tokio::time::{Instant, sleep};

use super::{RoomsError, RoomsState};
use crate::api::rooms::SyncStatus;
use crate::api::{Area, ErrorKind, Event, RoomsEvt};
use crate::ctx::CoreCtx;

/// Delay before the first retry of a failed sync.
const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
/// Longest delay between two retries.
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// A sync that ran this long before failing was healthy: its retry starts again from
/// [`INITIAL_BACKOFF`]. Shorter runs do not reset the backoff, because `start()` reports
/// `Running` at once, before the first failure of a retry loop shows up.
const STABLE_AFTER: Duration = Duration::from_secs(60);

/// Builds and starts the `SyncService` and publishes its state as `RoomsEvt::SyncState`.
pub(super) async fn start(state: &RoomsState, ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        ctx.error(Area::Rooms, None, ErrorKind::Auth);
        return;
    };
    start_with(state, ctx, client).await;
}

/// [`start`] for a client already in hand: the watcher passes the client it just saw, so a
/// logout in between cannot turn into an `Auth` error.
async fn start_with(state: &RoomsState, ctx: &CoreCtx, client: Client) {
    if state.sync.borrow().is_some() {
        return;
    }
    let stops_before_build = state.stops.load(Ordering::SeqCst);
    let service = match SyncService::builder(client).build().await {
        Ok(service) => Arc::new(service),
        Err(err) => {
            ctx.error(Area::Rooms, None, RoomsError::Sdk(err.to_string()).kind());
            return;
        }
    };
    // Another StartSync may have installed a service during the build, and a StopSync may
    // have arrived during it. Install only if neither happened. The check runs under the
    // watch lock, and `stop` bumps the counter before taking that lock: a stop that comes
    // after this install takes the service out and stops it. The receiver is taken first,
    // so the watcher sees that replacement.
    let current = state.sync.subscribe();
    let installed = state.sync.send_if_modified(|slot| {
        let stops_now = state.stops.load(Ordering::SeqCst);
        if !may_install(slot.is_some(), stops_before_build, stops_now) {
            return false;
        }
        *slot = Some(service.clone());
        true
    });
    if !installed {
        return;
    }
    // The watcher is registered before `start()` awaits: a `stop` during that await aborts it,
    // and a later `start` registers its own watcher in its place.
    let states = service.state();
    let task = tokio::spawn(watch_states(
        Arc::clone(&service),
        states,
        current,
        ctx.clone(),
    ));
    ctx.replace_task(SYNC_STATE_TASK, task.abort_handle());
    service.start().await;
}

/// Key of the task that publishes the sync state, in the core's task registry.
const SYNC_STATE_TASK: &str = "rooms.sync_state";

/// Whether a service built since the stop counter read `stops_before` may be installed:
/// the slot is empty and no `StopSync` arrived since.
fn may_install(occupied: bool, stops_before: u64, stops_now: u64) -> bool {
    !occupied && stops_before == stops_now
}

/// Stops the `SyncService` and emits `SyncStatus::Idle`.
pub(super) async fn stop(state: &RoomsState, ctx: &CoreCtx) {
    state.stops.fetch_add(1, Ordering::SeqCst);
    if let Some(service) = state.sync.send_replace(None) {
        ctx.abort_task(SYNC_STATE_TASK);
        service.stop().await;
    }
    publish(ctx, SyncStatus::Idle);
}

/// Runs sync while a client exists: starts it when one appears, stops it when it goes.
/// Acts on the current value first, then on every change. Without a client it only stops,
/// so it never reports the `Auth` error that an explicit `StartSync` reports.
///
/// Every change to a client replaces the service: the watch channel cannot tell a coalesced
/// `None` then `Some(b)` from `Some(a)` then `Some(b)`, so a new `Some` always stops the old
/// service first. `set_client` is only called on login, restore and logout, so the restart
/// is rare.
pub(super) async fn watch_client(
    state: &RoomsState,
    ctx: &CoreCtx,
    mut changes: watch::Receiver<Option<Client>>,
) {
    let mut first = true;
    loop {
        // The borrow ends with this statement: the guard must not be held across an await.
        let current = changes.borrow_and_update().clone();
        match current {
            Some(client) => {
                if !first {
                    stop(state, ctx).await;
                }
                start_with(state, ctx, client).await;
            }
            None => stop(state, ctx).await,
        }
        first = false;
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Publishes every state of `service` until `stop` replaces it in `state.sync`. After an
/// error it waits, then starts the service again.
async fn watch_states(
    service: Arc<SyncService>,
    mut states: impl Stream<Item = State> + Unpin,
    mut current: watch::Receiver<Option<Arc<SyncService>>>,
    ctx: CoreCtx,
) {
    let mut backoff = INITIAL_BACKOFF;
    let mut running_since = None;
    loop {
        // Biased: once `stop` has replaced the service, its Idle state must not be published here.
        let state = tokio::select! {
            biased;
            () = replaced(&mut current, &service) => return,
            next = states.next() => match next {
                Some(state) => state,
                None => return,
            },
        };
        match state {
            State::Idle | State::Terminated => publish(&ctx, SyncStatus::Idle),
            State::Running => {
                running_since = Some(Instant::now());
                publish(&ctx, SyncStatus::Running);
            }
            State::Offline => publish(&ctx, SyncStatus::Offline),
            State::Error(err) => {
                if running_since
                    .take()
                    .is_some_and(|since: Instant| since.elapsed() >= STABLE_AFTER)
                {
                    backoff = INITIAL_BACKOFF;
                }
                let delay = backoff;
                backoff = next_backoff(delay);
                publish(
                    &ctx,
                    SyncStatus::Error {
                        message: err.to_string(),
                        retry_in_ms: Some(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX)),
                    },
                );
                tokio::select! {
                    biased;
                    () = replaced(&mut current, &service) => return,
                    () = sleep(delay) => {}
                }
                service.start().await;
            }
        }
    }
}

/// Resolves once `current` no longer holds `service`, that is once `stop` took it out.
async fn replaced(
    current: &mut watch::Receiver<Option<Arc<SyncService>>>,
    service: &Arc<SyncService>,
) {
    loop {
        if current.changed().await.is_err() {
            return;
        }
        let still_current = current
            .borrow_and_update()
            .as_ref()
            .is_some_and(|installed| Arc::ptr_eq(installed, service));
        if !still_current {
            return;
        }
    }
}

/// Key of the task that subscribes the rooms on screen, in the core's task registry.
pub(super) const SUBSCRIBE_TASK: &str = "rooms.subscriptions";

/// Keeps the sliding sync room subscriptions equal to the rooms whose timeline runs
/// (`CoreCtx::timeline_rooms`), on each running sync service. The server sends the receipts of a
/// room only while it is subscribed (the receipts extension is `AllSubscribed`), so without this
/// the read receipts of the open room never arrive.
pub(super) async fn follow_timeline_rooms(state: &RoomsState, ctx: &CoreCtx) {
    let mut rooms = ctx.timeline_rooms();
    let mut services = state.sync.subscribe();
    loop {
        let service = services.borrow_and_update().clone();
        let wanted: Vec<OwnedRoomId> = rooms
            .borrow_and_update()
            .iter()
            .filter_map(|room| OwnedRoomId::try_from(room.as_str()).ok())
            .collect();
        if let Some(service) = service {
            let refs: Vec<&SdkRoomId> = wanted.iter().map(AsRef::as_ref).collect();
            service
                .room_list_service()
                .set_room_subscriptions(&refs)
                .await;
        }
        let changed = tokio::select! {
            result = rooms.changed() => result,
            result = services.changed() => result,
        };
        if changed.is_err() {
            return;
        }
    }
}

/// The delay after `prev`: doubles, capped at [`MAX_BACKOFF`].
fn next_backoff(prev: Duration) -> Duration {
    prev.saturating_mul(2).min(MAX_BACKOFF)
}

fn publish(ctx: &CoreCtx, status: SyncStatus) {
    ctx.emit(Event::Rooms(RoomsEvt::SyncState(status)));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::api::client::sync::sync_events::v5;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{RequestId, RoomsCmd};
    use crate::ctx::AreaHandler;
    use crate::rooms::RoomsHandler;
    use crate::test_util::{self, await_event};

    #[test]
    fn backoff_doubles_up_to_cap() {
        let delays: Vec<u64> =
            std::iter::successors(Some(INITIAL_BACKOFF), |prev| Some(next_backoff(*prev)))
                .take(8)
                .map(|delay| delay.as_secs())
                .collect();

        assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60]);
    }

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
}
