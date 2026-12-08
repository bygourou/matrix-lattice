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
    /// How many times the task reported the homeserver answering again after a failure.
    recoveries: Arc<std::sync::atomic::AtomicUsize>,
    /// Whether the fake homeserver answers the probes, and how many were sent.
    up: Arc<std::sync::atomic::AtomicBool>,
    probes: Arc<std::sync::atomic::AtomicUsize>,
    /// How late (ms) the fake homeserver answers a probe; [`HANG`] never answers (blackhole):
    /// `run_status` times it out.
    delay_ms: Arc<std::sync::atomic::AtomicU64>,
    gone: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

/// A `delay_ms` of the fake homeserver that never answers.
const HANG: u64 = u64::MAX;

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
    let recoveries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recovered = Arc::clone(&recoveries);
    let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (answers, sent) = (Arc::clone(&up), Arc::clone(&probes));
    let delay_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let late = Arc::clone(&delay_ms);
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
            let (answers, late) = (Arc::clone(&answers), Arc::clone(&late));
            async move {
                let delay = Duration::from_millis(late.load(Ordering::SeqCst));
                if delay == Duration::from_millis(HANG) {
                    return std::future::pending().await;
                }
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                answers.load(Ordering::SeqCst)
            }
        },
        move |report| match report {
            Report::Status(status) => {
                let _ = out.send(status);
            }
            Report::Recovered => {
                recovered.fetch_add(1, Ordering::SeqCst);
            }
        },
        STALL_AFTER,
    ));
    Harness {
        phases,
        beats,
        statuses,
        restarts,
        recoveries,
        up,
        probes,
        delay_ms,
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
async fn offline_is_published_after_five_seconds_of_failed_probes_and_cleared_by_the_first_answer()
{
    let mut h = harness();
    h.healthy().await;

    h.up.store(false, Ordering::SeqCst);
    let cut = Instant::now();
    h.phases.send(Phase::Error("down".to_owned())).unwrap();
    // Nothing before OFFLINE_AFTER: the first probes fail, and a failure is not shown yet.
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
async fn an_outage_that_ends_before_the_offline_delay_never_flashes() {
    let mut h = harness();
    h.healthy().await;

    h.up.store(false, Ordering::SeqCst);
    h.phases.send(Phase::Error("blip".to_owned())).unwrap();
    h.pass(OFFLINE_AFTER - Duration::from_secs(3)).await;
    assert!(h.quiet().await);
    h.up.store(true, Ordering::SeqCst);
    h.pass(PROBE_EVERY + Duration::from_millis(1)).await;
    h.beats.send(()).unwrap();
    assert!(h.quiet().await);

    // Nothing is published later; the quiet stretch after the response is probed at the
    // pace of SILENT_AFTER, then QUIET_PROBE_EVERY (at 4, 9 and 14 s).
    let sent = h.probes_sent();
    h.pass(Duration::from_secs(15)).await;
    assert!(h.quiet().await);
    assert_eq!(h.probes_sent(), sent + 3);
}

/// R5: a cut whose probes fail at once shows `Offline` within ~10 s; the probes need two
/// failures (a single slow request is not an outage), the timeout is above the slowest answer
/// of the `slow` preset (5 s), and a probe that answers clears it within ~2 s.
#[test]
fn offline_delays_meet_the_ten_second_target() {
    assert!(SILENT_AFTER + OFFLINE_AFTER <= Duration::from_secs(10));
    assert!(QUIET_PROBE_EVERY + OFFLINE_AFTER <= Duration::from_secs(10));
    assert!(PROBE_TIMEOUT > Duration::from_secs(5));
    assert!(PROBE_EVERY <= Duration::from_secs(2));
    // A blackhole (probes hang): two probes PROBE_EVERY apart time out.
    assert!(SILENT_AFTER + PROBE_EVERY + PROBE_TIMEOUT <= Duration::from_secs(11));
    assert!(PROBE_EVERY + PROBE_TIMEOUT <= Duration::from_secs(7));
}

/// G5: an idle long poll of the `slow` preset lasts 32-35 s, 40 s and a bit when an expired
/// token makes the SDK send it again (observed live: 40.1 s): that is no stall.
#[test]
fn the_stall_margin_covers_a_slow_long_poll_with_a_token_refresh() {
    assert!(STALL_AFTER >= Duration::from_secs(30 + 5 + 5 + 5));
}

#[tokio::test(start_paused = true)]
async fn one_failed_probe_alone_never_publishes_offline_however_long_it_took() {
    let mut h = harness();
    h.healthy().await;
    // The first probe, sent with the failure, hangs and times out; the second, PROBE_EVERY
    // later, is answered (a probe reads the delay when it is sent).
    h.delay_ms.store(HANG, Ordering::SeqCst);
    h.phases.send(Phase::Error("down".to_owned())).unwrap();
    h.pass(Duration::from_millis(500)).await;
    h.delay_ms.store(0, Ordering::SeqCst);
    // The sync restarts a second after the error and gets its response: the error is over.
    h.pass(Duration::from_secs(1)).await;
    h.beats.send(()).unwrap();
    // One failure alone is no outage, however long the window: nothing is published.
    h.pass(PROBE_TIMEOUT + OFFLINE_AFTER * 3).await;
    assert!(h.quiet().await);
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_times_out_once_then_answers_never_publishes_offline() {
    let mut h = harness();
    h.healthy().await;

    // The first probe (at SILENT_AFTER) hangs until its timeout, the next ones answer.
    h.delay_ms.store(HANG, Ordering::SeqCst);
    h.pass(SILENT_AFTER + Duration::from_millis(500)).await;
    h.delay_ms.store(0, Ordering::SeqCst);
    h.pass(PROBE_TIMEOUT + OFFLINE_AFTER * 3).await;
    assert!(h.quiet().await);
    assert!(h.probes_sent() >= 2);
}

/// L3-1 (blackhole): the connection hangs without a reset. The first probe is sent when the
/// silence starts, the second [`PROBE_EVERY`] later: both time out, and `Offline` shows at
/// once, [`SILENT_AFTER`] + [`PROBE_EVERY`] + [`PROBE_TIMEOUT`] (10.5 s) after the last response.
#[tokio::test(start_paused = true)]
async fn a_blackholed_server_is_offline_when_the_second_hung_probe_times_out() {
    let mut h = harness();
    h.healthy().await;
    let last_response = Instant::now();
    h.delay_ms.store(HANG, Ordering::SeqCst);

    assert_eq!(h.next().await, SyncStatus::Offline);
    assert_eq!(
        last_response.elapsed(),
        SILENT_AFTER + PROBE_EVERY + PROBE_TIMEOUT
    );
    // Two hung probes, then a third when the first one times out: no pile of hung requests.
    assert!(
        (2..=3).contains(&h.probes_sent()),
        "sent {}",
        h.probes_sent()
    );

    // Cleared by the first answer.
    h.delay_ms.store(0, Ordering::SeqCst);
    assert_eq!(h.next().await, SyncStatus::Connecting);
}

/// A blackhole starting at any point of a quiet stretch (probes every QUIET_PROBE_EVERY) shows
/// `Offline` within 11.5 s of the cut, 7 s on average at most, never later.
#[tokio::test(start_paused = true)]
async fn a_blackhole_anywhere_in_the_quiet_stretch_shows_offline_within_about_ten_seconds() {
    let cuts = 30u64;
    let mut total = Duration::ZERO;
    for cut_at in 0..cuts {
        let mut h = harness();
        h.healthy().await;

        h.pass(Duration::from_secs(cut_at)).await;
        let cut = Instant::now();
        h.delay_ms.store(HANG, Ordering::SeqCst);
        assert_eq!(h.next().await, SyncStatus::Offline, "cut at {cut_at}");
        let took = cut.elapsed();
        assert!(
            took <= QUIET_PROBE_EVERY + PROBE_EVERY + PROBE_TIMEOUT,
            "cut at {cut_at}: offline after {took:?}"
        );
        total += took;
    }
    let mean = total / u32::try_from(cuts).unwrap();
    assert!(mean <= Duration::from_secs(10), "mean {mean:?}");
}

#[tokio::test(start_paused = true)]
async fn a_server_answering_two_to_five_seconds_late_never_publishes_offline() {
    let mut h = harness();
    h.healthy().await;

    // The `slow` preset: every request delayed 2-5 s, still answered. Both for the silence
    // probes and for the probes of a failing sync.
    for (round, delay) in [2_000, 3_500, 5_000, 2_500, 4_500, 5_400]
        .into_iter()
        .enumerate()
    {
        h.delay_ms.store(delay, Ordering::SeqCst);
        if round % 2 == 0 {
            h.phases.send(Phase::Error("slow".to_owned())).unwrap();
            h.pass(Duration::from_secs(2)).await;
            h.phases.send(Phase::Running).unwrap();
            h.beats.send(()).unwrap();
        }
        h.pass(SILENT_AFTER + OFFLINE_AFTER * 2).await;
        assert!(h.quiet().await, "round {round}");
        h.beats.send(()).unwrap();
        assert!(h.quiet().await, "round {round}");
    }
    assert!(h.probes_sent() >= 5);
}

#[tokio::test(start_paused = true)]
async fn a_quiet_healthy_sync_is_probed_all_along_the_quiet_stretch_and_publishes_nothing() {
    let mut h = harness();
    h.healthy().await;
    let sent = h.probes_sent();

    // An idle long poll: nothing for 30 s. A probe at SILENT_AFTER, then one every
    // QUIET_PROBE_EVERY after its answer; all answer.
    h.pass(SILENT_AFTER - Duration::from_secs(1)).await;
    assert_eq!(h.probes_sent(), sent);
    h.pass(Duration::from_secs(2)).await;
    assert_eq!(h.probes_sent(), sent + 1);
    h.pass(QUIET_PROBE_EVERY).await;
    assert_eq!(h.probes_sent(), sent + 2);
    h.pass(Duration::from_secs(20)).await;
    assert_eq!(h.probes_sent(), sent + 6);
    assert!(h.quiet().await);

    // The response ends the stretch; the next one is probed again.
    h.beats.send(()).unwrap();
    h.pass(SILENT_AFTER + Duration::from_secs(1)).await;
    assert_eq!(h.probes_sent(), sent + 7);
    assert!(h.quiet().await);
}

/// G4: live, a cut after the first silence probe of the stretch had answered was seen only when
/// the long poll ended (up to 30 s later): the probing had stopped. Wherever in a 30 s quiet
/// stretch the cut falls, `Offline` shows within 10 s of it.
#[tokio::test(start_paused = true)]
async fn a_cut_anywhere_in_the_quiet_stretch_shows_offline_within_ten_seconds() {
    for cut_at in [0, 1, 3, 4, 5, 6, 8, 9, 10, 13, 14, 15, 19, 24, 29] {
        let mut h = harness();
        h.healthy().await;

        h.pass(Duration::from_secs(cut_at)).await;
        h.up.store(false, Ordering::SeqCst);
        let cut = Instant::now();
        assert_eq!(h.next().await, SyncStatus::Offline, "cut at {cut_at}");
        assert!(
            cut.elapsed() <= Duration::from_secs(10),
            "cut at {cut_at}: offline after {:?}",
            cut.elapsed()
        );
        // The long poll ending with an error later changes nothing.
        h.phases.send(Phase::Error("reset".to_owned())).unwrap();
        h.pass(Duration::from_secs(3)).await;
        assert!(h.quiet().await, "cut at {cut_at}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_cut_network_is_found_while_the_long_poll_is_still_pending() {
    let mut h = harness();
    h.healthy().await;

    // The poll in flight neither answers nor fails: no phase, no response.
    let last_response = Instant::now();
    h.pass(SILENT_AFTER - Duration::from_secs(2)).await;
    h.up.store(false, Ordering::SeqCst);
    assert_eq!(h.next().await, SyncStatus::Offline);
    assert_eq!(last_response.elapsed(), SILENT_AFTER + OFFLINE_AFTER);
    assert!(last_response.elapsed() <= Duration::from_secs(10));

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
async fn a_response_inside_the_offline_delay_of_failed_probes_publishes_nothing() {
    let mut h = harness();
    h.healthy().await;
    h.up.store(false, Ordering::SeqCst);

    // The probes start failing at SILENT_AFTER; the poll answers before they have failed for
    // OFFLINE_AFTER: no flash.
    h.pass(SILENT_AFTER + OFFLINE_AFTER - Duration::from_secs(2))
        .await;
    h.beats.send(()).unwrap();
    h.up.store(true, Ordering::SeqCst);
    h.pass(OFFLINE_AFTER * 2).await;
    assert!(h.quiet().await);
}

#[tokio::test(start_paused = true)]
async fn the_answer_of_a_probe_restarts_the_sync_without_waiting_for_the_backoff() {
    let mut h = harness();
    h.healthy().await;

    h.up.store(false, Ordering::SeqCst);
    // Two failed restarts (after 1 and 2 s), then a third failure: its retry is 4 s away, later
    // than the probes' `Offline`.
    for delay in [1, 2] {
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
    // Restarted by the probe: the backoff of 4 s had not run out.
    assert_eq!(h.restarts.load(Ordering::SeqCst), restarts + 1);
    // And the next failure starts from the short backoff again.
    h.phases.send(Phase::Error("again".to_owned())).unwrap();
    h.pass(INITIAL_BACKOFF + Duration::from_millis(1)).await;
    assert!(h.quiet().await);
    assert_eq!(h.restarts.load(Ordering::SeqCst), restarts + 2);
}

#[test]
fn a_service_that_terminates_is_a_failure_and_only_a_stop_is_idle() {
    assert_eq!(phase(State::Idle), Phase::Idle);
    assert!(matches!(phase(State::Terminated), Phase::Error(_)));
}

#[tokio::test(start_paused = true)]
async fn an_unexpected_termination_restarts_the_service_and_ends_in_a_degraded_status() {
    let mut h = harness();
    h.healthy().await;

    let failed = Instant::now();
    h.phases.send(phase(State::Terminated)).unwrap();
    h.pass(INITIAL_BACKOFF + Duration::from_millis(100)).await;
    assert_eq!(h.restarts.load(Ordering::SeqCst), 1);
    // The restarts keep ending the same way: the failure shows once it lasted, as an error.
    h.phases.send(Phase::Running).unwrap();
    h.phases.send(phase(State::Terminated)).unwrap();
    assert!(matches!(h.next().await, SyncStatus::Error { .. }));
    assert_eq!(failed.elapsed(), CONFIRM_AFTER);
}

#[tokio::test(start_paused = true)]
async fn our_own_stop_publishes_idle_and_does_not_restart() {
    let mut h = harness();
    h.healthy().await;

    h.phases.send(phase(State::Idle)).unwrap();
    assert_eq!(h.next().await, SyncStatus::Idle);
    h.pass(MAX_BACKOFF * 2).await;

    assert_eq!(h.restarts.load(Ordering::SeqCst), 0);
    assert!(h.quiet().await);
}

#[tokio::test(start_paused = true)]
async fn the_answer_of_a_probe_after_an_outage_reports_the_recovery_once() {
    let mut h = harness();
    h.healthy().await;
    h.up.store(false, Ordering::SeqCst);
    h.phases.send(Phase::Error("down".to_owned())).unwrap();
    assert_eq!(h.next().await, SyncStatus::Offline);
    assert_eq!(h.recoveries.load(Ordering::SeqCst), 0);

    h.up.store(true, Ordering::SeqCst);
    assert_eq!(h.next().await, SyncStatus::Connecting);
    assert_eq!(h.recoveries.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn the_first_response_after_a_failure_reports_the_recovery() {
    let mut h = harness();
    h.healthy().await;
    // Answered errors: the probes answer, so only a response can say the sync is back.
    h.phases.send(Phase::Error("500".to_owned())).unwrap();
    assert!(matches!(h.next().await, SyncStatus::Error { .. }));
    assert_eq!(h.recoveries.load(Ordering::SeqCst), 0);

    h.beats.send(()).unwrap();
    assert_eq!(h.next().await, SyncStatus::Running);
    assert_eq!(h.recoveries.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_healthy_sync_never_reports_a_recovery() {
    let mut h = harness();
    h.healthy().await;
    for _ in 0..3 {
        h.pass(QUIET_PROBE_EVERY * 2).await;
        h.beats.send(()).unwrap();
    }
    assert!(h.quiet().await);
    assert_eq!(h.recoveries.load(Ordering::SeqCst), 0);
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

    // A server that answers is probed at the slow pace only (QUIET_PROBE_EVERY), not at the
    // pace of a failing one (PROBE_EVERY), and nothing is published by it.
    let sent = h.probes_sent();
    h.pass(OFFLINE_AFTER * 3).await;
    assert!(h.quiet().await);
    assert_eq!(h.probes_sent() - sent, 3);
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
    h.pass(SILENT_AFTER - Duration::from_secs(1)).await;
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
