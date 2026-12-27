//! Open timelines: one per room, the 3 most recent kept warm (W3.1).
//!
//! The registry is shared: the producer task of a list holds a clone, so every clone
//! reads and writes the same state.

use crate::event_cache_ext::RoomEventCacheExt as _;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eyeball_im::VectorDiff;
use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::{AnyGlobalAccountDataEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk_ui::timeline::{
    RoomExt, Timeline, TimelineEventFocusThreadMode, TimelineEventItemId, TimelineFocus,
    TimelineItem as SdkItem, default_event_filter,
};
use matrix_sdk_ui::unable_to_decrypt_hook::UtdHookManager;
use tokio::sync::Notify;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::api::timeline::{TimelineEvt, TimelineItem};
use crate::api::{
    Area, ErrorKind, Event, EventId, ListDiff, ListKey, ListSink, ListSubscription, RequestId,
    RoomId, SettingsEvt, SinkState,
};
use crate::crypto::UtdHook;
use crate::ctx::CoreCtx;

use super::poll_end::{CheckTasks, EndChecks, PollEnds};
use super::thread_members::ThreadMembers;
use super::{TimelineError, item};

/// How many timelines stay open, most recent first. Rooms with a running list do not
/// count against it: they are never evicted.
const WARM: usize = 3;

/// How many thread timelines stay open, most recent first. Threads with a running list do
/// not count against it, as with rooms.
const WARM_THREADS: usize = 3;

/// How many preloaded timelines (the PreloadOnHover mod) are kept, most recent first. They
/// live apart from [`WARM`]: a preload never evicts a warm or running room.
const PRELOAD_SLOTS: usize = 2;

/// How long a preloaded timeline is kept for opening, unless it is opened sooner.
pub(super) const PRELOAD_TTL: Duration = Duration::from_secs(60);

/// Events loaded on each side of a focused event.
const FOCUS_CONTEXT: u16 = 20;

/// How long `focus` waits for the running list to send its new `Reset`.
const ACK_TIMEOUT: Duration = Duration::from_secs(5);

/// How many passes `rebuild_open` makes before it logs the timelines still stale.
const REBUILD_PASSES: usize = 3;

/// The account data type of the ignored user list.
const IGNORED_LIST_TYPE: &str = "m.ignored_user_list";

/// The ignore-list handler of one client: `changed` is notified on each ignored-user-list event
/// of sync. Dropping it removes the handler.
struct IgnoredWatch {
    client: Client,
    handle: Option<EventHandlerHandle>,
    changed: Arc<Notify>,
}

impl IgnoredWatch {
    fn new(client: &Client) -> Self {
        let changed = Arc::new(Notify::new());
        let notify = Arc::clone(&changed);
        let handle = client.add_event_handler(move |raw: Raw<AnyGlobalAccountDataEvent>| {
            if raw.get_field::<String>("type").ok().flatten().as_deref() == Some(IGNORED_LIST_TYPE)
            {
                notify.notify_one();
            }
            async {}
        });
        Self {
            client: client.clone(),
            handle: Some(handle),
            changed,
        }
    }
}

impl Drop for IgnoredWatch {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
        }
    }
}

/// Loads the history of a rebuilt timeline back from the server. The SDK clears its cached
/// events when the ignore list changes, so a rebuilt timeline starts empty. Stops at the start
/// of the room, after `REFILL_STEPS` pages, or at the first error (logged).
async fn refill(timeline: &Timeline) {
    for _ in 0..REFILL_STEPS {
        match timeline.paginate_backwards(REFILL_EVENTS).await {
            Ok(true) => return,
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(error = %err, "history not reloaded after an ignore change");
                return;
            }
        }
    }
}

/// Loads the newest events of every joined room back from the server. The room list's previews
/// come from the cached events, which the SDK cleared for the ignore change, so each room's
/// newest page is loaded again. A room that cannot be loaded is logged and skipped.
async fn refill_rooms(client: &Client) {
    for room in client.joined_rooms() {
        let (cache, _handles) = match room.event_cache().await {
            Ok(opened) => opened,
            Err(err) => {
                tracing::warn!(error = %err, "room not reloaded after an ignore change");
                continue;
            }
        };
        if let Err(err) = cache.pagination().run_backwards_once(REFILL_EVENTS).await {
            tracing::warn!(error = %err, "room history not reloaded after an ignore change");
        }
    }
}

/// Pages of history a rebuilt timeline loads back after the ignore list changed, and the events
/// per page (see `refill`).
const REFILL_STEPS: usize = 8;
const REFILL_EVENTS: u16 = 20;

/// Shared state of the timeline area. Clones share the same state.
#[derive(Debug, Clone, Default)]
pub(super) struct Registry {
    state: Arc<Mutex<State>>,
}

/// An open timeline and the "show hidden events" value it was built with.
#[derive(Debug, Clone)]
struct Warm {
    timeline: Arc<Timeline>,
    show_hidden: bool,
}

