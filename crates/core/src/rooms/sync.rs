//! 2.1 Sync service: builds and starts the `SyncService`, publishes its state, and
//! restarts it after an error with a capped exponential backoff. When the sync fails, a probe of
//! the homeserver tells an outage from a failed request without waiting for the SDK's retries.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::discovery::get_supported_versions;
use matrix_sdk::ruma::{OwnedRoomId, RoomId as SdkRoomId};
use matrix_sdk_ui::room_list_service::State as RoomListState;
use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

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
/// No sync response for this long is a stall. The server answers an idle long poll after 30 s
/// (the SDK's poll timeout, which `SyncService` does not let us change), so the margin covers a
/// slow network without flagging a healthy idle server.
const STALL_AFTER: Duration = Duration::from_secs(40);
/// A failure of the sync service (an error, or offline) is shown only when no response has
/// come this long after the first failure: the service restarts at once, and one slow or failed
/// request on a loaded machine is answered by the next one. A real outage shows this much later.
const CONFIRM_AFTER: Duration = Duration::from_secs(10);
/// While the sync is failing, the homeserver is probed this often (from the end of the last
/// probe).
const PROBE_EVERY: Duration = Duration::from_secs(2);
/// No sync response for this long also starts the probes, as a failure does. A cut network does not
/// end the long poll in flight (the server answers an idle one only after 30 s, see
/// [`STALL_AFTER`]), so the sync reports nothing for up to that long. A healthy idle account is
/// probed once per quiet stretch, and the answer ends the probing until the next response.
const SILENT_AFTER: Duration = Duration::from_secs(15);
/// A probe that has no answer after this long failed.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Probes failing for this long, without one answering, make the outage real: `Offline` is
/// published. Alone, a failed request or two is not: the next probe succeeds.
const OFFLINE_AFTER: Duration = CONFIRM_AFTER;
/// The stall timer firing this much later than it was set means the core's own runtime was
/// starved (a heavy build on the same machine): a response may be queued behind the timer.
const LATE_TIMER: Duration = Duration::from_secs(2);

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
    let service = match SyncService::builder(client.clone()).build().await {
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
        client,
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

/// What the sync service reports, reduced to what the status needs.
#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Idle,
    Running,
    Offline,
    Error(String),
}

fn phase(state: State) -> Phase {
    match state {
        State::Idle | State::Terminated => Phase::Idle,
        State::Running => Phase::Running,
        State::Offline => Phase::Offline,
        State::Error(err) => Phase::Error(err.to_string()),
    }
}

/// Publishes every state of `service` until `stop` replaces it in `state.sync`, and watches the
/// sync responses (see [`run_status`]). After an error it waits, then starts the service again.
async fn watch_states(
    service: Arc<SyncService>,
    client: Client,
    states: impl Stream<Item = State> + Unpin,
    mut current: watch::Receiver<Option<Arc<SyncService>>>,
    ctx: CoreCtx,
) {
    let phases = states.map(phase);
    let beats = responses(&service);
    let gone = replaced(&mut current, &service);
    let restart = || {
        let service = Arc::clone(&service);
        async move { service.start().await }
    };
    run_status(
        phases,
        beats,
        gone,
        restart,
        || reachable(&client),
        |status| publish(&ctx, status),
        STALL_AFTER,
    )
    .await;
}

/// Whether the homeserver answers `GET /_matrix/client/versions`: cheap, and needs no login.
/// One attempt, no retry: the caller probes again. Goes through the SDK's HTTP client, so the
/// proxy and certificates of the account apply.
async fn reachable(client: &Client) -> bool {
    let config = RequestConfig::new()
        .disable_retry()
        .timeout(PROBE_TIMEOUT)
        .skip_auth();
    client
        .send(get_supported_versions::Request::new())
        .with_request_config(config)
        .await
        .is_ok()
}

/// One item per successful sync response. The room list service sets its state after every
/// response (also an empty one, also when the state stays `Running`), and its subscriber wakes
/// on each set. The failure states are no response, and `Init` is the state before the first.
fn responses(service: &SyncService) -> impl Stream<Item = ()> + Unpin + use<> {
    let states = service.room_list_service().state();
    Box::pin(states.filter_map(|state| {
        std::future::ready(
            matches!(
                state,
                RoomListState::SettingUp | RoomListState::Recovering | RoomListState::Running
            )
            .then_some(()),
        )
    }))
}

