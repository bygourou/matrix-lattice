//! The classic `/sync` backend: a spawned loop of `Client::sync_once`, for
//! servers without simplified sliding sync (see `plan/legacy-sync.md`).
//!
//! `sync_once` does the hard parts itself: it saves and reuses the sync token
//! (unless told not to), handles E2EE (to-device events, device lists, key
//! counts, and the outgoing crypto requests before and after each request),
//! and feeds the event cache and the room-info updates — the lifecycle
//! subscribes the event cache before any backend starts, which that feeding
//! relies on. Because the crypto flush happens inside every `sync_once` pass,
//! the verification wake-up in `crypto/wake.rs` works here unchanged.
//!
//! Phase mapping, consistent with the sliding backend: `Running` on start (the
//! supervisor shows `Connecting` until the first response beat) and on every
//! response, `Error` when the loop ends on a failed request, `Idle` on our own
//! stop. There is no `Offline` phase, exactly as sliding sync has none in our
//! setup: the SDK only enters it with `SyncServiceBuilder::with_offline_mode`,
//! which the sliding backend does not enable, so a failure is always an error
//! the supervisor backs off and restarts from.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::Stream;
use futures_util::stream::{self, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::config::{SyncSettings, SyncToken};
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::filter::{Filter, FilterDefinition};
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;

use super::backend::Phase;
use crate::api::RoomId;

/// Long-poll timeout of an incremental request, as with the SDK default.
const SYNC_TIMEOUT: Duration = Duration::from_secs(30);
/// Timeout of a first request without a token (a mode switch). The HTTP timeout
/// is the client's base timeout plus this (`sync_once` adds them), so a slow
/// server generating a large initial sync is given minutes instead of being
/// cut at about a minute and retried in a loop. Synapse answers an initial
/// sync at once, so the long wait does not delay the common case; it also must
/// not be used for incremental requests, whose server would hold the poll open
/// and look stalled to the supervisor.
const FIRST_SYNC_TIMEOUT: Duration = Duration::from_secs(300);
/// Timeline events of an incremental response.
const TIMELINE_LIMIT: u64 = 20;

/// The classic backend: the loop task plus the phases and beats it reports.
pub(in crate::rooms) struct ClassicBackend {
    client: Client,
    state: Arc<ClassicState>,
}

/// What the loop and the streams share. The two watch channels are the phase
/// and the response counter; `task` is the loop while it runs; `fresh` stays
/// set until a no-token request has answered (see [`ClassicBackend::new`]).
struct ClassicState {
    phase: watch::Sender<Phase>,
    beats: watch::Sender<u64>,
    task: Mutex<Option<JoinHandle<()>>>,
    fresh: AtomicBool,
}

impl ClassicBackend {
    /// Builds the backend. Does not start the loop (see [`Self::start`]).
    ///
    /// `start_without_token` is a mode switch to classic: the first request
    /// goes out with no token (and the long timeout) instead of reusing the
    /// classic token saved by an older classic period, which sliding sync
    /// never updated and which may have expired since. The flag clears on the
    /// first answered request, so a restart before that retries the same way.
    pub(super) fn new(client: Client, start_without_token: bool) -> Self {
        let (phase, _) = watch::channel(Phase::Idle);
        let (beats, _) = watch::channel(0);
        Self {
            client,
            state: Arc::new(ClassicState {
                phase,
                beats,
                task: Mutex::new(None),
                fresh: AtomicBool::new(start_without_token),
            }),
        }
    }

    /// Starts (or restarts) the sync loop. Idempotent while the loop runs, like
    /// the SDK's `start`: the supervisor's backoff restart after an [`Phase::Error`]
    /// finds the loop ended and spawns a new one.
    pub(super) async fn start(&self) {
        let mut task = self.state.task.lock().await;
        if task.as_ref().is_some_and(|handle| !handle.is_finished()) {
            return;
        }
        // `Running` before the first request goes out, as the sliding service
        // reports it: the supervisor shows `Connecting` until a response lands.
        self.state.phase.send_replace(Phase::Running);
        let client = self.client.clone();
        let state = Arc::clone(&self.state);
        *task = Some(tokio::spawn(async move { run(client, state).await }));
    }

    /// Stops the sync loop and reports [`Phase::Idle`].
    pub(super) async fn stop(&self) {
        let handle = self.state.task.lock().await.take();
        if let Some(handle) = handle {
            handle.abort();
        }
        self.state.phase.send_replace(Phase::Idle);
    }

    /// Every phase from now on, starting with the current one.
    pub(super) fn phases(&self) -> Pin<Box<dyn Stream<Item = Phase> + Send>> {
        Box::pin(watch_stream(self.state.phase.subscribe()))
    }

    /// One item per successful sync response (also an empty one).
    pub(super) fn responses(&self) -> Pin<Box<dyn Stream<Item = ()> + Send>> {
        let beats = watch_stream(self.state.beats.subscribe());
        Box::pin(beats.filter_map(|count| std::future::ready((count > 0).then_some(()))))
    }

    /// Every room syncs in classic mode, so there is nothing to subscribe.
    pub(super) async fn set_focus_rooms(&self, _rooms: &[RoomId]) {}
}

/// The sync loop: `sync_once` until a request fails, then one error phase and
/// the end (the supervisor backs off and calls `start` again).
async fn run(client: Client, state: Arc<ClassicState>) {
    loop {
        let fresh = state.fresh.load(Ordering::SeqCst);
        let settings = SyncSettings::new()
            .token(if fresh {
                SyncToken::NoToken
            } else {
                SyncToken::ReusePrevious
            })
            .timeout(if fresh {
                FIRST_SYNC_TIMEOUT
            } else {
                SYNC_TIMEOUT
            })
            .filter(filter().into());
        match client.sync_once(settings).await {
            Ok(_) => {
                state.fresh.store(false, Ordering::SeqCst);
                state
                    .beats
                    .send_modify(|count| *count = count.wrapping_add(1));
                state.phase.send_replace(Phase::Running);
            }
            Err(err) => {
                state.phase.send_replace(Phase::Error(err.to_string()));
                return;
            }
        }
    }
}

/// The inline filter sent with every request: lazy-load members (redundant
/// membership events off), a timeline limit, per-thread unread counts, and no
/// presence events (as with sliding sync, which requests none either).
fn filter() -> FilterDefinition {
    let mut filter = FilterDefinition::with_lazy_loading();
    filter.room.timeline = timeline_filter();
    filter.presence = Filter::ignore_all();
    filter
}

/// The timeline side of [`filter`]: lazy members, the limit, thread counts on.
fn timeline_filter() -> matrix_sdk::ruma::api::client::filter::RoomEventFilter {
    let mut timeline = matrix_sdk::ruma::api::client::filter::RoomEventFilter::with_lazy_loading();
    timeline.limit = Some(UInt::new_saturating(TIMELINE_LIMIT));
    timeline.unread_thread_notifications = true;
    timeline
}

/// A watch receiver as a stream: the current value first, then every change,
/// until the sender is gone.
fn watch_stream<T: Clone + Send + Sync + 'static>(
    receiver: watch::Receiver<T>,
) -> impl Stream<Item = T> + Send {
    stream::unfold((receiver, false), |(mut receiver, seen)| async move {
        if seen {
            receiver.changed().await.ok()?;
        }
        let value = receiver.borrow_and_update().clone();
        Some((value, (receiver, true)))
    })
}

#[cfg(test)]
mod tests;
