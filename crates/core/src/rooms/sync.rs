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
/// slow network without flagging a healthy idle server. Measured on the `slow` preset (2-5 s per
/// request): a long poll lasts 32-35 s, and one that meets an expired token (401, the SDK
/// refreshes it and sends the request again) 40 s and a bit, which flashed `Stalled` for a
/// moment with 40 s here.
const STALL_AFTER: Duration = Duration::from_secs(50);
/// A failure of the sync service (an error, or offline) is shown only when no response has
/// come this long after the first failure: the service restarts at once, and one slow or failed
/// request on a loaded machine is answered by the next one. A real outage shows this much later.
const CONFIRM_AFTER: Duration = Duration::from_secs(10);
/// While the sync is failing, the homeserver is probed this often (from the end of the last
/// probe).
const PROBE_EVERY: Duration = Duration::from_secs(1);
/// No sync response for this long also starts the probes, as a failure does. A cut network does not
/// end the long poll in flight (the server answers an idle one only after 30 s, see
/// [`STALL_AFTER`]), so the sync reports nothing for up to that long. A healthy idle account is
/// probed all along the quiet stretch (this first, then every [`QUIET_PROBE_EVERY`]) until the next
/// response: a cut can come at any moment of the stretch, not only in its first seconds.
const SILENT_AFTER: Duration = Duration::from_secs(4);
/// While the silence goes on and the probes answer, the next one is sent this long after the
/// answer. A cut found by it shows `Offline` at most `QUIET_PROBE_EVERY + OFFLINE_AFTER` (10 s)
/// after the cut when the probes fail at once, wherever in the stretch the cut falls.
const QUIET_PROBE_EVERY: Duration = Duration::from_secs(5);
/// A probe that has no answer after this long failed (enforced by [`run_status`], so a hung
/// connection counts too). Just above the slowest answer of a loaded but alive server (the
/// `slow` preset delays up to 5 s): a slow server must not look down.
const PROBE_TIMEOUT: Duration = Duration::from_millis(5_500);
/// A probe still unanswered this long after it was sent gets a second one alongside (never more
/// than [`MAX_IN_FLIGHT`]): a blackholed server then fails two probes [`PROBE_EVERY`] apart
/// instead of two timeouts in a row.
const MAX_IN_FLIGHT: usize = 2;
/// Probes failing for this long, counted from the SENDING of the first failed probe, and at
/// least [`OFFLINE_FAILURES`] in a row, without one answering, make the outage real: `Offline`
/// is published. Alone, a failed request is not: the next probe succeeds. A cut whose probes
/// fail at once (reset, refused) shows `Offline` after at most `QUIET_PROBE_EVERY +
/// OFFLINE_AFTER` (10 s, the target); one whose probes hang (blackhole) shows it when the
/// second probe, sent [`PROBE_EVERY`] after the first, times out: at most `QUIET_PROBE_EVERY +
/// PROBE_EVERY + PROBE_TIMEOUT` (11.5 s), 6.5 s after the first hung probe.
const OFFLINE_AFTER: Duration = Duration::from_secs(5);
/// Failed probes in a row needed for `Offline`: one timeout is never an outage.
const OFFLINE_FAILURES: u32 = 2;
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