/// Turns the service phases and the sync responses into published [`SyncStatus`]es:
/// the phases as they come, plus `Connecting` until the first response and `Stalled` when
/// `stall_after` passes after a response (or after a restart) without the next. A failure
/// (error or offline) is published only once it lasted [`CONFIRM_AFTER`] without a response (see
/// [`Health::suspect`]).
///
/// A failure, or [`SILENT_AFTER`] without a response, also starts the probe of the homeserver
/// (`probe`, every [`PROBE_EVERY`]): probes
/// failing for [`OFFLINE_AFTER`] publish `Offline`, without waiting for the retries of the SDK,
/// and the first probe that answers clears that `Offline` and restarts the sync at once (see
/// [`Health::probed`]). Runs until `gone` resolves. After an error it waits, then calls
/// `restart`.
async fn run_status<R: Future<Output = ()>, P: Future<Output = bool>>(
    mut phases: impl Stream<Item = Phase> + Unpin,
    mut beats: impl Stream<Item = ()> + Unpin,
    gone: impl Future<Output = ()>,
    restart: impl Fn() -> R,
    probe: impl Fn() -> P,
    emit: impl Fn(SyncStatus),
    stall_after: Duration,
) {
    tokio::pin!(gone);
    let mut backoff = INITIAL_BACKOFF;
    let mut running_since = None;
    let mut restart_at: Option<Instant> = None;
    let mut health = Health::new(stall_after);
    let mut beats_open = true;
    // The next probe is due at `next_probe`; one is in flight from the instant it holds.
    let mut next_probe: Option<Instant> = None;
    let mut in_flight: Option<InFlight<P>> = None;
    loop {
        if health.armed {
            if in_flight.is_none() && next_probe.is_none() {
                next_probe = Some(Instant::now());
            }
        } else {
            next_probe = None;
            in_flight = None;
        }
        let deadline = health.deadline;
        let confirm = health.confirm_at();
        let offline = health.offline_at();
        let silent = health.silent_deadline();
        let probe_due = next_probe.filter(|_| in_flight.is_none());
        // Biased: once `stop` has replaced the service, its Idle state must not be published
        // here. A phase comes before a response: `Running` is set before the request is sent.
        let status = tokio::select! {
            biased;
            () = &mut gone => return,
            next = phases.next() => match next {
                Some(phase) => match phase {
                    Phase::Idle => {
                        restart_at = None;
                        Some(health.down(SyncStatus::Idle))
                    }
                    Phase::Running => {
                        running_since = Some(Instant::now());
                        health.running(Instant::now())
                    }
                    Phase::Offline => health.suspect(SyncStatus::Offline, Instant::now()),
                    Phase::Error(message) => {
                        if running_since
                            .take()
                            .is_some_and(|since: Instant| since.elapsed() >= STABLE_AFTER)
                        {
                            backoff = INITIAL_BACKOFF;
                        }
                        let delay = backoff;
                        backoff = next_backoff(delay);
                        restart_at = Some(Instant::now() + delay);
                        health.suspect(
                            SyncStatus::Error {
                                message,
                                retry_in_ms: Some(
                                    u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                                ),
                            },
                            Instant::now(),
                        )
                    }
                },
                None => return,
            },
            beat = beats.next(), if beats_open => {
                if beat.is_none() {
                    beats_open = false;
                }
                health.beat(Instant::now())
            }
            () = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                health.stalled(Instant::now())
            }
            () = sleep_until(confirm.unwrap_or_else(Instant::now)), if confirm.is_some() => {
                health.confirm()
            }
            () = sleep_until(offline.unwrap_or_else(Instant::now)), if offline.is_some() => {
                tracing::info!("sync: the homeserver did not answer the probes: offline");
                health.offline()
            }
            () = sleep_until(silent.unwrap_or_else(Instant::now)), if silent.is_some() => {
                health.silent();
                None
            }
            () = sleep_until(probe_due.unwrap_or_else(Instant::now)), if probe_due.is_some() => {
                next_probe = None;
                in_flight = Some(InFlight { started: Instant::now(), probe: Box::pin(probe()) });
                None
            }
            (started, answered) = probe_result(&mut in_flight), if in_flight.is_some() => {
                in_flight = None;
                next_probe = Some(Instant::now() + PROBE_EVERY);
                let (status, back) = health.probed(answered, started, Instant::now());
                if back {
                    // The outage is over: no need to wait for the backoff of the retry.
                    tracing::info!("sync: the homeserver answers again, restarting the sync");
                    restart_at = None;
                    backoff = INITIAL_BACKOFF;
                    restart().await;
                }
                status
            }
            () = sleep_until(restart_at.unwrap_or_else(Instant::now)), if restart_at.is_some() => {
                restart_at = None;
                restart().await;
                None
            }
        };
        if let Some(status) = status {
            emit(status);
        }
    }
}

