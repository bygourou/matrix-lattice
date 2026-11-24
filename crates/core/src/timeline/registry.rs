//! Open timelines: one per room, the 3 most recent kept warm (W3.1).
//!
//! The registry is shared: the producer task of a list holds a clone, so every clone
//! reads and writes the same state.

use std::collections::{HashMap, VecDeque};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eyeball_im::VectorDiff;
use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk_ui::timeline::{
    RoomExt, Timeline, TimelineEventFocusThreadMode, TimelineEventItemId, TimelineFocus,
    TimelineItem as SdkItem,
};
use matrix_sdk_ui::unable_to_decrypt_hook::UtdHookManager;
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
use super::{TimelineError, item};

/// How many timelines stay open, most recent first. Rooms with a running list do not
/// count against it: they are never evicted.
const WARM: usize = 3;

/// How many thread timelines stay open, most recent first. Threads with a running list do
/// not count against it, as with rooms.
const WARM_THREADS: usize = 3;

/// Events loaded on each side of a focused event.
const FOCUS_CONTEXT: u16 = 20;

/// How long `focus` waits for the running list to send its new `Reset`.
const ACK_TIMEOUT: Duration = Duration::from_secs(5);

/// How many passes `rebuild_open` makes before it logs the timelines still stale.
const REBUILD_PASSES: usize = 3;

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

#[derive(Debug)]
struct State {
    /// The open timelines, most recent first.
    open: Lru<RoomId, Warm>,
    /// The open thread timelines, most recent first, by room and thread root.
    threads: Lru<(RoomId, OwnedEventId), Warm>,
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
    /// Last `requested` generation the list has sent a `Reset` for.
    applied: Arc<watch::Sender<u64>>,
}

/// What a running list gets from `Registry::start`.
struct Run {
    id: u64,
    requested: watch::Receiver<u64>,
    applied: Arc<watch::Sender<u64>>,
}

/// Removes a list's `Producer` when the list ends, however it ends.
struct Running {
    reg: Registry,
    key: ListKey,
    id: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.reg.stop(&self.key, self.id);
    }
}