/// A timeline warmed in the background by a preload, kept apart from the warm ones until it
/// is opened (then it is promoted) or its deadline passes.
#[derive(Debug, Clone)]
struct Preloaded {
    timeline: Arc<Timeline>,
    show_hidden: bool,
    /// When the preload stops being usable; after it, the slot is dropped.
    expires: tokio::time::Instant,
    /// The flight that built it: an expiry left by an older preload of the same room must
    /// not drop this one.
    id: u64,
}

#[derive(Debug)]
struct State {
    /// The open timelines, most recent first.
    open: Lru<RoomId, Warm>,
    /// The open thread timelines, most recent first, by room and thread root.
    threads: Lru<(RoomId, OwnedEventId), Warm>,
    /// The preloaded timelines, most recent first (see [`Preloaded`]).
    preloaded: Lru<RoomId, Preloaded>,
    /// Source of preload flight ids, so a superseded build cannot store its timeline.
    preload_seq: u64,
    /// The preload currently building, if any: at most one, by room.
    preload_flight: Option<(u64, RoomId)>,
    /// How long a stored preload is kept. [`PRELOAD_TTL`] outside tests.
    preload_ttl: Duration,
    /// Rooms whose timeline is focused on an event. Absent: the live timeline.
    focus: HashMap<RoomId, OwnedEventId>,
    /// One lock per room, held by a `Focus` command from its start to its answer, so the
    /// focus commands of a room run one at a time. Created on first use; cleared by
    /// `drop_all` (an entry is kept while the client lives: rooms are few).
    focus_locks: HashMap<RoomId, Arc<AsyncMutex<()>>>,
    /// The request of the last focus applied to each room. A request older than it is
    /// superseded and changes nothing. Cleared by `drop_all`.
    focus_applied: HashMap<RoomId, RequestId>,
    /// Lists that run, by key. Entries exist only while the list runs.
    producers: HashMap<ListKey, Producer>,
    /// Source of `Producer::id`, so a stopping list cannot remove a newer one.
    next_id: u64,
    /// Whether the logout watcher runs. It is started on first use.
    watching: bool,
    /// Bumped by every `drop_all`. A timeline built under an older generation belongs to
    /// a client that is gone, so it is not stored.
    generation: u64,
    /// The undecryptable-event hook shared by the timelines of the current client. Built
    /// on first use, dropped with the client.
    utd: Option<Arc<UtdHookManager>>,
    /// The verdicts on the poll ends, shared by the lists of the current client. Cleared by
    /// `drop_all`.
    ends: PollEnds,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: Lru::new(WARM),
            threads: Lru::new(WARM_THREADS),
            preloaded: Lru::new(PRELOAD_SLOTS),
            preload_seq: 0,
            preload_flight: None,
            preload_ttl: PRELOAD_TTL,
            focus: HashMap::new(),
            focus_locks: HashMap::new(),
            focus_applied: HashMap::new(),
            producers: HashMap::new(),
            next_id: 0,
            watching: false,
            generation: 0,
            utd: None,
            ends: PollEnds::default(),
        }
    }
}

impl State {
    /// Stores `timeline` as the open timeline of `room`. Rooms with a running list are
    /// pinned: their producer keeps relaying the timeline stored here.
    fn store(&mut self, room: &RoomId, timeline: Arc<Timeline>, show_hidden: bool) {
        // A room has one timeline: storing the warm one ends any preload of it.
        self.preloaded.remove(room);
        let producers = &self.producers;
        self.open.insert(
            room.clone(),
            Warm {
                timeline,
                show_hidden,
            },
            |key| producers.contains_key(&ListKey::Timeline(key.clone())),
        );
    }

    /// Stores `timeline` as the open timeline of thread `root` of `room`. A thread with a
    /// running list is pinned, as a room is.
    fn store_thread(
        &mut self,
        room: &RoomId,
        root: &OwnedEventId,
        timeline: Arc<Timeline>,
        show_hidden: bool,
    ) {
        let producers = &self.producers;
        self.threads.insert(
            (room.clone(), root.clone()),
            Warm {
                timeline,
                show_hidden,
            },
            |key: &(RoomId, OwnedEventId)| producers.contains_key(&thread_key(&key.0, &key.1)),
        );
    }
}

/// The list key of thread `root` of `room`.
fn thread_key(room: &RoomId, root: &OwnedEventId) -> ListKey {
    ListKey::Thread {
        room: room.clone(),
        root: EventId::from(root.as_str()),
    }
}

/// What a list shows: one room's timeline, or one thread of a room.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Room(RoomId),
    Thread { room: RoomId, root: OwnedEventId },
}

impl Source {
    /// The key the list is subscribed under.
    fn key(&self) -> ListKey {
        match self {
            Self::Room(room) => ListKey::Timeline(room.clone()),
            Self::Thread { room, root } => thread_key(room, root),
        }
    }
}

