//! Sync lifecycle: builds and installs the backend for the current client, stops it on
//! logout or `StopSync`, restarts the client watcher, and publishes the sync status.
//! Backend-neutral setup (the event cache subscription) runs here, before any backend
//! starts, so a future classic backend finds the same ground the sliding one does.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use tokio::sync::watch;

use super::super::{RoomsError, RoomsState};
use super::backend::{Phase, SyncBackend, SyncMode};
use super::classic::ClassicBackend;
use super::mode;
use super::sliding::SlidingBackend;
use super::supervisor::{self, Report};
use crate::api::rooms::SyncStatus;
use crate::api::{Area, ErrorKind, Event, RoomsEvt};
use crate::ctx::CoreCtx;

/// Builds and starts the backend for the current client and publishes its state as
/// `RoomsEvt::SyncState` (through the supervisor task).
pub(in crate::rooms) async fn start(state: &RoomsState, ctx: &CoreCtx) {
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
    // Both backends rely on the event cache for latest events, unread counts and search. Since
    // matrix-sdk 0.20 it runs from the client's creation (no subscribe step); it is only missing
    // if the client was built without it, which Lattice never does.
    if client.event_cache().is_none() {
        reset_synced(state);
        ctx.error(
            Area::Rooms,
            None,
            RoomsError::Sdk("event cache disabled".to_owned()).kind(),
        );
        return;
    }
    // The transport is chosen at every start (see `mode::detect`): sliding sync
    // when the server advertises it, classic `/sync` on older servers.
    let detected = mode::detect(&client).await;
    let backend = match detected.mode {
        SyncMode::Sliding => match SlidingBackend::new(client.clone()).await {
            Ok(sliding) => Arc::new(SyncBackend::Sliding(sliding)),
            Err(err) => {
                reset_synced(state);
                ctx.error(Area::Rooms, None, RoomsError::Sdk(err.to_string()).kind());
                return;
            }
        },
        SyncMode::Classic => Arc::new(SyncBackend::Classic(ClassicBackend::new(
            client.clone(),
            detected.start_without_token,
        ))),
    };
    tracing::info!(mode = ?backend.mode(), "sync: starting backend");
    // Another StartSync may have installed a backend during the build, and a StopSync may
    // have arrived during it. Install only if neither happened. The check runs under the
    // watch lock, and `stop` bumps the counter before taking that lock: a stop that comes
    // after this install takes the backend out and stops it. The receiver is taken first,
    // so the watcher sees that replacement.
    let current = state.sync.subscribe();
    let installed = state.sync.send_if_modified(|slot| {
        let stops_now = state.stops.load(Ordering::SeqCst);
        if !may_install(slot.is_some(), stops_before_build, stops_now) {
            return false;
        }
        *slot = Some(Arc::clone(&backend));
        true
    });
    if !installed {
        return;
    }
    // A new client has not answered yet: `synced` stays false until its first response
    // (the watcher task sets it), and a replacement never inherits the old client's.
    reset_synced(state);
    let generation = state.synced.borrow().generation;
    let synced = SyncedFlag {
        flag: state.synced.clone(),
        generation,
    };
    // The watcher is registered before `start()` awaits: a `stop` during that await aborts it,
    // and a later `start` registers its own watcher in its place.
    let phases = backend.phases();
    let beats = backend.responses();
    let task = tokio::spawn(watch_states(
        Arc::clone(&backend),
        client.clone(),
        phases,
        beats,
        synced,
        current,
        ctx.clone(),
    ));
    ctx.replace_task(SYNC_STATE_TASK, task.abort_handle());
    // The quiet unread backfill for this client (see `rooms::unread_backfill`):
    // it waits for `synced` itself, ends when this backend is replaced, and
    // `stop` aborts it outright. Registered before `start()` awaits, like the
    // watcher above.
    let backfill_current = state.sync.subscribe();
    let backfill_backend = Arc::clone(&backend);
    let backfill = tokio::spawn(super::super::unread_backfill::run(
        client,
        state.synced.subscribe(),
        async move {
            let mut current = backfill_current;
            replaced(&mut current, &backfill_backend).await;
        },
    ));
    ctx.replace_task(UNREAD_BACKFILL_TASK, backfill.abort_handle());
    backend.start().await;
}

/// Key of the task that publishes the sync state, in the core's task registry.
const SYNC_STATE_TASK: &str = "rooms.sync_state";

/// Key of the task that backfills unread counts, in the core's task registry.
const UNREAD_BACKFILL_TASK: &str = "rooms.unread_backfill";