/// Asks the running list `key`, if any, to re-subscribe. The ack tells when it has sent its
/// new `Reset`.
fn request_resubscribe(state: &State, key: &ListKey) -> Option<Ack> {
    let producer = state.producers.get(key)?;
    let applied = producer.applied.subscribe();
    let mut generation = 0;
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
    /// `room` runs, it is asked to re-subscribe, and the returned ack tells when it has.
    fn replace(
        &self,
        room: &RoomId,
        target: Option<OwnedEventId>,
        timeline: Arc<Timeline>,
        show_hidden: bool,
    ) -> Option<Ack> {
        let mut state = lock(&self.state);
        match target {
            Some(target) => state.focus.insert(room.clone(), target),
            None => state.focus.remove(room),
        };
        state.store(room, timeline, show_hidden);
        request_resubscribe(&state, &ListKey::Timeline(room.clone()))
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
        match target {
            Some(target) => state.focus.insert(room.clone(), target),
            None => state.focus.remove(room),
        };
        state.store(room, timeline, show_hidden);
        request_resubscribe(&state, &ListKey::Timeline(room.clone()));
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
        request_resubscribe(&state, &thread_key(room, root));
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

    /// Records `request` as the last focus applied to `room`.
    fn record_focus(&self, room: &RoomId, request: RequestId) {
        lock(&self.state)
            .focus_applied
            .insert(room.clone(), request);
    }

    /// Registers the running list `key`, replacing the bookkeeping of an older one.
    fn start(&self, key: &ListKey) -> Run {
        let mut state = lock(&self.state);
        state.next_id += 1;
        let id = state.next_id;
        let requested = watch::Sender::new(0);
        let applied = Arc::new(watch::Sender::new(0));
        let run = Run {
            id,
            requested: requested.subscribe(),
            applied: Arc::clone(&applied),
        };
        state.producers.insert(
            key.clone(),
            Producer {
                id,
                requested,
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

    /// Asks the running list `key`, if any, to open its timeline again: its snapshot is read
    /// anew, with the poll ends checked since. Does not wait for the new `Reset`.
    pub(super) fn restart(&self, key: &ListKey) {
        request_resubscribe(&lock(&self.state), key);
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
    /// The tasks are registered with the core under `timeline.watch` and `timeline.hidden`:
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
            if !self.rebuild_pass(ctx, show_hidden).await {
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

    /// One pass of `rebuild_open`. Returns `false` when it stopped because the client is gone
    /// or changed: nothing built for it is stored.
    async fn rebuild_pass(&self, ctx: &CoreCtx, show_hidden: bool) -> bool {
        // Read before the client, as `open` does: a client change after this point makes
        // `replace_if` and `replace_thread_if` refuse what was built for the old client.
        let generation = self.generation();
        let Some(client) = ctx.client() else {
            return false;
        };
        let (rooms, threads) = self.stale(show_hidden);
        for room in rooms {
            // Held as a focus command holds it, so a focus change of the room waits for it.
            let room_lock = self.focus_lock(&room);
            let _turn = room_lock.lock().await;
            if !self.room_is_stale(&room, show_hidden) {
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
            if !self.replace_if(generation, &room, target, timeline, show_hidden) {
                return false;
            }
        }
        for (room, root) in threads {
            if !self.thread_is_stale(&room, &root, show_hidden) {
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
                root_event_id: root.clone(),
            };
            let built =
                build_focused(&sdk_room, focus, self.utd_hook(ctx, &client), show_hidden).await;
            let timeline = match built {
                Ok(timeline) => timeline,
                Err(err) => {
                    tracing::warn!(error = %err, "open thread dropped: not rebuilt");
                    self.forget_thread(generation, &room, &root);
                    continue;
                }
            };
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

/// Why a timeline could not be served.
#[derive(Debug)]
pub(super) enum Failure {
    Timeline(TimelineError),
    InvalidRoomId,
}

impl From<TimelineError> for Failure {
    fn from(err: TimelineError) -> Self {
        Self::Timeline(err)
    }
}

impl Failure {
    /// The kind the UI shows for this failure.
    pub(super) fn kind(&self) -> ErrorKind {
        match self {
            Self::Timeline(err) => err.kind(),
            Self::InvalidRoomId => ErrorKind::Other("invalid room id".to_owned()),
        }
    }
}

/// The SDK form of the event id `id`: a malformed one is `InvalidEventId`.
pub(super) fn parse_event(id: &EventId) -> Result<OwnedEventId, Failure> {
    OwnedEventId::try_from(id.as_str())
        .map_err(|_| Failure::Timeline(TimelineError::InvalidEventId))
}

/// The logged-in client, or `NotLoggedIn`.
fn client(ctx: &CoreCtx) -> Result<Client, TimelineError> {
    ctx.client().ok_or(TimelineError::NotLoggedIn)
}

/// The logged-in user, or `NotLoggedIn`.
fn own_user(ctx: &CoreCtx) -> Result<OwnedUserId, TimelineError> {
    client(ctx)?
        .user_id()
        .map(ToOwned::to_owned)
        .ok_or(TimelineError::NotLoggedIn)
}

/// The SDK room of `room`: `InvalidRoomId` when the id is malformed, `RoomNotFound`
/// when the client does not know the room.
fn sdk_room(client: &Client, room: &RoomId) -> Result<matrix_sdk::Room, Failure> {
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| Failure::InvalidRoomId)?;
    client
        .get_room(&id)
        .ok_or(Failure::Timeline(TimelineError::RoomNotFound))
}

/// Builds a timeline of `sdk_room`: focused on `target`, or live when `None`. Undecryptable
/// events are reported through `utd` (see `Registry::utd_hook`). `show_hidden` is the
/// "show hidden events" setting (see `hidden_events_shown`).
async fn build(
    sdk_room: &matrix_sdk::Room,
    target: Option<OwnedEventId>,
    utd: Arc<UtdHookManager>,
    show_hidden: bool,
) -> Result<Arc<Timeline>, TimelineError> {
    let focus = match target {
        Some(target) => TimelineFocus::Event {
            target,
            num_context_events: FOCUS_CONTEXT,
            thread_mode: TimelineEventFocusThreadMode::Automatic {
                hide_threaded_events: true,
            },
        },
        // Thread replies live in the thread view (`ListKey::Thread`); the main timeline shows
        // only their root with its summary, like Element.
        None => TimelineFocus::Live {
            hide_threaded_events: true,
        },
    };
    build_focused(sdk_room, focus, utd, show_hidden).await
}

/// Builds a timeline of `sdk_room` with the SDK focus `focus`. Undecryptable events are
/// reported through `utd`. With `show_hidden` every event is kept (the SDK default filter
/// is replaced), otherwise the SDK default filter applies.
async fn build_focused(
    sdk_room: &matrix_sdk::Room,
    focus: TimelineFocus,
    utd: Arc<UtdHookManager>,
    show_hidden: bool,
) -> Result<Arc<Timeline>, TimelineError> {
    let builder = sdk_room
        .timeline_builder()
        .with_focus(focus)
        .with_unable_to_decrypt_hook(utd);
    let builder = if show_hidden {
        builder.event_filter(|_event, _rules| true)
    } else {
        builder
    };
    let timeline = builder.build().await?;
    Ok(Arc::new(timeline))
}

/// The open timeline of `room`, building it if needed.
async fn open(reg: &Registry, ctx: &CoreCtx, room: &RoomId) -> Result<Arc<Timeline>, Failure> {
    reg.ensure_watcher(ctx);
    // Read before the client: a logout after this point makes `keep` refuse the result.
    let generation = reg.generation();
    let client = client(ctx)?;
    if let Some(timeline) = reg.cached(room) {
        return Ok(timeline);
    }
    let sdk_room = sdk_room(&client, room)?;
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build(
        &sdk_room,
        reg.focus_of(room),
        reg.utd_hook(ctx, &client),
        show_hidden,
    )
    .await?;
    Ok(reg.keep(room, timeline, show_hidden, generation))
}

/// The open timeline of thread `root` of `room`, building it if needed. A thread timeline
/// is focused on its root, so it holds the root and the replies the SDK has loaded.
async fn open_thread(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    root: &OwnedEventId,
) -> Result<Arc<Timeline>, Failure> {
    reg.ensure_watcher(ctx);
    let generation = reg.generation();
    let client = client(ctx)?;
    if let Some(timeline) = reg.cached_thread(room, root) {
        return Ok(timeline);
    }
    let sdk_room = sdk_room(&client, room)?;
    let focus = TimelineFocus::Thread {
        root_event_id: root.clone(),
    };
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build_focused(&sdk_room, focus, reg.utd_hook(ctx, &client), show_hidden).await?;
    Ok(reg.keep_thread(room, root, timeline, show_hidden, generation))
}

/// The open timeline of `source`, building it if needed.
async fn open_source(
    reg: &Registry,
    ctx: &CoreCtx,
    source: &Source,
) -> Result<Arc<Timeline>, Failure> {
    match source {
        Source::Room(room) => open(reg, ctx, room).await,
        Source::Thread { room, root } => open_thread(reg, ctx, room, root).await,
    }
}

/// The timeline of thread `root` of `room`, built or cached and marked most recent. Used
/// to send into the thread and to paginate it.
pub(super) async fn thread(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    root: &EventId,
) -> Result<Arc<Timeline>, Failure> {
    let root = parse_event(root)?;
    open_thread(reg, ctx, room, &root).await
}

/// The timeline of `room` to send into: always the live one. A room focused on an event
/// is first returned to live, and the list waits until it sent the new `Reset`. The flag
/// tells whether that happened.
pub(super) async fn live_for_send(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<(Arc<Timeline>, bool), TimelineError> {
    live(reg, ctx, room).await.map_err(to_error)
}

/// The timeline `room` is shown with: the focused one, or the live one when no focus is
/// set. Built if needed, and marked most recent.
pub(super) async fn current(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, TimelineError> {
    open(reg, ctx, room).await.map_err(to_error)
}

/// The timeline that holds the item `target` of `room`, for the commands that act on one
/// event (edit, redact, reactions). The main timeline holds the items of the room, but not
/// the thread replies (`hide_threaded_events`): those are in the open thread timelines. So
/// this is the main timeline when it has the item, else the first open thread timeline that
/// has it. When none has it, the main timeline is returned, and the SDK reports the error.
pub(super) async fn timeline_of_item(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    target: &TimelineEventItemId,
) -> Result<Arc<Timeline>, TimelineError> {
    let main = current(reg, ctx, room).await?;
    if has_item(&main, target).await {
        return Ok(main);
    }
    for thread in reg.open_threads(room) {
        if has_item(&thread, target).await {
            return Ok(thread);
        }
    }
    Ok(main)
}

/// Whether `timeline` holds the event item `target`, local echoes included.
async fn has_item(timeline: &Timeline, target: &TimelineEventItemId) -> bool {
    match target {
        // The SDK looks the event up by id, from the end: no scan of the whole timeline.
        TimelineEventItemId::EventId(event) => timeline.item_by_event_id(event).await.is_some(),
        TimelineEventItemId::TransactionId(_) => timeline
            .items()
            .await
            .iter()
            .filter_map(|item| item.as_event())
            .any(|event| event.identifier() == *target),
    }
}

/// The live timeline of `room`, whatever its focus. Without a focus it is the open one,
/// so it is cached and marked recent. With a focus the open timeline is the focused one:
/// a fresh live timeline is built and not stored, so the room keeps one open timeline and
/// one list producer. Used by commands that only need the live state (mark read).
pub(super) async fn live_peek(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, TimelineError> {
    if reg.focus_of(room).is_none() {
        return current(reg, ctx, room).await;
    }
    reg.ensure_watcher(ctx);
    let client = client(ctx)?;
    let sdk_room = sdk_room(&client, room).map_err(to_error)?;
    let show_hidden = hidden_events_shown(ctx).await;
    build(&sdk_room, None, reg.utd_hook(ctx, &client), show_hidden).await
}

/// The error a caller sees. A malformed room id is reported as an unknown room.
fn to_error(failure: Failure) -> TimelineError {
    match failure {
        Failure::Timeline(err) => err,
        Failure::InvalidRoomId => TimelineError::RoomNotFound,
    }
}

async fn live(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<(Arc<Timeline>, bool), Failure> {
    if reg.focus_of(room).is_none() {
        return Ok((open(reg, ctx, room).await?, false));
    }
    reg.ensure_watcher(ctx);
    // Held as the focus command holds it, ack wait included, so a rebuild cannot restore
    // the old focus over this one.
    let room_lock = reg.focus_lock(room);
    let _turn = room_lock.lock().await;
    if let Some(ack) = set_focus(reg, ctx, room, None).await? {
        ack.wait().await;
    }
    Ok((open(reg, ctx, room).await?, true))
}

/// Serves `ListKey::Timeline(room)` and `ListKey::Thread`: snapshot as a `Reset`, then
/// every diff.
pub(super) async fn subscribe(reg: &Registry, sub: ListSubscription, ctx: &CoreCtx) {
    let source = match &sub.key {
        ListKey::Timeline(room) => Source::Room(room.clone()),
        ListKey::Thread { room, root } => match OwnedEventId::try_from(root.as_str()) {
            Ok(root) => Source::Thread {
                room: room.clone(),
                root,
            },
            Err(_) => {
                ctx.error(Area::Timeline, None, TimelineError::InvalidEventId.kind());
                return;
            }
        },
        other => {
            tracing::warn!(key = ?other, "timeline area asked for another list");
            return;
        }
    };
    let sink = match sub.into_sink::<TimelineItem>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::warn!(key = ?sub.key, "timeline subscription with the wrong item type");
            return;
        }
    };
    ctx.lists().spawn(
        source.key(),
        produce(reg.clone(), ctx.clone(), source, sink),
    );
}

/// The producer of the list of `source`. It re-opens the timeline and sends a fresh
/// `Reset` whenever the focus changes or the sink asks for a reset.
async fn produce(reg: Registry, ctx: CoreCtx, source: Source, mut sink: ListSink<TimelineItem>) {
    let key = source.key();
    let mut run = reg.start(&key);
    let _running = Running {
        reg: reg.clone(),
        key: key.clone(),
        id: run.id,
    };
    // The checks of the poll ends run as this producer's tasks: they outlive the re-subscribes
    // and end with the list.
    let tasks = CheckTasks::default();
    loop {
        // Read before the timeline is looked up: a focus change from here on is seen by
        // `relay`, which then restarts the loop.
        let generation = *run.requested.borrow_and_update();
        // Read on every (re)subscribe, so a changed setting applies from the next snapshot.
        let strict = exclude_insecure_devices(&ctx).await;
        let opened = async {
            let timeline = open_source(&reg, &ctx, &source).await?;
            let own = own_user(&ctx)?;
            let (items, diffs) = timeline.subscribe().await;
            Ok::<_, Failure>((timeline, own, items, diffs))
        }
        .await;
        let (timeline, own, items, diffs) = match opened {
            Ok(opened) => opened,
            Err(failure) => {
                tracing::warn!(error = ?failure, "timeline list stopped");
                ctx.error(Area::Timeline, None, failure.kind());
                return;
            }
        };
        // `_timeline` stays alive for the whole relay: the diff stream ends with it.
        let checks = EndChecks::new(&reg, &key, timeline.room().clone(), &tasks);
        checks.scan(items.iter().map(|item| item.as_ref()), false);
        let snapshot = items
            .iter()
            .map(|item| item::to_vm_strict(item, &own, strict, checks.ends()))
            .collect();
        if sink.reset(snapshot).await == SinkState::Closed {
            return;
        }
        run.applied.send_replace(generation);
        if relay(&mut sink, diffs, &mut run.requested, &own, strict, &checks).await == Next::Stop {
            return;
        }
    }
}

/// The "exclude insecure devices" setting: it decides the shield of encrypted events.
/// `false` when unset.
async fn exclude_insecure_devices(ctx: &CoreCtx) -> bool {
    crate::settings::device_bool(ctx, crate::api::settings::EXCLUDE_INSECURE_DEVICES, false).await
}

/// The "show hidden events in timeline" setting: a timeline built with it keeps every event.
/// Read on each build, so it applies from the next (re)subscribe.
async fn hidden_events_shown(ctx: &CoreCtx) -> bool {
    let setting = crate::api::settings::SHOW_HIDDEN_EVENTS;
    crate::settings::device_bool(ctx, setting.key, setting.default).await
}

/// What the producer does after a relay ends.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Open the timeline again and send a `Reset`.
    Restart,
    /// The list is over.
    Stop,
}

/// Sends the diffs of one subscription until it must restart or the list is over.
async fn relay(
    sink: &mut ListSink<TimelineItem>,
    diffs: impl Stream<Item = Vec<VectorDiff<Arc<SdkItem>>>>,
    focus: &mut watch::Receiver<u64>,
    own: &OwnedUserId,
    strict: bool,
    checks: &EndChecks,
) -> Next {
    let mut diffs = pin!(diffs);
    loop {
        tokio::select! {
            batch = diffs.next() => {
                let Some(batch) = batch else {
                    return Next::Stop;
                };
                for diff in batch {
                    checks.scan_diff(&diff);
                    match sink.send(list_diff(diff, own, strict, checks.ends())) {
                        SinkState::Sent => {}
                        // The sink's snapshot could not be taken from `items()`: it would
                        // already hold the diffs still queued here. A fresh subscription
                        // gives a consistent snapshot and stream.
                        SinkState::NeedsReset => return Next::Restart,
                        SinkState::Closed => return Next::Stop,
                    }
                }
            }
            changed = focus.changed() => {
                return if changed.is_ok() { Next::Restart } else { Next::Stop };
            }
            () = sink.closed() => return Next::Stop,
        }
    }
}

/// Maps one SDK diff to the list contract, variant by variant.
fn list_diff(
    diff: VectorDiff<Arc<SdkItem>>,
    own: &OwnedUserId,
    strict: bool,
    ends: &PollEnds,
) -> ListDiff<TimelineItem> {
    let convert = |item: &SdkItem| item::to_vm_strict(item, own, strict, ends);
    match diff {
        VectorDiff::Append { values } => {
            ListDiff::Append(values.iter().map(|item| convert(item)).collect())
        }
        VectorDiff::Clear => ListDiff::Clear,
        VectorDiff::PushFront { value } => ListDiff::PushFront(convert(&value)),
        VectorDiff::PushBack { value } => ListDiff::PushBack(convert(&value)),
        VectorDiff::PopFront => ListDiff::PopFront,
        VectorDiff::PopBack => ListDiff::PopBack,
        VectorDiff::Insert { index, value } => ListDiff::Insert {
            index,
            value: convert(&value),
        },
        VectorDiff::Set { index, value } => ListDiff::Set {
            index,
            value: convert(&value),
        },
        VectorDiff::Remove { index } => ListDiff::Remove { index },
        VectorDiff::Truncate { length } => ListDiff::Truncate { length },
        VectorDiff::Reset { values } => {
            ListDiff::Reset(values.iter().map(|item| convert(item)).collect())
        }
    }
}

/// Stops the producer of `room`'s list. The timeline stays open in the cache.
pub(super) fn close(_reg: &Registry, ctx: &CoreCtx, room: &RoomId) {
    ctx.lists().cancel(&ListKey::Timeline(room.clone()));
}

/// Handles `TimelineCmd::PaginateBackwards`.
pub(super) async fn paginate(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    num_events: u16,
    ctx: &CoreCtx,
) {
    match paginate_once(reg, ctx, &room, num_events).await {
        Ok(hit_start) => ctx.emit(Event::Timeline(TimelineEvt::Paginated {
            request,
            room,
            hit_start,
        })),
        Err(failure) => {
            tracing::warn!(error = ?failure, "paginate failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Loads older events of `room`'s timeline. `true` when the start of the room was reached.
async fn paginate_once(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    num_events: u16,
) -> Result<bool, Failure> {
    let timeline = open(reg, ctx, room).await?;
    timeline
        .paginate_backwards(num_events)
        .await
        .map_err(|err| Failure::Timeline(err.into()))
}

/// Handles `TimelineCmd::PaginateThread`. The SDK loads the thread root once the replies
/// are all loaded, so `hit_start` means the start of the thread was reached.
pub(super) async fn paginate_thread(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    root: EventId,
    num_events: u16,
    ctx: &CoreCtx,
) {
    let result: Result<bool, Failure> = async {
        let timeline = thread(reg, ctx, &room, &root).await?;
        timeline
            .paginate_backwards(num_events)
            .await
            .map_err(|err| Failure::Timeline(err.into()))
    }
    .await;
    match result {
        Ok(hit_start) => ctx.emit(Event::Timeline(TimelineEvt::Paginated {
            request,
            room,
            hit_start,
        })),
        Err(failure) => {
            tracing::warn!(error = ?failure, "thread paginate failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Handles `TimelineCmd::Focus`. `Focused` is sent once the running list, if any, has
/// sent its new `Reset`. The focus commands of one room run one at a time; a request
/// older than the focus already applied to the room is refused and changes nothing.
pub(super) async fn focus(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    event: Option<EventId>,
    ctx: &CoreCtx,
) {
    let target = match event
        .map(|id| OwnedEventId::try_from(id.as_str()))
        .transpose()
    {
        Ok(target) => target,
        Err(err) => {
            ctx.error(
                Area::Timeline,
                Some(request),
                ErrorKind::Other(format!("invalid event id: {err}")),
            );
            return;
        }
    };
    // Held until the answer below, ack wait included.
    let room_lock = reg.focus_lock(&room);
    let _turn = room_lock.lock().await;
    if reg.superseded(&room, request) {
        ctx.error(
            Area::Timeline,
            Some(request),
            ErrorKind::Other("superseded by a newer focus".into()),
        );
        return;
    }
    match set_focus(reg, ctx, &room, target).await {
        Ok(ack) => {
            reg.record_focus(&room, request);
            if let Some(ack) = ack {
                ack.wait().await;
            }
            ctx.emit(Event::Timeline(TimelineEvt::Focused { request, room }));
        }
        Err(failure) => {
            tracing::warn!(error = ?failure, "focus failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Builds `room`'s timeline with the new focus and makes it the open one.
async fn set_focus(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    target: Option<OwnedEventId>,
) -> Result<Option<Ack>, Failure> {
    let client = client(ctx)?;
    let sdk_room = sdk_room(&client, room)?;
    let show_hidden = hidden_events_shown(ctx).await;
    let timeline = build(
        &sdk_room,
        target.clone(),
        reg.utd_hook(ctx, &client),
        show_hidden,
    )
    .await?;
    Ok(reg.replace(room, target, timeline, show_hidden))
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;
    use matrix_sdk::deserialized_responses::TimelineEvent;
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomContextResponseTemplate};
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::TimelineHandler;
    use super::*;
    use crate::api::timeline::{EventKey, TextFormat, TextKind, TimelineCmd};
    use crate::api::{LIST_CAPACITY, ListStream, list_channel};
    use crate::ctx::AreaHandler;
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";
    const ROOT: &str = "$root:localhost";

    /// A logged-in client that has joined `ROOM`.
    async fn logged_in_room() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        (server, client)
    }

    /// A core context holding `client`, with a temporary data directory.
    fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    /// Syncs `events` into `ROOM`, with a back-pagination token.
    async fn sync_events(server: &MatrixMockServer, client: &Client, events: Value) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s2",
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] }
                } } }
            })))
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    fn text(id: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// A reply to thread `root`, as the server returns it.
    fn thread_reply(id: &str, root: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_001u64,
            "content": {
                "msgtype": "m.text",
                "body": body,
                "m.relates_to": {
                    "rel_type": "m.thread",
                    "event_id": root,
                    "is_falling_back": true,
                    "m.in_reply_to": { "event_id": root },
                },
            },
        })
    }

    /// Serves the root event `root` and the replies `replies` of a thread, for any room.
    async fn mount_thread(server: &MatrixMockServer, root: Value, replies: Vec<Value>) {
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(root))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": replies,
                "prev_batch": null,
            })))
            .mount(server.server())
            .await;
    }

    /// Waits until the list ends, i.e. its producer was cancelled. Diffs before that are
    /// read and dropped.
    async fn wait_for_end(stream: &mut ListStream<TimelineItem>) {
        tokio::time::timeout(TIMEOUT, async { while stream.next().await.is_some() {} })
            .await
            .expect("the list ends in time");
    }

    /// The next diff of `stream`, within `TIMEOUT`.
    async fn next_diff(stream: &mut ListStream<TimelineItem>) -> ListDiff<TimelineItem> {
        tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("diff arrives in time")
            .expect("stream still open")
    }

    /// The error event of `request`, within `TIMEOUT`.
    async fn error_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> ErrorKind {
        let got = await_event(
            rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(got), .. } if *got == request),
        )
        .await;
        match got {
            Some(Event::Error { kind, .. }) => kind,
            other => panic!("no error event: {other:?}"),
        }
    }

    #[test]
    fn fourth_timeline_evicts_least_recent() {
        let mut lru = Lru::new(WARM);
        assert_eq!(lru.insert("a", 1, |_| false), None);
        assert_eq!(lru.insert("b", 2, |_| false), None);
        assert_eq!(lru.insert("c", 3, |_| false), None);
        // Using "a" makes "b" the least recent.
        assert_eq!(lru.get(&"a"), Some(1));

        assert_eq!(lru.insert("d", 4, |_| false), Some(("b", 2)));
        assert_eq!(lru.get(&"b"), None);
        assert_eq!(lru.get(&"a"), Some(1));
        assert_eq!(lru.get(&"c"), Some(3));
        assert_eq!(lru.get(&"d"), Some(4));
    }

    #[test]
    fn pinned_entries_are_not_evicted() {
        let mut lru = Lru::new(WARM);
        lru.insert("a", 1, |_| false);
        lru.insert("b", 2, |_| false);
        lru.insert("c", 3, |_| false);

        // "a" is the least recent, but a running list pins it: "b" goes instead.
        assert_eq!(lru.insert("d", 4, |k| *k == "a"), Some(("b", 2)));
        assert_eq!(lru.get(&"a"), Some(1));
    }

    #[test]
    fn pinned_thread_is_not_evicted() {
        let mut lru = Lru::new(WARM_THREADS);
        let thread = |n: u32| (n, n);
        for n in [1, 2, 3] {
            lru.insert(thread(n), n, |_| false);
        }

        // Thread 1 is the least recent and has a running list: thread 2 is evicted.
        assert_eq!(
            lru.insert(thread(4), 4, |key| key.0 == 1),
            Some((thread(2), 2))
        );
        assert_eq!(lru.get(&thread(1)), Some(1));
    }

    #[test]
    fn reinserting_a_room_does_not_evict() {
        let mut lru = Lru::new(WARM);
        lru.insert("a", 1, |_| false);
        lru.insert("b", 2, |_| false);
        lru.insert("c", 3, |_| false);

        assert_eq!(lru.insert("a", 10, |_| false), None);
        assert_eq!(lru.get(&"a"), Some(10));
        assert_eq!(lru.get(&"b"), Some(2));
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();

        let err = open(&reg, &ctx, &RoomId::from("!nowhere:localhost"))
            .await
            .unwrap_err();

        assert!(
            matches!(err, Failure::Timeline(TimelineError::RoomNotFound)),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn invalid_room_id_reports_other_kind() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let request = RequestId::next();

        paginate(&reg, request, RoomId::from("not a room"), 20, &ctx).await;

        let kind = error_of(&mut rx, request).await;
        assert!(
            matches!(&kind, ErrorKind::Other(msg) if msg == "invalid room id"),
            "{kind:?}"
        );
    }

    #[tokio::test]
    async fn invalid_event_id_reports_other_kind() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let request = RequestId::next();

        focus(
            &reg,
            request,
            RoomId::from(ROOM),
            Some(EventId::from("not an event id")),
            &ctx,
        )
        .await;

        let kind = error_of(&mut rx, request).await;
        assert!(
            matches!(&kind, ErrorKind::Other(msg) if msg.starts_with("invalid event id")),
            "{kind:?}"
        );
    }

    #[tokio::test]
    async fn invalid_thread_root_reports_other_kind() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let request = RequestId::next();

        paginate_thread(
            &reg,
            request,
            RoomId::from(ROOM),
            EventId::from("not an event id"),
            20,
            &ctx,
        )
        .await;

        let kind = error_of(&mut rx, request).await;
        assert!(
            matches!(&kind, ErrorKind::Other(msg) if msg == "invalid event id"),
            "{kind:?}"
        );
    }

    #[tokio::test]
    async fn thread_list_serves_replies_after_pagination() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        mount_thread(
            &server,
            text(ROOT, "root"),
            vec![thread_reply("$reply:localhost", ROOT, "reply")],
        )
        .await;
        let request = RequestId::next();

        // The thread's events arrive by pagination: the list shows them once loaded.
        paginate_thread(&reg, request, room.clone(), EventId::from(ROOT), 20, &ctx).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(
            matches!(got, Some(Event::Timeline(TimelineEvt::Paginated { .. }))),
            "no Paginated event: {got:?}"
        );

        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(
                ListKey::Thread {
                    room: room.clone(),
                    root: EventId::from(ROOT),
                },
                sink,
            ),
            &ctx,
        )
        .await;
        let ListDiff::Reset(items) = next_diff(&mut stream).await else {
            panic!("expected a snapshot");
        };
        let keys: Vec<EventKey> = items
            .iter()
            .filter_map(|item| match &item.kind {
                crate::api::timeline::TimelineItemKind::Event(event) => Some(event.key.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            keys,
            vec![
                EventKey::Remote(EventId::from(ROOT)),
                EventKey::Remote(EventId::from("$reply:localhost")),
            ]
        );
    }

    #[tokio::test]
    async fn thread_list_starts_with_a_reset() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        mount_thread(&server, text(ROOT, "root"), vec![]).await;
        let reg = Registry::default();
        let key = ListKey::Thread {
            room: RoomId::from(ROOM),
            root: EventId::from(ROOT),
        };
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;

        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        assert!(
            ctx.lists().is_active(&key),
            "the thread list is not running"
        );
    }

    /// Whether the first poll of `list` is ended, if it has one.
    fn poll_ended(list: &[TimelineItem]) -> Option<bool> {
        list.iter().find_map(|item| match &item.kind {
            crate::api::timeline::TimelineItemKind::Event(event) => match &event.content {
                crate::api::timeline::TimelineContent::Poll(poll) => Some(poll.ended),
                _ => None,
            },
            crate::api::timeline::TimelineItemKind::Virtual(_) => None,
        })
    }

    #[tokio::test]
    async fn stranger_poll_end_reopens_the_poll_in_the_list() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        let snapshot = next_diff(&mut stream).await;
        let ListDiff::Reset(mut list) = snapshot else {
            panic!("expected a snapshot, got {snapshot:?}");
        };

        // The server holds the end, sent by a user who may not end the poll.
        let stranger_end = json!({
            "type": "org.matrix.msc3381.poll.end",
            "event_id": "$end:localhost",
            "sender": "@bob:localhost",
            "origin_server_ts": 1_700_000_000_001u64,
            "content": {
                "org.matrix.msc1767.text": "Poll ended",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
            }
        });
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": [stranger_end.clone()],
                "prev_batch": null,
                "next_batch": null,
            })))
            .mount(server.server())
            .await;
        let poll_start = json!({
            "type": "org.matrix.msc3381.poll.start",
            "event_id": "$poll:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": {
                "org.matrix.msc3381.poll.start": {
                    "question": { "org.matrix.msc1767.text": "Lunch?" },
                    "kind": "org.matrix.msc3381.poll.disclosed",
                    "max_selections": 1,
                    "answers": [
                        { "id": "0", "org.matrix.msc1767.text": "Pizza" },
                        { "id": "1", "org.matrix.msc1767.text": "Soup" }
                    ]
                },
                "org.matrix.msc1767.text": "Lunch?"
            }
        });
        sync_events(&server, &client, json!([poll_start, stranger_end])).await;

        // The list first shows the poll ended, as the SDK sees it, then restarts and shows it
        // open again.
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
                if poll_ended(&list) == Some(false) {
                    return;
                }
            }
        })
        .await
        .expect("the list shows the poll open");
    }

    #[tokio::test]
    async fn subscribe_sends_snapshot_then_diffs_after_sync() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;

        // The snapshot shows the producer has built and subscribed the timeline, so the
        // sync below reaches it.
        let snapshot = next_diff(&mut stream).await;
        let ListDiff::Reset(items) = snapshot else {
            panic!("expected a snapshot, got {snapshot:?}");
        };
        let mut list = items;
        sync_events(&server, &client, json!([text("$hi:localhost", "hi")])).await;

        let own = client.user_id().expect("logged in").to_owned();
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let timeline = open(&reg, &ctx, &room).await.expect("open");
                let expected: Vec<TimelineItem> = timeline
                    .items()
                    .await
                    .iter()
                    .map(|item| item::to_vm(item, &own))
                    .collect();
                let has_message = list.iter().any(|item| {
                    matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                        if event.key == crate::api::timeline::EventKey::Remote(EventId::from("$hi:localhost")))
                });
                if has_message && list == expected {
                    return;
                }
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
            }
        })
        .await
        .expect("message arrives as a diff");
    }

    #[tokio::test]
    async fn paginate_backwards_reports_hit_start() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        // Built before the sync, as the item tests do: events synced earlier never reach it.
        open(&reg, &ctx, &room).await.expect("timeline builds");
        sync_events(&server, &client, json!([])).await;
        server
            .mock_room_messages()
            .ok(matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default())
            .expect(1)
            .mount()
            .await;
        let request = RequestId::next();

        paginate(&reg, request, room.clone(), 20, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
        })
        .await;
        let Some(Event::Timeline(TimelineEvt::Paginated {
            hit_start,
            room: got_room,
            ..
        })) = got
        else {
            panic!("no Paginated event: {got:?}");
        };
        assert!(hit_start, "a room with no end token is at its start");
        assert_eq!(got_room, room);
    }

    #[tokio::test]
    async fn focus_resets_the_list_before_focused() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        let request = RequestId::next();

        // Live focus needs no network: the new timeline is built at once.
        focus(&reg, request, room.clone(), None, &ctx).await;

        // `focus` returns only after the list confirmed: its new Reset is already queued.
        let queued = stream.next().now_or_never();
        assert!(
            matches!(queued, Some(Some(ListDiff::Reset(_)))),
            "no Reset queued before Focused: {queued:?}"
        );
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
        assert!(got.is_some(), "no Focused event");
    }

    #[tokio::test]
    async fn focus_before_subscribe_lists_the_focused_event() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        // The `room_id!` literal is ROOM.
        server
            .mock_room_event_context()
            .room(room_id!("!room:localhost"))
            .ok(RoomContextResponseTemplate::new(
                TimelineEvent::from_plaintext(
                    serde_json::from_value::<Raw<AnySyncTimelineEvent>>(text(
                        "$target:localhost",
                        "target",
                    ))
                    .expect("event parses"),
                ),
            ))
            .mount()
            .await;
        let request = RequestId::next();

        // No list runs yet: the focus is answered before the first Reset.
        focus(
            &reg,
            request,
            room.clone(),
            Some(EventId::from("$target:localhost")),
            &ctx,
        )
        .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
        assert!(got.is_some(), "no Focused event");

        // The first Reset of the list shows the focused event.
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        match next_diff(&mut stream).await {
            ListDiff::Reset(items) if has_event(&items, "$target:localhost") => {}
            other => panic!("the first Reset lacks the focused event: {other:?}"),
        }
    }

    /// Serves the context of event `id` in `ROOM`, so a focus on it can be built.
    async fn mock_context(server: &MatrixMockServer, id: &str) {
        server
            .mock_room_event_context()
            .room(room_id!("!room:localhost"))
            .match_event_id()
            .ok(RoomContextResponseTemplate::new(
                TimelineEvent::from_plaintext(
                    serde_json::from_value::<Raw<AnySyncTimelineEvent>>(text(id, id))
                        .expect("event parses"),
                ),
            ))
            .mount()
            .await;
    }

    #[tokio::test]
    async fn focus_older_request_after_newer_is_superseded() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        mock_context(&server, "$new:localhost").await;
        // The older request is never looked up: it must be refused before any build.
        let older = RequestId::next();
        let newer = RequestId::next();

        focus(
            &reg,
            newer,
            room.clone(),
            Some(EventId::from("$new:localhost")),
            &ctx,
        )
        .await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == newer)
        })
        .await;
        assert!(got.is_some(), "no Focused event for the newer request");

        focus(
            &reg,
            older,
            room.clone(),
            Some(EventId::from("$old:localhost")),
            &ctx,
        )
        .await;
        match error_of(&mut rx, older).await {
            ErrorKind::Other(msg) => {
                assert!(msg.contains("superseded"), "unexpected message: {msg}");
            }
            other => panic!("expected a superseded error, got {other:?}"),
        }
        assert_eq!(
            reg.focus_of(&room),
            Some(event_id!("$new:localhost").to_owned()),
            "the older request replaced the newer focus"
        );
    }

    #[tokio::test]
    async fn focus_same_room_runs_one_at_a_time() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        mock_context(&server, "$older:localhost").await;
        mock_context(&server, "$newer:localhost").await;
        let older = RequestId::next();
        let newer = RequestId::next();

        // `join!` polls the older request first, so it takes the room's lock first.
        tokio::join!(
            focus(
                &reg,
                older,
                room.clone(),
                Some(EventId::from("$older:localhost")),
                &ctx
            ),
            focus(
                &reg,
                newer,
                room.clone(),
                Some(EventId::from("$newer:localhost")),
                &ctx
            ),
        );

        // Both are answered once: a duplicate answer would already be queued.
        let mut answers = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            match evt {
                Event::Timeline(TimelineEvt::Focused { request, .. }) => answers.push(request),
                Event::Error {
                    request: Some(request),
                    ..
                } => answers.push(request),
                _ => {}
            }
        }
        answers.sort();
        assert_eq!(answers, vec![older, newer], "each request is answered once");
        assert_eq!(
            reg.focus_of(&room),
            Some(event_id!("$newer:localhost").to_owned()),
            "the final focus is not the newer request's event"
        );
    }

    #[tokio::test]
    async fn evicted_room_with_running_list_keeps_one_timeline() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!a:localhost"))
            .await;
        server
            .sync_joined_room(&client, room_id!("!b:localhost"))
            .await;
        server
            .sync_joined_room(&client, room_id!("!c:localhost"))
            .await;
        server
            .sync_joined_room(&client, room_id!("!d:localhost"))
            .await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room_a = RoomId::from("!a:localhost");
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room_a.clone()), sink),
            &ctx,
        )
        .await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        let running = open(&reg, &ctx, &room_a).await.expect("open");

        // Three more rooms push "a" out of the warm cache, but its list still runs.
        for id in ["!b:localhost", "!c:localhost", "!d:localhost"] {
            open(&reg, &ctx, &RoomId::from(id)).await.expect("open");
        }

        let again = open(&reg, &ctx, &room_a).await.expect("open");
        assert!(Arc::ptr_eq(&running, &again), "a second Timeline was built");
    }

    #[tokio::test]
    async fn send_while_focused_returns_to_live_and_emits_event() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .ok_with_delay(event_id!("$sent:localhost"), Duration::from_millis(0))
            .mount()
            .await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        let mut list = match next_diff(&mut stream).await {
            ListDiff::Reset(items) => items,
            other => panic!("expected a snapshot, got {other:?}"),
        };
        // Focus is set directly: an event-focused timeline needs a context endpoint that
        // these tests do not mock.
        lock(&reg.state)
            .focus
            .insert(room.clone(), event_id!("$old:localhost").to_owned());
        let request = RequestId::next();

        crate::timeline::send::handle(
            &reg,
            crate::timeline::send::NewText {
                request,
                room: room.clone(),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
            },
            &ctx,
        )
        .await;

        let returned = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::ReturnedToLive { room: got }) if *got == room)
        })
        .await;
        assert!(returned.is_some(), "no ReturnedToLive event");
        let queued = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Queued { request: got, .. }) if *got == request)
        })
        .await;
        assert!(queued.is_some(), "the message was not queued");
        assert!(reg.focus_of(&room).is_none(), "the room is still focused");
        // The message went into the live timeline, as a local echo. The send queue adds it
        // in the background: the list of the live timeline shows it when it arrives.
        let is_echo = |item: &TimelineItem| {
            matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                if event.send_state.is_some())
        };
        tokio::time::timeout(TIMEOUT, async {
            while !list.iter().any(is_echo) {
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the list");
            }
        })
        .await
        .expect("the message reaches the live list");
    }

    #[tokio::test]
    async fn logout_drops_warm_timelines() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = ListKey::Timeline(room.clone());
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        assert!(reg.cached(&room).is_some());

        ctx.set_client(None);

        wait_for_end(&mut stream).await;
        assert!(reg.cached(&room).is_none(), "logout keeps the timeline");
        assert!(!ctx.lists().is_active(&key), "logout keeps the list");
        assert!(reg.focus_of(&room).is_none());
    }

    #[tokio::test]
    async fn relogin_drops_old_timelines() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = ListKey::Timeline(room.clone());
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

        // None then Some before the watcher runs: the watch shows only the last value,
        // and the change must still drop the old timeline.
        ctx.set_client(None);
        ctx.set_client(Some(client.clone()));
        wait_for_end(&mut stream).await;
        assert!(reg.cached(&room).is_none(), "login kept the old timeline");
        assert!(!ctx.lists().is_active(&key));

        // Some(A) then Some(B): another account, same process.
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        let other = server.client_builder().build().await;
        ctx.set_client(Some(other));
        wait_for_end(&mut stream).await;
        assert!(
            reg.cached(&room).is_none(),
            "account switch kept the old timeline"
        );
        assert!(!ctx.lists().is_active(&key));
    }

    #[tokio::test]
    async fn open_during_logout_does_not_store_old_timeline() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        // What `open` does around its build: the generation is read first, the build
        // runs while a logout drops everything, then the result is kept.
        let generation = reg.generation();
        let sdk_room = sdk_room(&client, &room).expect("room is known");
        let utd = reg.utd_hook(&ctx, &client);
        let timeline = build(&sdk_room, None, utd, false)
            .await
            .expect("timeline builds");
        ctx.set_client(None);
        reg.drop_all(&ctx);

        let kept = reg.keep(&room, Arc::clone(&timeline), false, generation);
        assert!(
            Arc::ptr_eq(&kept, &timeline),
            "the caller gets its timeline"
        );
        assert!(
            reg.cached(&room).is_none(),
            "the old-account timeline was stored"
        );

        // Control: with the current generation the same timeline is stored.
        reg.keep(&room, Arc::clone(&timeline), false, reg.generation());
        assert!(
            reg.cached(&room).is_some(),
            "a current timeline is not stored"
        );
    }

    #[tokio::test]
    async fn logout_drops_warm_threads() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        mount_thread(&server, text(ROOT, "root"), vec![]).await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let root = OwnedEventId::try_from(ROOT).expect("valid root id");
        let key = thread_key(&room, &root);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        assert!(reg.cached_thread(&room, &root).is_some());

        ctx.set_client(None);

        wait_for_end(&mut stream).await;
        assert!(
            reg.cached_thread(&room, &root).is_none(),
            "logout keeps the thread timeline"
        );
        assert!(!ctx.lists().is_active(&key), "logout keeps the thread list");
    }

    #[tokio::test]
    async fn thread_built_during_logout_is_not_stored() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        mount_thread(&server, text(ROOT, "root"), vec![]).await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let root = OwnedEventId::try_from(ROOT).expect("valid root id");
        // What `open_thread` does around its build: the generation is read first, the build
        // runs while a logout drops everything, then the result is kept.
        let generation = reg.generation();
        let sdk_room = sdk_room(&client, &room).expect("room is known");
        let utd = reg.utd_hook(&ctx, &client);
        let focus = TimelineFocus::Thread {
            root_event_id: root.clone(),
        };
        let timeline = build_focused(&sdk_room, focus, utd, false)
            .await
            .expect("thread timeline builds");
        ctx.set_client(None);
        reg.drop_all(&ctx);

        let kept = reg.keep_thread(&room, &root, Arc::clone(&timeline), false, generation);
        assert!(
            Arc::ptr_eq(&kept, &timeline),
            "the caller gets its timeline"
        );
        assert!(
            reg.cached_thread(&room, &root).is_none(),
            "the old-account thread timeline was stored"
        );

        // Control: with the current generation the same timeline is stored.
        reg.keep_thread(&room, &root, Arc::clone(&timeline), false, reg.generation());
        assert!(
            reg.cached_thread(&room, &root).is_some(),
            "a current thread timeline is not stored"
        );
    }

    #[tokio::test]
    async fn watcher_stops_with_the_core() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

        // The watcher is a core task: once the core's tasks are aborted, a client change
        // must drop nothing. Yielding lets the runtime run whatever is still alive.
        ctx.abort_all_tasks();
        ctx.set_client(None);
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(reg.cached(&room).is_some(), "the watcher outlived the core");
    }

    #[tokio::test]
    async fn current_is_the_open_timeline() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);

        let first = current(&reg, &ctx, &room).await.expect("timeline builds");
        let again = current(&reg, &ctx, &room)
            .await
            .expect("timeline is cached");
        assert!(Arc::ptr_eq(&first, &again), "a second timeline was built");

        let unknown = RoomId::from("!unknown:localhost");
        assert!(matches!(
            current(&reg, &ctx, &unknown).await,
            Err(TimelineError::RoomNotFound)
        ));
        let malformed = RoomId::from("not a room id");
        assert!(matches!(
            current(&reg, &ctx, &malformed).await,
            Err(TimelineError::RoomNotFound)
        ));

        ctx.set_client(None);
        assert!(matches!(
            current(&reg, &ctx, &room).await,
            Err(TimelineError::NotLoggedIn)
        ));
    }

    /// One request-carrying command per kind, all aimed at `room`, each with a fresh id.
    fn commands(room: &RoomId) -> Vec<(RequestId, TimelineCmd)> {
        let event = || EventId::from("$event:localhost");
        let key = || EventKey::Local("txn".to_owned());
        let text = || "hello".to_owned();
        let cmd = |request| (request, room.clone());
        let mut out = Vec::new();
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::PaginateBackwards {
                request,
                room: room2,
                num_events: 20,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::Focus {
                request,
                room: room2,
                event: None,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::SendText {
                request,
                room: room2,
                body: text(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::RetrySend {
                request,
                room: room2,
                key: key(),
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::CancelSend {
                request,
                room: room2,
                key: key(),
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::Reply {
                request,
                room: room2,
                to: event(),
                body: text(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::Edit {
                request,
                room: room2,
                key: key(),
                body: text(),
                format: TextFormat::Plain,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::Redact {
                request,
                room: room2,
                key: key(),
                reason: None,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::FetchEditHistory {
                request,
                room: room2,
                event: event(),
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::ToggleReaction {
                request,
                room: room2,
                key: EventKey::Remote(event()),
                reaction: "+1".to_owned(),
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::PaginateThread {
                request,
                room: room2,
                root: event(),
                num_events: 20,
            },
        ));
        let (request, room2) = cmd(RequestId::next());
        out.push((
            request,
            TimelineCmd::SendThreadText {
                request,
                room: room2,
                root: event(),
                body: text(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                in_reply_to: None,
                emoticons: Vec::new(),
            },
        ));
        out
    }

    /// Asserts exactly one `Error` answers `request`.
    fn assert_one_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) {
        let mut answers = 0;
        while let Ok(evt) = rx.try_recv() {
            if matches!(evt, Event::Error { request: Some(got), .. } if got == request) {
                answers += 1;
            }
        }
        assert_eq!(answers, 1, "{request:?} must get exactly one answer");
    }

    #[tokio::test]
    async fn commands_with_a_request_always_get_an_answer() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let handler = TimelineHandler {
            registry: reg.clone(),
            ..Default::default()
        };
        let unknown = RoomId::from("!unknown:localhost");

        // Commands on an unknown room change nothing: each must still answer, once.
        for (request, cmd) in commands(&unknown) {
            handler.handle(cmd, &ctx).await;
            assert_one_answer(&mut rx, request);
        }

        // The same without a client.
        ctx.set_client(None);
        for (request, cmd) in commands(&unknown) {
            handler.handle(cmd, &ctx).await;
            assert_one_answer(&mut rx, request);
        }
    }

    #[tokio::test]
    async fn utd_manager_is_shared_per_client() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();

        let first = reg.utd_hook(&ctx, &client);
        let again = reg.utd_hook(&ctx, &client);
        assert!(
            Arc::ptr_eq(&first, &again),
            "a second manager for the same client"
        );

        reg.drop_all(&ctx);
        let next = reg.utd_hook(&ctx, &client);
        assert!(
            !Arc::ptr_eq(&first, &next),
            "the previous client's manager survived"
        );
    }

    #[tokio::test]
    async fn live_peek_leaves_the_focus_and_the_open_timeline_alone() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let open = current(&reg, &ctx, &room).await.expect("timeline opens");

        // Without a focus the open timeline is the live one.
        let peeked = live_peek(&reg, &ctx, &room).await.expect("live timeline");
        assert!(
            Arc::ptr_eq(&open, &peeked),
            "a second live timeline was built"
        );

        // With a focus, peeking builds a live timeline that is not stored.
        lock(&reg.state)
            .focus
            .insert(room.clone(), event_id!("$old:localhost").to_owned());
        let peeked = live_peek(&reg, &ctx, &room).await.expect("live timeline");
        assert!(
            !Arc::ptr_eq(&open, &peeked),
            "the live timeline is the focused one"
        );
        let cached = reg.cached(&room).expect("the room is still open");
        assert!(
            Arc::ptr_eq(&open, &cached),
            "live_peek replaced the open timeline"
        );
        assert!(reg.focus_of(&room).is_some(), "live_peek cleared the focus");
    }

    #[tokio::test]
    async fn client_change_aborts_the_typing_watch() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        reg.ensure_watcher(&ctx);
        let typing = tokio::spawn(std::future::pending::<()>());
        ctx.replace_task("timeline.typing", typing.abort_handle());

        ctx.set_client(None);

        let end = tokio::time::timeout(TIMEOUT, typing)
            .await
            .expect("the typing watch ends in time");
        assert!(end.unwrap_err().is_cancelled(), "the typing watch survived");
    }

    #[tokio::test]
    async fn close_stops_producer() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = ListKey::Timeline(room.clone());
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
        assert!(ctx.lists().is_active(&key));

        close(&reg, &ctx, &room);

        assert!(!ctx.lists().is_active(&key));
        // The aborted producer drops its sink, so the stream ends.
        let end = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .expect("stream ends in time");
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn producer_reads_exclude_insecure_devices_setting() {
        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        // Unset: the shield stays non-strict.
        assert!(!exclude_insecure_devices(&ctx).await);

        let store = ctx.settings().await.expect("settings store opens");
        store
            .set(
                &crate::api::settings::SettingLevel::Device,
                crate::api::settings::EXCLUDE_INSECURE_DEVICES,
                json!(true),
            )
            .expect("setting is written");
        // Read again on each call, as the producer does on every (re)subscribe.
        assert!(exclude_insecure_devices(&ctx).await);
    }

    /// Whether the event `id` is a row of `list`.
    fn has_event(list: &[TimelineItem], id: &str) -> bool {
        list.iter().any(|item| {
            matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                if event.key == crate::api::timeline::EventKey::Remote(EventId::from(id)))
        })
    }

    /// Whether a message of a type the SDK default filter drops (`org.example.custom`) is a row
    /// of the live timeline, with the "show hidden events" setting at `shown`. The same sync
    /// carries a plain message, so the list is read once the sync has been processed.
    async fn custom_event_listed(shown: bool) -> bool {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let store = ctx.settings().await.expect("settings store opens");
        store
            .set(
                &crate::api::settings::SettingLevel::Device,
                crate::api::settings::SHOW_HIDDEN_EVENTS.key,
                json!(shown),
            )
            .expect("setting is written");
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;

        let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
            panic!("expected a snapshot");
        };
        let custom = json!({
            "type": "m.room.message",
            "event_id": "$custom:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "org.example.custom", "body": "custom" },
        });
        sync_events(
            &server,
            &client,
            json!([custom, text("$marker:localhost", "marker")]),
        )
        .await;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_event(&list, "$marker:localhost") {
                    return;
                }
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
            }
        })
        .await
        .expect("the sync is processed");
        has_event(&list, "$custom:localhost")
    }

    #[tokio::test]
    async fn hidden_event_shown_only_when_setting_on() {
        assert!(custom_event_listed(true).await);
    }

    #[tokio::test]
    async fn hidden_event_dropped_when_setting_off() {
        assert!(!custom_event_listed(false).await);
    }

    #[tokio::test]
    async fn hidden_events_setting_change_rebuilds_open_timeline() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        // The snapshot is sent once the room is open, so the setting watcher runs from here on.
        let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
            panic!("expected a snapshot");
        };
        let custom = json!({
            "type": "m.room.message",
            "event_id": "$custom:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "org.example.custom", "body": "custom" },
        });
        sync_events(
            &server,
            &client,
            json!([custom, text("$marker:localhost", "marker")]),
        )
        .await;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_event(&list, "$marker:localhost") {
                    return;
                }
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
            }
        })
        .await
        .expect("the sync is processed");
        assert!(
            !has_event(&list, "$custom:localhost"),
            "hidden while the setting is off"
        );

        crate::ctx::AreaHandler::handle(
            &crate::settings::SettingsHandler::default(),
            crate::api::SettingsCmd::Set {
                request: RequestId::next(),
                key: crate::api::settings::SHOW_HIDDEN_EVENTS.key.to_owned(),
                level: crate::api::settings::SettingLevel::Device,
                value: json!(true),
            },
            &ctx,
        )
        .await;

        let rebuilt = tokio::time::timeout(TIMEOUT, async {
            loop {
                if let ListDiff::Reset(list) = next_diff(&mut stream).await {
                    return list;
                }
            }
        })
        .await
        .expect("the open timeline is rebuilt in time");
        assert!(
            has_event(&rebuilt, "$custom:localhost"),
            "shown once the setting is on"
        );
    }

    #[tokio::test]
    async fn hidden_events_setting_change_rebuilds_open_thread() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        mount_thread(&server, text(ROOT, "root"), vec![]).await;
        let reg = Registry::default();
        let key = ListKey::Thread {
            room: RoomId::from(ROOM),
            root: EventId::from(ROOT),
        };
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
        // The snapshot is sent once the thread is open, so the setting watcher runs from here on.
        let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
            panic!("expected a snapshot");
        };
        let mut custom = thread_reply("$custom:localhost", ROOT, "custom");
        custom["content"]["msgtype"] = json!("org.example.custom");
        sync_events(
            &server,
            &client,
            json!([custom, thread_reply("$marker:localhost", ROOT, "marker")]),
        )
        .await;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_event(&list, "$marker:localhost") {
                    return;
                }
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
            }
        })
        .await
        .expect("the sync is processed");
        assert!(
            !has_event(&list, "$custom:localhost"),
            "hidden while the setting is off"
        );

        crate::ctx::AreaHandler::handle(
            &crate::settings::SettingsHandler::default(),
            crate::api::SettingsCmd::Set {
                request: RequestId::next(),
                key: crate::api::settings::SHOW_HIDDEN_EVENTS.key.to_owned(),
                level: crate::api::settings::SettingLevel::Device,
                value: json!(true),
            },
            &ctx,
        )
        .await;

        let rebuilt = tokio::time::timeout(TIMEOUT, async {
            loop {
                if let ListDiff::Reset(list) = next_diff(&mut stream).await {
                    return list;
                }
            }
        })
        .await
        .expect("the open thread is rebuilt in time");
        assert!(
            has_event(&rebuilt, "$custom:localhost"),
            "shown once the setting is on"
        );
    }

    #[tokio::test]
    async fn unrelated_setting_change_does_not_rebuild() {
        /// How long a list is watched for a rebuild that must not come.
        const QUIET: Duration = Duration::from_millis(300);

        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
        subscribe(
            &reg,
            ListSubscription::new(ListKey::Timeline(room.clone()), sink),
            &ctx,
        )
        .await;
        assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

        crate::ctx::AreaHandler::handle(
            &crate::settings::SettingsHandler::default(),
            crate::api::SettingsCmd::Set {
                request: RequestId::next(),
                key: crate::api::settings::CTRL_F_FOR_SEARCH.key.to_owned(),
                level: crate::api::settings::SettingLevel::Device,
                value: json!(true),
            },
            &ctx,
        )
        .await;

        // No event tells when the watcher has seen the change: the list is watched for a
        // short time, and any `Reset` in it fails the test.
        let quiet = tokio::time::timeout(QUIET, async {
            while let Some(diff) = stream.next().await {
                assert!(
                    !matches!(diff, ListDiff::Reset(_)),
                    "the open timeline was rebuilt for an unrelated setting"
                );
            }
        })
        .await;
        assert!(quiet.is_err(), "the list ended");
    }
}