/// The bookkeeping of one running list.
#[derive(Debug)]
struct Producer {
    id: u64,
    /// Bumped by `replace`: the list must re-subscribe.
    requested: watch::Sender<u64>,
    /// Whether the next re-subscribe may keep the list in place by sending only the diffs
    /// from the old timeline to the new one (a return from an event focus to live).
    smooth: watch::Sender<bool>,
    /// Last `requested` generation the list has sent a `Reset` or its diffs for.
    applied: Arc<watch::Sender<u64>>,
}

/// What a running list gets from `Registry::start`.
struct Run {
    id: u64,
    requested: watch::Receiver<u64>,
    smooth: watch::Receiver<bool>,
    applied: Arc<watch::Sender<u64>>,
}

/// Removes a list's `Producer` when the list ends, however it ends.
struct Running {
    reg: Registry,
    key: ListKey,
    id: u64,
    ctx: CoreCtx,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.reg.stop(&self.key, self.id);
        publish_watched(&self.reg, &self.ctx);
    }
}

/// Publishes the rooms whose live timeline list runs, for the rooms area's subscriptions.
fn publish_watched(reg: &Registry, ctx: &CoreCtx) {
    ctx.set_timeline_rooms(reg.watched_rooms());
}

/// Asks the running list `key`, if any, to re-subscribe. The ack tells when it has sent its
/// new `Reset` (or, for a smooth re-subscribe, the diffs from the old timeline to the new one).
fn request_resubscribe(state: &State, key: &ListKey, smooth: bool) -> Option<Ack> {
    let producer = state.producers.get(key)?;
    let applied = producer.applied.subscribe();
    let mut generation = 0;
    producer.smooth.send_replace(smooth);
    producer.requested.send_modify(|requested| {
        *requested = requested.wrapping_add(1);
        generation = *requested;
    });
    Some(Ack {
        generation,
        applied,
    })
}

/// Waits until the running list has sent the `Reset` for a focus change.
struct Ack {
    generation: u64,
    applied: watch::Receiver<u64>,
}