/// A probe running, and when it started.
struct InFlight<P> {
    started: Instant,
    probe: Pin<Box<P>>,
}

/// The answer of the probe in flight, with its start; never resolves when none runs.
async fn probe_result<P: Future<Output = bool>>(
    in_flight: &mut Option<InFlight<P>>,
) -> (Instant, bool) {
    match in_flight {
        Some(running) => (running.started, running.probe.as_mut().await),
        None => std::future::pending().await,
    }
}

/// What the sync responses say about the connection, as the status to publish.
struct Health {
    stall_after: Duration,
    /// A response arrived since the watcher started.
    responded: bool,
    /// The last status published, to publish a change only.
    last: Option<SyncStatus>,
    /// When the stall is reported, if no response comes before: `stall_after` after the last
    /// response, or after the service (re)started once it has responded.
    deadline: Option<Instant>,
    /// The stall timer was found late once since the last response, and given one more window.
    deferred: bool,
    /// A failure not published yet: the latest status of it, and when the first one was seen. It
    /// is published at `since + CONFIRM_AFTER`, unless a response comes first.
    suspected: Option<(SyncStatus, Instant)>,
    /// A failure is being probed: set by [`Health::suspect`], ended by a response, a probe that
    /// answers, or a stop.
    armed: bool,
    /// When the probes that have failed since the last answer began to fail.
    probe_failing: Option<Instant>,
    /// A probe answered after `Offline`: the server is back, but no sync response yet.
    reconnecting: bool,
    /// When the silence since the last response starts the probes ([`SILENT_AFTER`]).
    silent_at: Option<Instant>,
}

impl Health {
    fn new(stall_after: Duration) -> Self {
        Self {
            stall_after,
            responded: false,
            last: None,
            deadline: None,
            deferred: false,
            suspected: None,
            armed: false,
            probe_failing: None,
            reconnecting: false,
            silent_at: None,
        }
    }

    /// Publishes `status` unless it is the last one published.
    fn show(&mut self, status: SyncStatus) -> Option<SyncStatus> {
        if self.last.as_ref() == Some(&status) {
            return None;
        }
        self.last = Some(status.clone());
        Some(status)
    }

    /// The service is running. A degraded status stays until a response proves the way back.
    fn running(&mut self, now: Instant) -> Option<SyncStatus> {
        self.deadline = self.responded.then(|| now + self.stall_after);
        if self.last.as_ref().is_some_and(SyncStatus::is_degraded) {
            return None;
        }
        self.show(if self.responded && !self.reconnecting {
            SyncStatus::Running
        } else {
            SyncStatus::Connecting
        })
    }

    /// A sync response arrived: the server answers, so any failure not published yet was
    /// transient and is forgotten.
    fn beat(&mut self, now: Instant) -> Option<SyncStatus> {
        self.responded = true;
        self.deferred = false;
        self.suspected = None;
        self.armed = false;
        self.probe_failing = None;
        self.reconnecting = false;
        self.silent_at = Some(now + SILENT_AFTER);
        self.deadline = Some(now + self.stall_after);
        self.show(SyncStatus::Running)
    }