/// Whether a backend built since the stop counter read `stops_before` may be installed:
/// the slot is empty and no `StopSync` arrived since.
fn may_install(occupied: bool, stops_before: u64, stops_now: u64) -> bool {
    !occupied && stops_before == stops_now
}

/// Stops the installed backend and emits `SyncStatus::Idle`. Resets `synced`: whatever
/// the stopped client answered no longer counts for the next one.
pub(in crate::rooms) async fn stop(state: &RoomsState, ctx: &CoreCtx) {
    state.stops.fetch_add(1, Ordering::SeqCst);
    let backend = state.sync.send_replace(None);
    reset_synced(state);
    if let Some(backend) = backend {
        ctx.abort_task(SYNC_STATE_TASK);
        ctx.abort_task(UNREAD_BACKFILL_TASK);
        backend.stop().await;
    }
    publish(ctx, SyncStatus::Idle);
}

/// Bumps the generation of `synced` and clears `answered` together, under the watch lock: a
/// watcher tap either sets the flag before this reset (and is overwritten) or sees the new
/// generation and leaves it clear. No stale watcher can resurrect the previous client's
/// answer, and a consumer that missed a coalesced reset still sees the new generation.
fn reset_synced(state: &RoomsState) {
    state.synced.send_modify(|synced| {
        synced.generation = synced.generation.wrapping_add(1);
        synced.answered = false;
    });
}

/// Runs sync while a client exists: starts it when one appears, stops it when it goes.
/// Acts on the current value first, then on every change. Without a client it only stops,
/// so it never reports the `Auth` error that an explicit `StartSync` reports.
///
/// Every change to a client replaces the backend: the watch channel cannot tell a coalesced
/// `None` then `Some(b)` from `Some(a)` then `Some(b)`, so a new `Some` always stops the old
/// backend first. `set_client` is only called on login, restore and logout, so the restart
/// is rare.
pub(in crate::rooms) async fn watch_client(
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

/// The `synced` state as one backend's watcher holds it: the sender and this backend's
/// generation. `flip` sets `answered` only while the generation still matches (the check runs
/// inside the watch lock, see `reset_synced`), so a stopped backend's late beat cannot set a
/// reset generation's flag.
#[derive(Clone)]
struct SyncedFlag {
    flag: watch::Sender<super::super::Synced>,
    generation: u64,
}

impl SyncedFlag {
    fn flip(&self) {
        self.flag.send_if_modified(|synced| {
            if synced.answered || synced.generation != self.generation {
                false
            } else {
                synced.answered = true;
                true
            }
        });
    }
}

/// Publishes every phase of `backend` until `stop` replaces it in `state.sync`, and watches the
/// sync responses (see [`supervisor::run_status`]). After an error it waits, then starts the
/// backend again. Sets `synced` on the first response of this client: the tap below flips it
/// before the supervisor consumes the beat, so `synced` is already true when `Running` shows.
/// The tap sets it only while `generation` still matches the state's (see `reset_synced`).
async fn watch_states(
    backend: Arc<SyncBackend>,
    client: Client,
    phases: impl Stream<Item = Phase> + Unpin + Send,
    beats: impl Stream<Item = ()> + Unpin + Send,
    synced: SyncedFlag,
    mut current: watch::Receiver<Option<Arc<SyncBackend>>>,
    ctx: CoreCtx,
) {
    let beats = beats.inspect(move |_| synced.flip());
    let gone = replaced(&mut current, &backend);
    let restart = || {
        let backend = Arc::clone(&backend);
        async move { backend.start().await }
    };
    supervisor::run_status(
        phases,
        beats,
        gone,
        restart,
        || supervisor::reachable(&client),
        |report| match report {
            Report::Status(status) => publish(&ctx, status),
            Report::Recovered => ctx.signal_server_recovered(),
        },
        supervisor::STALL_AFTER,
    )
    .await;
}

/// Resolves once `current` no longer holds `backend`, that is once `stop` took it out.
async fn replaced(
    current: &mut watch::Receiver<Option<Arc<SyncBackend>>>,
    backend: &Arc<SyncBackend>,
) {
    loop {
        if current.changed().await.is_err() {
            return;
        }
        let still_current = current
            .borrow_and_update()
            .as_ref()
            .is_some_and(|installed| Arc::ptr_eq(installed, backend));
        if !still_current {
            return;
        }
    }
}

fn publish(ctx: &CoreCtx, status: SyncStatus) {
    ctx.emit(Event::Rooms(RoomsEvt::SyncState(status)));
}

#[cfg(test)]
mod tests;