impl Ack {
    async fn wait(mut self) {
        let generation = self.generation;
        let confirmed = tokio::time::timeout(
            ACK_TIMEOUT,
            self.applied.wait_for(|applied| *applied >= generation),
        )
        .await;
        if confirmed.is_err() {
            tracing::warn!("the list did not confirm the focus change in time");
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Registry {
    /// The open timeline of `room`, if any. Marks it most recent.
    pub(super) fn cached(&self, room: &RoomId) -> Option<Arc<Timeline>> {
        lock(&self.state).open.get(room).map(|warm| warm.timeline)
    }

    /// Drops every preload whose deadline has passed. Called on each access to the slots,
    /// so an expired preload is never opened even if its expiry task has not run yet.
    pub(super) fn purge_expired_preloads(&self) {
        let now = tokio::time::Instant::now();
        lock(&self.state)
            .preloaded
            .entries
            .retain(|(_, preloaded)| preloaded.expires > now);
    }

    /// The preloaded timeline of `room` and the value it was built with, if any and not
    /// expired. Does not mark it recent.
    fn peek_preloaded(&self, room: &RoomId) -> Option<(Arc<Timeline>, bool)> {
        self.purge_expired_preloads();
        lock(&self.state)
            .preloaded
            .peek(room)
            .map(|preloaded| (preloaded.timeline.clone(), preloaded.show_hidden))
    }

    /// Takes the preloaded timeline of `room` out of its slot, if any and not expired.
    fn take_preloaded(&self, room: &RoomId) -> Option<(Arc<Timeline>, bool)> {
        self.purge_expired_preloads();
        lock(&self.state)
            .preloaded
            .take(room)
            .map(|preloaded| (preloaded.timeline, preloaded.show_hidden))
    }

    /// The preloaded timeline of `room`, if any. Test only.
    #[cfg(test)]
    fn preloaded_timeline(&self, room: &RoomId) -> Option<Arc<Timeline>> {
        self.peek_preloaded(room).map(|(timeline, _)| timeline)
    }

    /// The rooms with a preloaded timeline, most recent first. Test only.
    #[cfg(test)]
    fn preloaded_rooms(&self) -> Vec<RoomId> {
        self.purge_expired_preloads();
        lock(&self.state).preloaded.keys_where(|_| true)
    }

    /// How long a stored preload is kept.
    fn preload_ttl(&self) -> Duration {
        lock(&self.state).preload_ttl
    }

    /// Claims the one preload flight for `room` and returns its id. `None` when `room` is
    /// already open, preloaded or being preloaded. A flight building another room is
    /// superseded: its result will be discarded instead of stored. `slots` is the number of
    /// preloaded rooms the level keeps: the stored ones are trimmed to it at once.
    fn claim_preload(&self, room: &RoomId, slots: usize) -> Option<u64> {
        self.purge_expired_preloads();
        let mut state = lock(&self.state);
        state.preloaded.resize(slots);
        if state.open.contains(room) || state.preloaded.contains(room) {
            return None;
        }
        if state
            .preload_flight
            .as_ref()
            .is_some_and(|(_, building)| building == room)
        {
            return None;
        }
        state.preload_seq = state.preload_seq.wrapping_add(1);
        let id = state.preload_seq;
        state.preload_flight = Some((id, room.clone()));
        Some(id)
    }

    /// Whether the flight `id` building `room` is still the current one.
    fn preload_current(&self, id: u64, room: &RoomId) -> bool {
        lock(&self.state).preload_flight.as_ref() == Some(&(id, room.clone()))
    }

    /// Ends the flight `id`, unless a newer one has replaced it.
    fn clear_preload_flight(&self, id: u64) {
        let mut state = lock(&self.state);
        if state
            .preload_flight
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            state.preload_flight = None;
        }
    }

    /// Stores `timeline` as the preload of `room` when the flight `id` is still current,
    /// the registry is still under `generation`, and the room was not opened or preloaded
    /// meanwhile. The flight ends either way. Returns whether it was stored.
    fn store_preloaded(
        &self,
        room: &RoomId,
        timeline: Arc<Timeline>,
        show_hidden: bool,
        id: u64,
        generation: u64,
        slots: usize,
    ) -> bool {
        let mut state = lock(&self.state);
        let current = state.preload_flight.as_ref() == Some(&(id, room.clone()));
        if current {
            state.preload_flight = None;
        }
        if !current || state.generation != generation {
            return false;
        }
        if state.open.contains(room) || state.preloaded.contains(room) {
            return false;
        }
        state.preloaded.resize(slots);
        let ttl = state.preload_ttl;
        state.preloaded.insert(
            room.clone(),
            Preloaded {
                timeline,
                show_hidden,
                expires: tokio::time::Instant::now() + ttl,
                id,
            },
            |_| false,
        );
        true
    }

    /// Drops the preload of `room` when it is the one the flight `id` stored.
    fn expire_preload(&self, room: &RoomId, id: u64) {
        let mut state = lock(&self.state);
        let stored = state
            .preloaded
            .peek(room)
            .is_some_and(|preloaded| preloaded.id == id);
        if stored {
            state.preloaded.remove(room);
        }
    }

    /// Drops every preload and the flight in progress: they belong to a client that is gone,
    /// or to a cache the SDK has cleared.
    fn drop_preloaded(&self) {
        let mut state = lock(&self.state);
        state.preloaded = Lru::new(PRELOAD_SLOTS);
        state.preload_flight = None;
    }

    /// The open timeline of thread `root` of `room`, if any. Marks it most recent.
    fn cached_thread(&self, room: &RoomId, root: &OwnedEventId) -> Option<Arc<Timeline>> {
        lock(&self.state)
            .threads
            .get(&(room.clone(), root.clone()))
            .map(|warm| warm.timeline)
    }

    /// The open timelines built with a value of "show hidden events" other than
    /// `show_hidden`: the rooms, and the threads as (room, root).
    fn stale(&self, show_hidden: bool) -> (Vec<RoomId>, Vec<(RoomId, OwnedEventId)>) {
        let state = lock(&self.state);
        (
            state
                .open
                .keys_where(|warm| warm.show_hidden != show_hidden),
            state
                .threads
                .keys_where(|warm| warm.show_hidden != show_hidden),
        )
    }

    /// Whether the open timeline of `room` is still built with another value than
    /// `show_hidden`. Checked again under the focus lock before a rebuild.
    fn room_is_stale(&self, room: &RoomId, show_hidden: bool) -> bool {
        lock(&self.state)
            .open
            .get(room)
            .is_some_and(|warm| warm.show_hidden != show_hidden)
    }

    /// The open thread timelines of `room`, most recent first. Not marked recent.
    fn open_threads(&self, room: &RoomId) -> Vec<Arc<Timeline>> {
        lock(&self.state)
            .threads
            .entries
            .iter()
            .filter(|((owner, _), _)| owner == room)
            .map(|(_, warm)| Arc::clone(&warm.timeline))
            .collect()
    }

    /// The thread counterpart of `room_is_stale`.
    fn thread_is_stale(&self, room: &RoomId, root: &OwnedEventId, show_hidden: bool) -> bool {
        lock(&self.state)
            .threads
            .get(&(room.clone(), root.clone()))
            .is_some_and(|warm| warm.show_hidden != show_hidden)
    }

    /// The focus `room`'s timeline must be built with: an event, or live when `None`.
    fn focus_of(&self, room: &RoomId) -> Option<OwnedEventId> {
        lock(&self.state).focus.get(room).cloned()
    }

    /// The current generation. Read it before building a timeline, and pass it to `keep`.
    fn generation(&self) -> u64 {
        lock(&self.state).generation
    }

    /// The undecryptable-event hook every timeline of `client` is built with: one manager
    /// per client, reported on the core's event channel. A client change drops it.
    fn utd_hook(&self, ctx: &CoreCtx, client: &Client) -> Arc<UtdHookManager> {
        let mut state = lock(&self.state);
        let utd = state.utd.get_or_insert_with(|| {
            Arc::new(UtdHookManager::new(
                Arc::new(UtdHook::new(ctx.clone())),
                client.clone(),
            ))
        });
        Arc::clone(utd)
    }

    /// Keeps `timeline` as the open timeline of `room` and returns the one kept: a
    /// concurrent build may have stored one already. A timeline built under another
    /// generation (the client was dropped meanwhile) is returned but not stored.
    fn keep(
        &self,
        room: &RoomId,
        timeline: Arc<Timeline>,
        show_hidden: bool,
        generation: u64,
    ) -> Arc<Timeline> {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return timeline;
        }
        if let Some(existing) = state.open.get(room) {
            return existing.timeline;
        }
        state.store(room, Arc::clone(&timeline), show_hidden);
        timeline
    }

    /// The thread counterpart of `keep`: stores `timeline` as the open timeline of thread
    /// `root` of `room`, under the same generation rule.
    fn keep_thread(
        &self,
        room: &RoomId,
        root: &OwnedEventId,
        timeline: Arc<Timeline>,
        show_hidden: bool,
        generation: u64,
    ) -> Arc<Timeline> {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return timeline;
        }
        if let Some(existing) = state.threads.get(&(room.clone(), root.clone())) {
            return existing.timeline;
        }
        state.store_thread(room, root, Arc::clone(&timeline), show_hidden);
        timeline
    }