    /// No response for `stall_after`. A timer that fires long after its deadline says the
    /// runtime was starved, not the server silent: a response may be waiting behind the timer,
    /// so the stall is judged once more after [`CONFIRM_AFTER`], and published only then.
    fn stalled(&mut self, now: Instant) -> Option<SyncStatus> {
        // The probes found the server unreachable: that is more than a stall, and stays shown.
        if self.armed && self.last == Some(SyncStatus::Offline) {
            self.deadline = None;
            return None;
        }
        let late = self
            .deadline
            .is_some_and(|deadline| now.saturating_duration_since(deadline) > LATE_TIMER);
        if late && !self.deferred {
            self.deferred = true;
            self.deadline = Some(now + CONFIRM_AFTER);
            return None;
        }
        self.deadline = None;
        self.show(SyncStatus::Stalled)
    }

    /// The service failed or went offline. Nothing is published yet: the service restarts, and
    /// the next response shows the failure was one request's. The failure is published by
    /// [`Health::confirm`] when it lasted [`CONFIRM_AFTER`] from the first one (a later failure
    /// of the retries does not restart the count, or a real outage would never show). When a
    /// failure is already shown, the new one replaces it at once. No stall is reported meanwhile.
    fn suspect(&mut self, status: SyncStatus, now: Instant) -> Option<SyncStatus> {
        self.deadline = None;
        self.armed = true;
        self.silent_at = None;
        // The probes already proved the outage: the error of a retry says nothing new.
        if self.probe_failing.is_some() && self.last == Some(SyncStatus::Offline) {
            return None;
        }
        if self.last.as_ref().is_some_and(SyncStatus::is_degraded) {
            self.suspected = None;
            return self.show(status);
        }
        let since = self.suspected.as_ref().map_or(now, |(_, since)| *since);
        self.suspected = Some((status, since));
        None
    }

    /// When the failure suspected is published, if no response comes before.
    fn confirm_at(&self) -> Option<Instant> {
        self.suspected
            .as_ref()
            .map(|(_, since)| *since + CONFIRM_AFTER)
    }

    /// The failure suspected lasted: publishes it, unless the probes are failing: they decide
    /// then ([`Health::offline`]), and the outage is shown as such, not as the error of one
    /// request.
    fn confirm(&mut self) -> Option<SyncStatus> {
        let (status, _) = self.suspected.take()?;
        if self.probe_failing.is_some() {
            return None;
        }
        self.show(status)
    }

    /// When the silence since the last response starts the probes.
    fn silent_deadline(&self) -> Option<Instant> {
        self.silent_at
    }

    /// No response for [`SILENT_AFTER`]: probes the server, as a failure of the sync does.
    fn silent(&mut self) {
        self.silent_at = None;
        self.armed = true;
    }

    /// When the probes that fail have failed long enough to publish `Offline`.
    fn offline_at(&self) -> Option<Instant> {
        if !self.armed || self.last == Some(SyncStatus::Offline) {
            return None;
        }
        self.probe_failing.map(|since| since + OFFLINE_AFTER)
    }

    /// The probes failed for [`OFFLINE_AFTER`] without an answer: the homeserver cannot be
    /// reached. Replaces a failure shown or suspected.
    fn offline(&mut self) -> Option<SyncStatus> {
        self.suspected = None;
        self.deadline = None;
        self.show(SyncStatus::Offline)
    }

    /// A probe that began at `started` ended at `now`. Returns the status to publish, and
    /// whether the homeserver is back after failing (the sync is to be restarted at once).
    /// An answer clears `Offline` (as `Connecting`: the server answers, the sync not yet) and
    /// ends the probing. A failure of the sync that the server answers (an error, a stall)
    /// is not touched by it: only a sync response clears that.
    fn probed(
        &mut self,
        answered: bool,
        started: Instant,
        now: Instant,
    ) -> (Option<SyncStatus>, bool) {
        if !self.armed {
            return (None, false);
        }
        if !answered {
            self.probe_failing.get_or_insert(started);
            return (None, false);
        }
        let back = self.probe_failing.take().is_some();
        self.armed = false;
        if self.last != Some(SyncStatus::Offline) {
            return (None, back);
        }
        self.reconnecting = true;
        self.suspected = None;
        self.deadline = self.responded.then(|| now + self.stall_after);
        (self.show(SyncStatus::Connecting), back)
    }

