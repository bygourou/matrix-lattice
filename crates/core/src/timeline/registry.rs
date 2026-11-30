//! Open timelines: one per room, the 3 most recent kept warm (W3.1).
//!
//! The registry is shared: the producer task of a list holds a clone, so every clone
//! reads and writes the same state.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eyeball_im::VectorDiff;
use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk_ui::timeline::{
    RoomExt, Timeline, TimelineEventFocusThreadMode, TimelineEventItemId, TimelineFocus,
    TimelineItem as SdkItem, default_event_filter,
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

/// Whether `event_type` is call signalling that the timeline hides, as Element does: the legacy
/// candidates, the answer selection and the renegotiation, and the MatrixRTC membership of a
/// call. They are not content, and each would otherwise show an unsupported line or a "changed the
/// room settings" line.
fn hides_call_signalling(event_type: &str) -> bool {
    matches!(
        event_type,
        "m.call.candidates"
            | "m.call.select_answer"
            | "m.call.negotiate"
            | "org.matrix.msc3401.call.member"
            | "org.matrix.msc4143.rtc.member"
    )
}

/// Whether `event_type` is a legacy call outcome the SDK hides by default (a decline, or an end
/// with or without a timeout). The timeline keeps it so that it shows as a call notice.
fn shows_call_outcome(event_type: &str) -> bool {
    matches!(event_type, "m.call.reject" | "m.call.hangup")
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
        builder.event_filter(|event, rules| {
            let event_type = event.event_type().to_string();
            // The SDK drops a stable poll start: it is let through, and `stable_poll` shows it.
            (default_event_filter(event, rules)
                || shows_call_outcome(&event_type)
                || super::stable_poll::is_new_start(event))
                && !hides_call_signalling(&event_type)
        })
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
    publish_watched(&reg, &ctx);
    let _running = Running {
        reg: reg.clone(),
        key: key.clone(),
        id: run.id,
        ctx: ctx.clone(),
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
        // Kept until the next re-subscribe: a stable poll is read again when it gets a response.
        let _stable_watch = checks.watch_stable();
        checks.scan(items.iter().map(|item| item.as_ref()), false);
        let fill = ProfileFill::new(&timeline, &tasks);
        items.iter().for_each(|item| fill.scan_item(item));
        let mut snapshot = ListDiff::Reset(
            items
                .iter()
                .map(|item| item::to_vm_strict(item, &own, strict, checks.ends()))
                .collect(),
        );
        item::fill_redactions(timeline.room(), &mut snapshot).await;
        let ListDiff::Reset(snapshot) = snapshot else {
            return;
        };
        if sink.reset(snapshot).await == SinkState::Closed {
            return;
        }
        run.applied.send_replace(generation);
        if relay(
            &mut sink,
            diffs,
            &mut run.requested,
            &own,
            strict,
            Watch {
                checks: &checks,
                fill: &fill,
            },
            timeline.room(),
        )
        .await
            == Next::Stop
        {
            return;
        }
    }
}

/// Asks the timeline for the members of its room when an item shows a sender whose profile the
/// SDK could not read. The SDK reads sender profiles from the member store only, and sync loads
/// members lazily, so the sender of an older event may be missing (the row then shows the raw user
/// id). `Timeline::fetch_members` loads the members and fills the profiles; it is asked once per
/// subscription, and the request does nothing when the members are already synced.
#[derive(Clone)]
struct ProfileFill {
    timeline: Arc<Timeline>,
    tasks: CheckTasks,
    asked: Arc<AtomicBool>,
}

impl ProfileFill {
    fn new(timeline: &Arc<Timeline>, tasks: &CheckTasks) -> Self {
        Self {
            timeline: timeline.clone(),
            tasks: tasks.clone(),
            asked: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Asks for the members if `item` is an event with a sender profile that is not ready.
    fn scan_item(&self, item: &SdkItem) {
        let unresolved = item
            .as_event()
            .is_some_and(|event| !event.sender_profile().is_ready());
        if !unresolved || self.asked.swap(true, Ordering::SeqCst) {
            return;
        }
        let timeline = self.timeline.clone();
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.spawn(async move { timeline.fetch_members().await });
    }

    /// Scans the items a diff brings in.
    fn scan_diff(&self, diff: &VectorDiff<Arc<SdkItem>>) {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                values.iter().for_each(|item| self.scan_item(item));
            }
            VectorDiff::PushFront { value }
            | VectorDiff::PushBack { value }
            | VectorDiff::Insert { value, .. }
            | VectorDiff::Set { value, .. } => self.scan_item(value),
            _ => {}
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

/// What `relay` looks at in each diff, to start the checks the SDK does not do itself.
#[derive(Clone, Copy)]
struct Watch<'a> {
    checks: &'a EndChecks,
    fill: &'a ProfileFill,
}

/// Sends the diffs of one subscription until it must restart or the list is over.
async fn relay(
    sink: &mut ListSink<TimelineItem>,
    diffs: impl Stream<Item = Vec<VectorDiff<Arc<SdkItem>>>>,
    focus: &mut watch::Receiver<u64>,
    own: &OwnedUserId,
    strict: bool,
    watch: Watch<'_>,
    room: &matrix_sdk::Room,
) -> Next {
    let Watch { checks, fill } = watch;
    let mut diffs = pin!(diffs);
    loop {
        tokio::select! {
            batch = diffs.next() => {
                let Some(batch) = batch else {
                    return Next::Stop;
                };
                for diff in batch {
                    checks.scan_diff(&diff);
                    fill.scan_diff(&diff);
                    let mut diff = list_diff(diff, own, strict, checks.ends());
                    item::fill_redactions(room, &mut diff).await;
                    match sink.send(diff) {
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

/// How many SDK steps one `PaginateThread` may take. A step loads one stored chunk or one
/// `/relations` page: a few in a row can resolve gaps without showing a row.
const MAX_THREAD_STEPS: usize = 16;

/// The number of events (rows other than day dividers) `timeline` holds.
async fn event_count(timeline: &Timeline) -> usize {
    let items = timeline.items().await;
    items
        .iter()
        .filter(|item| item.as_event().is_some())
        .count()
}

/// Paginates a thread timeline backwards until it gained `num_events` events or its start is
/// reached. `Timeline::paginate_backwards` takes a single step on a thread (one stored chunk or
/// one `/relations` page): a step that only resolves a gap shows nothing and has not reached
/// the start, and one that loads a single page can leave the thread cut. Answering after one
/// step leaves a thread that looks empty or partial, with nothing to ask for the rest. `true`
/// when the start of the thread was reached.
async fn paginate_thread_until_rows(timeline: &Timeline, num_events: u16) -> Result<bool, Failure> {
    let before = event_count(timeline).await;
    let wanted = usize::from(num_events.max(1));
    let mut hit_start = false;
    for _ in 0..MAX_THREAD_STEPS {
        hit_start = timeline
            .paginate_backwards(num_events)
            .await
            .map_err(|err| Failure::Timeline(err.into()))?;
        if hit_start || event_count(timeline).await >= before + wanted {
            break;
        }
    }
    Ok(hit_start)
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
        paginate_thread_until_rows(&timeline, num_events).await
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
mod tests;