    /// Makes `timeline` the open timeline of `room` with focus `target`. When a list of
    /// `room` runs, it is asked to re-subscribe, and the returned ack tells when it has. Refused
    /// when the room was closed after `request`: the check and the store share one lock.
    fn replace(
        &self,
        room: &RoomId,
        target: Option<OwnedEventId>,
        timeline: Arc<Timeline>,
        show_hidden: bool,
        request: Option<RequestId>,
    ) -> Result<Option<Ack>, Failure> {
        let mut state = lock(&self.state);
        let last = state.focus_applied.get(room).copied();
        if last.zip(request).is_some_and(|(last, asked)| last > asked) {
            return Err(Failure::Superseded);
        }
        // Returning from an event focus to the live timeline keeps the list in place: the
        // producer sends only the differences between the old and the new snapshot.
        let smooth = target.is_none() && state.focus.contains_key(room);
        match target {
            Some(target) => state.focus.insert(room.clone(), target),
            None => state.focus.remove(room),
        };
        state.store(room, timeline, show_hidden);
        Ok(request_resubscribe(
            &state,
            &ListKey::Timeline(room.clone()),
            smooth,
        ))
    }

    /// `replace` for a rebuild: stores `timeline` only while the registry is still under
    /// `generation`. The check and the store share one lock, so a client change cannot fall
    /// between them. Returns `false` when nothing was stored. A list of `room` is asked to
    /// re-subscribe; the rebuild does not wait for its `Reset`.
    fn replace_if(
        &self,
        generation: u64,
        room: &RoomId,
        target: Option<OwnedEventId>,
        timeline: Arc<Timeline>,
        show_hidden: bool,
    ) -> bool {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return false;
        }
        // Closed meanwhile: the focus is not brought back.
        if target.is_some() && state.focus.get(room) != target.as_ref() {
            return true;
        }
        match target {
            Some(target) => state.focus.insert(room.clone(), target),
            None => state.focus.remove(room),
        };
        state.store(room, timeline, show_hidden);
        request_resubscribe(&state, &ListKey::Timeline(room.clone()), false);
        true
    }

    /// The thread counterpart of `replace_if`: stores `timeline` as the open timeline of
    /// thread `root` of `room` under the same generation rule, and asks its running list,
    /// if any, to re-subscribe. Returns `false` when nothing was stored.
    fn replace_thread_if(
        &self,
        generation: u64,
        room: &RoomId,
        root: &OwnedEventId,
        timeline: Arc<Timeline>,
        show_hidden: bool,
    ) -> bool {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return false;
        }
        state.store_thread(room, root, timeline, show_hidden);
        request_resubscribe(&state, &thread_key(room, root), false);
        true
    }

    /// Drops the open timeline of `room` and its focus, so the next open builds it again.
    /// Does nothing when the registry moved to another generation: an entry of the new
    /// generation must not be lost to a rebuild of the old one.
    fn forget(&self, generation: u64, room: &RoomId) {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return;
        }
        state.open.remove(room);
        state.preloaded.remove(room);
        state.focus.remove(room);
    }

    /// The thread counterpart of `forget`: drops the open timeline of thread `root`.
    fn forget_thread(&self, generation: u64, room: &RoomId, root: &OwnedEventId) {
        let mut state = lock(&self.state);
        if state.generation != generation {
            return;
        }
        state.threads.remove(&(room.clone(), root.clone()));
    }

    /// The lock that serialises the focus commands of `room`. The std mutex is only held
    /// to clone the `Arc`, never across an await.
    fn focus_lock(&self, room: &RoomId) -> Arc<AsyncMutex<()>> {
        let mut state = lock(&self.state);
        let entry = state
            .focus_locks
            .entry(room.clone())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())));
        Arc::clone(entry)
    }

    /// Whether a focus newer than `request` was already applied to `room`.
    fn superseded(&self, room: &RoomId, request: RequestId) -> bool {
        lock(&self.state)
            .focus_applied
            .get(room)
            .is_some_and(|applied| *applied > request)
    }

    /// Records `request` as the last focus applied to `room`, unless it was closed since.
    fn record_focus(&self, room: &RoomId, request: RequestId) {
        let mut state = lock(&self.state);
        let last = state.focus_applied.entry(room.clone()).or_insert(request);
        *last = request.max(*last);
    }

    /// `room` was closed by the command `request`: its focus is forgotten with its timeline, and
    /// the older focus commands still to run are superseded. A newer focus stays: the room was
    /// opened again.
    fn unfocus(&self, room: &RoomId, request: RequestId) {
        if self.superseded(room, request) {
            return;
        }
        self.record_focus(room, request);
        let mut state = lock(&self.state);
        if state.focus.remove(room).is_some() {
            state.open.remove(room);
        }
    }

    /// Registers the running list `key`, replacing the bookkeeping of an older one.
    fn start(&self, key: &ListKey) -> Run {
        let mut state = lock(&self.state);
        state.next_id += 1;
        let id = state.next_id;
        let requested = watch::Sender::new(0);
        let smooth = watch::Sender::new(false);
        let applied = Arc::new(watch::Sender::new(0));
        let run = Run {
            id,
            requested: requested.subscribe(),
            smooth: smooth.subscribe(),
            applied: Arc::clone(&applied),
        };
        state.producers.insert(
            key.clone(),
            Producer {
                id,
                requested,
                smooth,
                applied,
            },
        );
        run
    }

    /// Forgets the list `id` under `key`, unless a newer list has replaced it.
    fn stop(&self, key: &ListKey, id: u64) {
        let mut state = lock(&self.state);
        if state.producers.get(key).is_some_and(|p| p.id == id) {
            state.producers.remove(key);
        }
    }

    /// The rooms whose live timeline list runs: the rooms on screen.
    fn watched_rooms(&self) -> BTreeSet<RoomId> {
        lock(&self.state)
            .producers
            .keys()
            .filter_map(|key| match key {
                ListKey::Timeline(room) => Some(room.clone()),
                _ => None,
            })
            .collect()
    }

    /// Asks the running list `key`, if any, to open its timeline again: its snapshot is read
    /// anew, with the poll ends checked since. Does not wait for the new `Reset`.
    pub(super) fn restart(&self, key: &ListKey) {
        request_resubscribe(&lock(&self.state), key, false);
    }

    /// The verdicts on the poll ends of the registry. Clones share the same verdicts.
    pub(super) fn ends(&self) -> PollEnds {
        lock(&self.state).ends.clone()
    }

    /// Starts the task that drops every timeline on each client change, so a logout, a
    /// login, or a switch of account all start from nothing, and the task that rebuilds the
    /// open timelines when the "show hidden events" setting changes. Started once per
    /// registry, on first use.
    ///
    /// The tasks are registered with the core under `timeline.watch`, `timeline.hidden` and
    /// `timeline.ignored`:
    /// they are aborted when the core stops, so they live as long as the core, not longer.
    fn ensure_watcher(&self, ctx: &CoreCtx) {
        {
            let mut state = lock(&self.state);
            if state.watching {
                return;
            }
            state.watching = true;
        }
        let mut changes = ctx.client_changes();
        let reg = self.clone();
        let watch_ctx = ctx.clone();
        let task = tokio::spawn(async move {
            // A watch keeps only the latest value: a logout then a login between two
            // polls shows up as one change, which must still drop everything.
            while changes.changed().await.is_ok() {
                reg.drop_all(&watch_ctx);
            }
        });
        ctx.replace_task("timeline.watch", task.abort_handle());
        // Subscribed here rather than in the task, so no change emitted after this call is missed.
        let events = ctx.subscribe_events();
        let hidden = tokio::spawn(self.clone().watch_hidden_events(ctx.clone(), events));
        ctx.replace_task("timeline.hidden", hidden.abort_handle());
        let ignored = tokio::spawn(self.clone().watch_ignored(ctx.clone()));
        ctx.replace_task("timeline.ignored", ignored.abort_handle());
    }

    /// Rebuilds the open timelines when the "show hidden events" setting changes. The setting is
    /// read on each change seen and after a lag (events missed). Only the timelines built with
    /// another value are rebuilt, so a change that does not move the value costs nothing.
    async fn watch_hidden_events(self, ctx: CoreCtx, mut events: broadcast::Receiver<Event>) {
        let key = crate::api::settings::SHOW_HIDDEN_EVENTS.key;
        loop {
            let check = match events.recv().await {
                Ok(Event::Settings(SettingsEvt::Changed { key: changed, .. })) => changed == key,
                Ok(_) => false,
                Err(RecvError::Lagged(_)) => true,
                Err(RecvError::Closed) => return,
            };
            if check {
                let now = hidden_events_shown(&ctx).await;
                self.rebuild_open(&ctx, now).await;
            }
        }
    }

    /// Rebuilds the open timelines (rooms and threads) built with a value of "show hidden
    /// events" other than `show_hidden`. A room keeps its focus, and its running list
    /// re-subscribes, so it sends a `Reset`. The setting is read again after each pass: a
    /// timeline opened during the pass with the old value is caught by the next one, at most
    /// `REBUILD_PASSES` passes. Work stops when the client changes meanwhile.
    async fn rebuild_open(&self, ctx: &CoreCtx, mut show_hidden: bool) {
        for _ in 0..REBUILD_PASSES {
            if !self.rebuild_pass(ctx, show_hidden, false).await {
                return;
            }
            show_hidden = hidden_events_shown(ctx).await;
            let (rooms, threads) = self.stale(show_hidden);
            if rooms.is_empty() && threads.is_empty() {
                return;
            }
        }
        tracing::warn!("open timelines still built with another setting after the passes");
    }

    /// Rebuilds the open timelines after the ignore list changed: all of them, not only the
    /// stale ones. The SDK has cleared its cached events for the change, so each rebuilt
    /// timeline is refilled from the server first (see `refill`). The other rooms are refilled
    /// after them, for the room list's previews.
    async fn rebuild_all(&self, ctx: &CoreCtx) {
        // The SDK cleared its cached events for the change: a preload built before it would
        // serve an emptied cache, so the slots are dropped (the next hover re-warms).
        self.drop_preloaded();
        let show_hidden = hidden_events_shown(ctx).await;
        self.rebuild_pass(ctx, show_hidden, true).await;
        if let Some(client) = ctx.client() {
            refill_rooms(&client).await;
        }
    }

    /// Follows the ignore list of the client, across client changes, and rebuilds the open
    /// timelines each time the list arrives in sync. The SDK's observable of the list is not
    /// used: it ends as soon as it is polled before the list was ever set, so the first ignore
    /// would go unseen.
    async fn watch_ignored(self, ctx: CoreCtx) {
        let mut changes = ctx.client_changes();
        loop {
            let Some(client) = ctx.client() else {
                if changes.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let watch = IgnoredWatch::new(&client);
            loop {
                tokio::select! {
                    () = watch.changed.notified() => self.rebuild_all(&ctx).await,
                    changed = changes.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        break;
                    }
                }
            }
        }
    }

    /// Every open timeline: the rooms, and the threads as (room, root).
    fn open_keys(&self) -> (Vec<RoomId>, Vec<(RoomId, OwnedEventId)>) {
        let state = lock(&self.state);
        (
            state.open.keys_where(|_| true),
            state.threads.keys_where(|_| true),
        )
    }

    /// One pass of `rebuild_open`. Returns `false` when it stopped because the client is gone
    /// or changed: nothing built for it is stored. `all` rebuilds every open timeline, and
    /// refills each one from the server (see `refill`).
    async fn rebuild_pass(&self, ctx: &CoreCtx, show_hidden: bool, all: bool) -> bool {
        // Read before the client, as `open` does: a client change after this point makes
        // `replace_if` and `replace_thread_if` refuse what was built for the old client.
        let generation = self.generation();
        let Some(client) = ctx.client() else {
            return false;
        };
        let (rooms, threads) = if all {
            self.open_keys()
        } else {
            self.stale(show_hidden)
        };
        for room in rooms {
            // Held as a focus command holds it, so a focus change of the room waits for it.
            let room_lock = self.focus_lock(&room);
            let _turn = room_lock.lock().await;
            if !all && !self.room_is_stale(&room, show_hidden) {
                continue;
            }
            let sdk_room = match sdk_room(&client, &room) {
                Ok(sdk_room) => sdk_room,
                Err(err) => {
                    tracing::warn!(error = ?err, "open timeline dropped: not rebuilt");
                    self.forget(generation, &room);
                    continue;
                }
            };
            let target = self.focus_of(&room);
            let built = build(
                &sdk_room,
                target.clone(),
                self.utd_hook(ctx, &client),
                show_hidden,
                Arc::clone(ctx.thread_members()),
            )
            .await;
            let timeline = match built {
                Ok(timeline) => timeline,
                Err(err) => {
                    tracing::warn!(error = %err, "open timeline dropped: not rebuilt");
                    self.forget(generation, &room);
                    continue;
                }
            };
            if all {
                refill(&timeline).await;
            }
            if !self.replace_if(generation, &room, target, timeline, show_hidden) {
                return false;
            }
        }
        for (room, root) in threads {
            if !all && !self.thread_is_stale(&room, &root, show_hidden) {
                continue;
            }
            let sdk_room = match sdk_room(&client, &room) {
                Ok(sdk_room) => sdk_room,
                Err(err) => {
                    tracing::warn!(error = ?err, "open thread dropped: not rebuilt");
                    self.forget_thread(generation, &room, &root);
                    continue;
                }
            };
            let focus = TimelineFocus::Thread {
                thread_id: root.clone(),
            };
            let built = build_focused(
                &sdk_room,
                focus,
                self.utd_hook(ctx, &client),
                show_hidden,
                None,
            )
            .await;
            let timeline = match built {
                Ok(timeline) => timeline,
                Err(err) => {
                    tracing::warn!(error = %err, "open thread dropped: not rebuilt");
                    self.forget_thread(generation, &room, &root);
                    continue;
                }
            };
            if all {
                refill(&timeline).await;
            }
            if !self.replace_thread_if(generation, &room, &root, timeline, show_hidden) {
                return false;
            }
        }
        true
    }

    /// Drops every warm timeline and focus, cancels the lists of the running ones, and
    /// aborts the typing watch: all of them belong to the account that is gone.
    fn drop_all(&self, ctx: &CoreCtx) {
        let keys: Vec<ListKey> = {
            let mut state = lock(&self.state);
            state.generation = state.generation.wrapping_add(1);
            state.open = Lru::new(WARM);
            state.threads = Lru::new(WARM_THREADS);
            state.preloaded = Lru::new(PRELOAD_SLOTS);
            state.preload_flight = None;
            state.focus.clear();
            state.focus_locks.clear();
            state.focus_applied.clear();
            state.utd = None;
            state.ends = PollEnds::default();
            state.producers.drain().map(|(key, _)| key).collect()
        };
        for key in keys {
            ctx.lists().cancel(&key);
        }
        ctx.set_timeline_rooms(BTreeSet::new());
        // Registered by receipts::watch_typing under this key.
        ctx.abort_task("timeline.typing");
    }
}