    /// The service stopped: `status` replaces whatever was shown, and nothing pending is
    /// published, nor any stall reported, until it runs again.
    fn down(&mut self, status: SyncStatus) -> SyncStatus {
        self.deadline = None;
        self.suspected = None;
        self.armed = false;
        self.probe_failing = None;
        self.reconnecting = false;
        self.silent_at = None;
        self.last = Some(status.clone());
        status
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

    /// The inputs and outputs of a [`run_status`] task driven by hand.
    struct Harness {
        phases: tokio::sync::mpsc::UnboundedSender<Phase>,
        beats: tokio::sync::mpsc::UnboundedSender<()>,
        statuses: tokio::sync::mpsc::UnboundedReceiver<SyncStatus>,
        restarts: Arc<std::sync::atomic::AtomicUsize>,
        /// Whether the fake homeserver answers the probes, and how many were sent.
        up: Arc<std::sync::atomic::AtomicBool>,
        probes: Arc<std::sync::atomic::AtomicUsize>,
        gone: Option<tokio::sync::oneshot::Sender<()>>,
        task: tokio::task::JoinHandle<()>,
    }

    fn from_channel<T: Send + 'static>(
        rx: tokio::sync::mpsc::UnboundedReceiver<T>,
    ) -> impl Stream<Item = T> + Unpin {
        Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }

    fn harness() -> Harness {
        let (phases, phases_rx) = tokio::sync::mpsc::unbounded_channel();
        let (beats, beats_rx) = tokio::sync::mpsc::unbounded_channel();
        let (out, statuses) = tokio::sync::mpsc::unbounded_channel();
        let (gone, gone_rx) = tokio::sync::oneshot::channel::<()>();
        let restarts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&restarts);
        let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (answers, sent) = (Arc::clone(&up), Arc::clone(&probes));
        let task = tokio::spawn(run_status(
            from_channel(phases_rx),
            from_channel(beats_rx),
            async move {
                let _ = gone_rx.await;
            },
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
                std::future::ready(())
            },
            move || {
                sent.fetch_add(1, Ordering::SeqCst);
                std::future::ready(answers.load(Ordering::SeqCst))
            },
            move |status| {
                let _ = out.send(status);
            },
            STALL_AFTER,
        ));
        Harness {
            phases,
            beats,
            statuses,
            restarts,
            up,
            probes,
            gone: Some(gone),
            task,
        }
    }

    impl Harness {
        /// The next status. With paused time, the clock jumps to it when everything idles.
        async fn next(&mut self) -> SyncStatus {
            self.statuses.recv().await.expect("status")
        }

        /// Lets the task run, then reports whether it published something.
        async fn quiet(&mut self) -> bool {
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
            self.statuses.try_recv().is_err()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stall_is_published_after_the_silence_and_cleared_by_the_next_response() {
        let mut h = harness();

        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        // A response inside the window moves the deadline, and publishes nothing.
        tokio::time::advance(STALL_AFTER - Duration::from_secs(1)).await;
        h.beats.send(()).unwrap();
        assert!(h.quiet().await);

        let silent_since = Instant::now();
        assert_eq!(h.next().await, SyncStatus::Stalled);
        assert_eq!(silent_since.elapsed(), STALL_AFTER);
        // Reported once, not again.
        tokio::time::advance(STALL_AFTER * 3).await;
        assert!(h.quiet().await);

        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn no_stall_before_the_first_response_only_connecting() {
        let mut h = harness();

        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        tokio::time::advance(STALL_AFTER * 10).await;

        // A slow first sync is not an outage: still waiting, nothing more published.
        assert!(h.quiet().await);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn error_restarts_after_the_backoff_and_degraded_stays_until_a_response() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        h.phases.send(Phase::Error("boom".to_owned())).unwrap();
        let failed = Instant::now();
        assert!(h.quiet().await);
        // The restart waits for the backoff, and the idle watchdog does not fire meanwhile.
        tokio::time::advance(INITIAL_BACKOFF + Duration::from_millis(1)).await;
        assert!(h.quiet().await);
        assert!(failed.elapsed() >= INITIAL_BACKOFF);
        assert_eq!(h.restarts.load(Ordering::SeqCst), 1);

        // Running again says nothing about the server: the failure is not cleared by it.
        h.phases.send(Phase::Running).unwrap();
        assert!(h.quiet().await);
        // No response for CONFIRM_AFTER since the first failure: the outage is real.
        assert_eq!(
            h.next().await,
            SyncStatus::Error {
                message: "boom".to_owned(),
                retry_in_ms: Some(1_000),
            }
        );
        assert_eq!(failed.elapsed(), CONFIRM_AFTER);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_answered_in_time_is_never_published() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        // One failed request: the service restarts and the next response comes.
        h.phases.send(Phase::Error("timeout".to_owned())).unwrap();
        assert!(h.quiet().await);
        tokio::time::advance(INITIAL_BACKOFF + Duration::from_millis(1)).await;
        h.phases.send(Phase::Running).unwrap();
        tokio::time::advance(CONFIRM_AFTER - Duration::from_secs(2)).await;
        assert!(h.quiet().await);
        h.beats.send(()).unwrap();
        assert!(h.quiet().await);

        // The failure is forgotten: it is not published later, nor does it hide a new one.
        tokio::time::advance(CONFIRM_AFTER * 2).await;
        h.beats.send(()).unwrap();
        assert!(h.quiet().await);
        h.phases.send(Phase::Offline).unwrap();
        let failed = Instant::now();
        assert!(h.quiet().await);
        assert_eq!(h.next().await, SyncStatus::Offline);
        assert_eq!(failed.elapsed(), CONFIRM_AFTER);
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_failures_of_a_real_outage_are_published_once_from_the_first() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        let first = Instant::now();
        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        assert!(h.quiet().await);
        // Each retry runs and fails again: the count does not start over.
        for _ in 0..3 {
            tokio::time::advance(Duration::from_secs(2)).await;
            h.phases.send(Phase::Running).unwrap();
            h.phases.send(Phase::Error("down".to_owned())).unwrap();
            assert!(h.quiet().await);
        }
        assert!(matches!(h.next().await, SyncStatus::Error { .. }));
        assert_eq!(first.elapsed(), CONFIRM_AFTER);
    }

    impl Harness {
        /// The sync runs and has answered once.
        async fn healthy(&mut self) {
            self.phases.send(Phase::Running).unwrap();
            assert_eq!(self.next().await, SyncStatus::Connecting);
            self.beats.send(()).unwrap();
            assert_eq!(self.next().await, SyncStatus::Running);
        }

        /// Lets `d` pass in steps of at most a second, the task running in between (a single
        /// `advance` would let it see the end of the interval only).
        async fn pass(&mut self, d: Duration) {
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
            let end = Instant::now() + d;
            while Instant::now() < end {
                tokio::time::advance((end - Instant::now()).min(Duration::from_secs(1))).await;
                for _ in 0..8 {
                    tokio::task::yield_now().await;
                }
            }
        }

        fn probes_sent(&self) -> usize {
            self.probes.load(Ordering::SeqCst)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn offline_is_published_after_ten_seconds_of_failed_probes_and_cleared_by_the_first_answer()
     {
        let mut h = harness();
        h.healthy().await;

        h.up.store(false, Ordering::SeqCst);
        let cut = Instant::now();
        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        // Nothing for 9 s: the first probes fail, and a failure is not shown yet.
        h.pass(OFFLINE_AFTER - Duration::from_secs(1)).await;
        assert!(h.quiet().await);
        assert_eq!(h.next().await, SyncStatus::Offline);
        assert_eq!(cut.elapsed(), OFFLINE_AFTER);
        // Shown once, not again, while the probes keep failing.
        h.pass(Duration::from_secs(30)).await;
        assert!(h.quiet().await);

        // The server is back: the next probe clears it, long before any retry of the sync.
        h.up.store(true, Ordering::SeqCst);
        let back = Instant::now();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        assert!(back.elapsed() <= PROBE_EVERY);
        // Only a sync response says the sync works again.
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn an_outage_that_ends_before_ten_seconds_never_flashes() {
        let mut h = harness();
        h.healthy().await;

        h.up.store(false, Ordering::SeqCst);
        h.phases.send(Phase::Error("blip".to_owned())).unwrap();
        h.pass(OFFLINE_AFTER - Duration::from_secs(4)).await;
        assert!(h.quiet().await);
        h.up.store(true, Ordering::SeqCst);
        h.pass(PROBE_EVERY + Duration::from_millis(1)).await;
        h.beats.send(()).unwrap();
        assert!(h.quiet().await);

        // Nothing is published later, and the probing stopped with the answer: the only probe
        // left is the one of the quiet stretch after the response.
        let sent = h.probes_sent();
        h.pass(OFFLINE_AFTER * 3).await;
        assert!(h.quiet().await);
        assert_eq!(h.probes_sent(), sent + 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_healthy_sync_is_probed_once_per_quiet_stretch_and_publishes_nothing() {
        let mut h = harness();
        h.healthy().await;
        let sent = h.probes_sent();

        // An idle long poll: nothing for 30 s. One probe, at 15 s, which answers.
        h.pass(SILENT_AFTER - Duration::from_secs(1)).await;
        assert_eq!(h.probes_sent(), sent);
        h.pass(Duration::from_secs(16)).await;
        assert_eq!(h.probes_sent(), sent + 1);
        assert!(h.quiet().await);

        // The response ends the stretch; the next one is probed again.
        h.beats.send(()).unwrap();
        h.pass(SILENT_AFTER + Duration::from_secs(1)).await;
        assert_eq!(h.probes_sent(), sent + 2);
        assert!(h.quiet().await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cut_network_is_found_while_the_long_poll_is_still_pending() {
        let mut h = harness();
        h.healthy().await;

        // The poll in flight neither answers nor fails: no phase, no response.
        let last_response = Instant::now();
        h.pass(Duration::from_secs(5)).await;
        h.up.store(false, Ordering::SeqCst);
        assert_eq!(h.next().await, SyncStatus::Offline);
        assert_eq!(last_response.elapsed(), SILENT_AFTER + OFFLINE_AFTER);

        // Not turned into a stall later, and cleared by the first answer.
        h.pass(STALL_AFTER).await;
        assert!(h.quiet().await);
        h.up.store(true, Ordering::SeqCst);
        assert_eq!(h.next().await, SyncStatus::Connecting);
        // The poll is answered at last.
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_response_inside_the_ten_seconds_of_failed_probes_publishes_nothing() {
        let mut h = harness();
        h.healthy().await;
        h.up.store(false, Ordering::SeqCst);

        // The probes start failing at 15 s; the poll ends at 22 s with an answer: no flash.
        h.pass(SILENT_AFTER + Duration::from_secs(7)).await;
        h.beats.send(()).unwrap();
        h.pass(OFFLINE_AFTER * 2).await;
        assert!(h.quiet().await);
    }

    #[tokio::test(start_paused = true)]
    async fn the_answer_of_a_probe_restarts_the_sync_without_waiting_for_the_backoff() {
        let mut h = harness();
        h.healthy().await;

        h.up.store(false, Ordering::SeqCst);
        // Three failed restarts (after 1, 2 and 4 s), then a fourth failure: its retry is 8 s away.
        for delay in [1, 2, 4] {
            h.phases.send(Phase::Error("down".to_owned())).unwrap();
            h.pass(Duration::from_secs(delay) + Duration::from_millis(100))
                .await;
            h.phases.send(Phase::Running).unwrap();
        }
        assert!(h.quiet().await);
        let restarts = h.restarts.load(Ordering::SeqCst);
        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        assert!(h.quiet().await);
        assert_eq!(h.next().await, SyncStatus::Offline);
        assert_eq!(h.restarts.load(Ordering::SeqCst), restarts);

        h.up.store(true, Ordering::SeqCst);
        assert_eq!(h.next().await, SyncStatus::Connecting);
        // Restarted by the probe: the backoff of 8 s had not run out.
        assert_eq!(h.restarts.load(Ordering::SeqCst), restarts + 1);
        // And the next failure starts from the short backoff again.
        h.phases.send(Phase::Error("again".to_owned())).unwrap();
        h.pass(INITIAL_BACKOFF + Duration::from_millis(1)).await;
        assert!(h.quiet().await);
        assert_eq!(h.restarts.load(Ordering::SeqCst), restarts + 2);
    }

    #[tokio::test(start_paused = true)]
    async fn an_error_the_server_answers_is_an_error_and_a_probe_does_not_clear_it() {
        let mut h = harness();
        h.healthy().await;

        // The probes answer, the sync keeps failing: Error after 10 s, as before.
        let failed = Instant::now();
        h.phases.send(Phase::Error("500".to_owned())).unwrap();
        assert!(matches!(h.next().await, SyncStatus::Error { .. }));
        assert_eq!(failed.elapsed(), CONFIRM_AFTER);

        // Probing ended at the first answer: no polling of a server that is there.
        let sent = h.probes_sent();
        h.pass(OFFLINE_AFTER * 3).await;
        assert!(h.quiet().await);
        assert_eq!(h.probes_sent(), sent);
        assert_eq!(sent, 1);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_error_does_not_replace_the_offline_the_probes_proved() {
        let mut h = harness();
        h.healthy().await;

        h.up.store(false, Ordering::SeqCst);
        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        assert_eq!(h.next().await, SyncStatus::Offline);
        // The retries of the sync fail on, each with its own error: still Offline, said once.
        for _ in 0..3 {
            h.pass(Duration::from_secs(3)).await;
            h.phases.send(Phase::Running).unwrap();
            h.phases.send(Phase::Error("down".to_owned())).unwrap();
            assert!(h.quiet().await);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn probes_stop_with_the_watch_and_with_a_response() {
        let mut h = harness();
        h.healthy().await;
        h.up.store(false, Ordering::SeqCst);
        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        assert_eq!(h.next().await, SyncStatus::Offline);
        // One probe per interval while it fails.
        let sent = h.probes_sent();
        h.pass(PROBE_EVERY * 5).await;
        assert!(h.quiet().await);
        assert!(h.probes_sent() >= sent + 4);

        // A response ends it, although the probes still fail.
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);
        let sent = h.probes_sent();
        h.pass(PROBE_EVERY * 5).await;
        assert!(h.quiet().await);
        assert_eq!(h.probes_sent(), sent);

        h.phases.send(Phase::Error("down".to_owned())).unwrap();
        assert!(h.quiet().await);
        drop(h.gone.take());
        (&mut h.task).await.unwrap();
        let sent = h.probes_sent();
        h.pass(PROBE_EVERY * 5).await;
        assert_eq!(h.probes_sent(), sent);
    }

    #[tokio::test(start_paused = true)]
    async fn a_timer_found_late_is_a_starved_runtime_not_a_stall() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        // The runtime did not run for a minute (the clock jumps): the stall timer wakes up late,
        // with a response possibly queued behind it. Nothing is published, a response clears it.
        tokio::time::advance(Duration::from_secs(60)).await;
        assert!(h.quiet().await);
        h.beats.send(()).unwrap();
        assert!(h.quiet().await);
        tokio::time::advance(STALL_AFTER - Duration::from_secs(1)).await;
        assert!(h.quiet().await);

        // A timer on time still reports a silence.
        let silent_since = Instant::now();
        assert_eq!(h.next().await, SyncStatus::Stalled);
        assert_eq!(silent_since.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_timer_without_a_response_still_ends_in_a_stall() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        tokio::time::advance(Duration::from_secs(60)).await;
        let late = Instant::now();
        assert_eq!(h.next().await, SyncStatus::Stalled);
        assert_eq!(late.elapsed(), CONFIRM_AFTER);
    }

    #[tokio::test(start_paused = true)]
    async fn stop_ends_the_watch_without_a_late_status() {
        let mut h = harness();
        h.phases.send(Phase::Running).unwrap();
        assert_eq!(h.next().await, SyncStatus::Connecting);
        h.beats.send(()).unwrap();
        assert_eq!(h.next().await, SyncStatus::Running);

        drop(h.gone.take());
        (&mut h.task).await.unwrap();
        tokio::time::advance(STALL_AFTER * 2).await;

        assert!(h.quiet().await);
    }

    #[test]
    fn degraded_statuses_are_the_unreachable_ones() {
        assert!(SyncStatus::Stalled.is_degraded());
        assert!(SyncStatus::Offline.is_degraded());
        assert!(
            SyncStatus::Error {
                message: String::new(),
                retry_in_ms: None
            }
            .is_degraded()
        );
        assert!(!SyncStatus::Running.is_degraded());
        assert!(!SyncStatus::Connecting.is_degraded());
        assert!(!SyncStatus::Idle.is_degraded());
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