/// `Terminated` is not `Idle`: the SDK sets `Idle` when our own `stop` ends the service
/// (`sync_service.rs`, supervisor origin), and `Terminated` when one of its sync loops ended on
/// its own without an error. Nobody asked for that: it is a failure like `Error`, so the service
/// restarts and the failure shows as a degraded status, which makes the session watch ask the
/// server whether it still accepts the token. As `Idle` it was published as a quiet stop, and the
/// sync stayed dead without any screen telling why.
fn phase(state: State) -> Phase {
    match state {
        State::Idle => Phase::Idle,
        State::Terminated => Phase::Error("the sync service ended unexpectedly".to_owned()),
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
        |report| match report {
            Report::Status(status) => publish(&ctx, status),
            Report::Recovered => ctx.signal_server_recovered(),
        },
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
/// `restart`. Reports the statuses, and [`Report::Recovered`] when the homeserver is found
/// answering again after a failure: a probe that answers after failing, or the first sync
/// response after a failure.
async fn run_status<R: Future<Output = ()>, P: Future<Output = bool>>(
    mut phases: impl Stream<Item = Phase> + Unpin,
    mut beats: impl Stream<Item = ()> + Unpin,
    gone: impl Future<Output = ()>,
    restart: impl Fn() -> R,
    probe: impl Fn() -> P,
    emit: impl Fn(Report),
    stall_after: Duration,
) {
    tokio::pin!(gone);
    let mut backoff = INITIAL_BACKOFF;
    let mut running_since = None;
    let mut restart_at: Option<Instant> = None;
    let mut health = Health::new(stall_after);
    let mut beats_open = true;
    // The next probe is due at `next_probe`; the ones in flight, oldest first.
    let mut next_probe: Option<Instant> = None;
    let mut in_flight: Vec<InFlight<P>> = Vec::new();
    loop {
        if health.armed {
            match in_flight.first() {
                None if next_probe.is_none() => next_probe = Some(Instant::now()),
                // Unanswered for PROBE_EVERY: one more alongside, a hang is found sooner.
                Some(oldest) if in_flight.len() == 1 && next_probe.is_none() => {
                    next_probe = Some(oldest.started + PROBE_EVERY);
                }
                _ => {}
            }
        } else {
            next_probe = None;
            in_flight.clear();
        }
        let deadline = health.deadline;
        let confirm = health.confirm_at();
        let offline = health.offline_at();
        let silent = health.silent_deadline();
        let probe_due = next_probe.filter(|_| in_flight.len() < MAX_IN_FLIGHT);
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
                if health.failing() {
                    emit(Report::Recovered);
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
                in_flight.push(InFlight {
                    started: Instant::now(),
                    probe: Box::pin(tokio::time::timeout(PROBE_TIMEOUT, probe())),
                });
                None
            }
            (answered, started) = probe_result(&mut in_flight), if !in_flight.is_empty() => {
                next_probe = Some(Instant::now() + PROBE_EVERY);
                let (status, back) = health.probed(answered, started, Instant::now());
                if back {
                    // The outage is over: no need to wait for the backoff of the retry.
                    tracing::info!("sync: the homeserver answers again, restarting the sync");
                    restart_at = None;
                    backoff = INITIAL_BACKOFF;
                    emit(Report::Recovered);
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
            emit(Report::Status(status));
        }
    }
}

/// What [`run_status`] reports.
#[derive(Debug, Clone, PartialEq)]
enum Report {
    /// A new status to publish.
    Status(SyncStatus),
    /// The homeserver answers again after a failure.
    Recovered,
}

/// A probe running, cut at [`PROBE_TIMEOUT`].
struct InFlight<P> {
    /// When it was sent.
    started: Instant,
    probe: Pin<Box<tokio::time::Timeout<P>>>,
}

/// The first answer of the probes in flight (a timeout is a failure), with when that probe was
/// sent; it leaves the list. Never resolves when none runs.
async fn probe_result<P: Future<Output = bool>>(
    in_flight: &mut Vec<InFlight<P>>,
) -> (bool, Instant) {
    std::future::poll_fn(|cx| {
        let ready = in_flight
            .iter_mut()
            .enumerate()
            .find_map(|(index, running)| match running.probe.as_mut().poll(cx) {
                std::task::Poll::Ready(result) => Some((index, result.unwrap_or(false))),
                std::task::Poll::Pending => None,
            });
        match ready {
            Some((index, answered)) => {
                let done = in_flight.remove(index);
                std::task::Poll::Ready((answered, done.started))
            }
            None => std::task::Poll::Pending,
        }
    })
    .await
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
    /// When the first probe that failed since the last answer was sent.
    probe_failing: Option<Instant>,
    /// How many probes failed in a row since the last answer.
    probe_failures: u32,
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
            probe_failures: 0,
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

    /// A failure is on: published or suspected, probes failing, or a probe that answered after
    /// `Offline` before a response. A sync response now means the server is back.
    fn failing(&self) -> bool {
        self.suspected.is_some()
            || self.probe_failing.is_some()
            || self.reconnecting
            || self.last.as_ref().is_some_and(SyncStatus::is_degraded)
    }

    /// A sync response arrived: the server answers, so any failure not published yet was
    /// transient and is forgotten.
    fn beat(&mut self, now: Instant) -> Option<SyncStatus> {
        self.responded = true;
        self.deferred = false;
        self.suspected = None;
        self.armed = false;
        self.probe_failing = None;
        self.probe_failures = 0;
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
        if self.probe_failures < OFFLINE_FAILURES {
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

    /// A probe sent at `started` ended at `now`. Returns the status to publish, and
    /// whether the homeserver is back after failing (the sync is to be restarted at once).
    /// An answer clears `Offline` (as `Connecting`: the server answers, the sync not yet) and
    /// pauses the probing for [`QUIET_PROBE_EVERY`]. A failure of the sync that the server answers (an error, a stall)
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
            // Counted from the sending of the first failure: a hung probe has used up most of
            // the window by its timeout. A single slow timeout is no outage anyway: it takes
            // OFFLINE_FAILURES in a row without an answer.
            self.probe_failing = Some(
                self.probe_failing
                    .map_or(started, |first| first.min(started)),
            );
            self.probe_failures = self.probe_failures.saturating_add(1);
            return (None, false);
        }
        let back = self.probe_failing.take().is_some();
        self.probe_failures = 0;
        self.armed = false;
        // No response yet: the next probe comes in [`QUIET_PROBE_EVERY`], a cut may come
        // any time before the poll ends. A response ends the quiet stretch (`beat`).
        self.silent_at = Some(now + QUIET_PROBE_EVERY);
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
        self.probe_failures = 0;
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
mod tests;