/// Most-recent-first cache of entries. It holds at most `capacity` entries that are
/// not pinned.
#[derive(Debug)]
struct Lru<K, V> {
    entries: VecDeque<(K, V)>,
    capacity: usize,
}

impl<K: PartialEq + Clone, V: Clone> Lru<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
        }
    }

    /// The keys whose value satisfies `pred`, most recent first.
    fn keys_where(&self, pred: impl Fn(&V) -> bool) -> Vec<K> {
        self.entries
            .iter()
            .filter(|(_, value)| pred(value))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Whether an entry sits under `key`, without marking it recent.
    fn contains(&self, key: &K) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// The value under `key`, if any, without marking it recent.
    fn peek(&self, key: &K) -> Option<&V> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value)
    }

    /// Removes and returns the value under `key`, if any.
    fn take(&mut self, key: &K) -> Option<V> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        self.entries.remove(index).map(|(_, value)| value)
    }

    /// Removes the entry under `key`, if any.
    fn remove(&mut self, key: &K) {
        if let Some(index) = self.entries.iter().position(|(k, _)| k == key) {
            self.entries.remove(index);
        }
    }

    /// The value under `key`, which becomes the most recent.
    fn get(&mut self, key: &K) -> Option<V> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        let value = entry.1.clone();
        self.entries.push_front(entry);
        Some(value)
    }

    /// Changes the capacity, dropping the least recent entries beyond it.
    fn resize(&mut self, capacity: usize) {
        self.capacity = capacity;
        self.entries.truncate(capacity);
    }

    /// Stores `value` under `key` as the most recent. When that makes the cache too big,
    /// removes and returns the least recent entry that `pinned` does not hold.
    fn insert(&mut self, key: K, value: V, pinned: impl Fn(&K) -> bool) -> Option<(K, V)> {
        if let Some(index) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(index);
        }
        self.entries.push_front((key, value));
        if self.entries.len() <= self.capacity {
            return None;
        }
        // Index 0 is the entry just stored: it is never the one evicted.
        let index = (1..self.entries.len())
            .rev()
            .find(|&index| !pinned(&self.entries[index].0))?;
        self.entries.remove(index)
    }
}

mod access;
mod open;
mod paginate;
mod preload;
mod produce;
mod thread_rows;

pub(super) use access::*;
pub(super) use open::*;
pub(super) use paginate::*;
pub(super) use preload::*;
pub(super) use produce::*;
pub(super) use thread_rows::*;

#[cfg(test)]
mod tests;
