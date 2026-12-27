//! What every area handler gets: the [`AreaHandler`] trait and the shared [`CoreCtx`].

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use matrix_sdk::Client;
use tokio::sync::{broadcast, watch};
use tokio::task::AbortHandle;

use crate::api::calls::VideoFrames;
use crate::api::extras::{FolderCount, RoomFoldersEvt};
use crate::api::{Area, ErrorKind, Event, EventId, ListSubscription, RequestId, RoomId, UserId};
use crate::calls::video::VideoChannel;
use crate::lists::ListRegistry;
use crate::ports::{CameraSource, CoreConfig, ScreenSource, SecretStore, UrlOpener};
use crate::rooms::folders::Folders;
use crate::settings::{SettingsError, SettingsStore};
use crate::shared::AccountClaim;
use crate::timeline::taps::Attachment;
pub use crate::turns::Turn;

/// Capacity of the internal taps broadcast.
pub const TAP_CAPACITY: usize = 1024;

/// One area of the core (`core/src/<area>/mod.rs`). The dispatch loop runs every
/// command in its own task, so `handle` may await as long as it needs.
pub trait AreaHandler: Send + Sync + 'static {
    /// The area's command enum (`api/<area>.rs`).
    type Cmd: Send + 'static;

    /// Runs one command. Answers and failures go out through `ctx.emit`/`ctx.error`.
    fn handle(&self, cmd: Self::Cmd, ctx: &CoreCtx) -> impl Future<Output = ()> + Send;

    /// The turn of `cmd`, for a command that must run after the ones of the same key sent before it
    /// (see `turns`). Called by the dispatch loop, in the order of the commands: return at once.
    /// The default runs the command without waiting.
    fn turn(&self, cmd: &Self::Cmd) -> Option<Turn> {
        let _ = cmd;
        None
    }

    /// Called once by `Core::start`, inside the runtime, before any command: start the
    /// area's background tasks here (through `ctx.replace_task`). The default does nothing.
    fn start(&self, ctx: &CoreCtx) {
        let _ = ctx;
    }

    /// Serves a list subscription routed to this area (see `ListKey`). Return quickly:
    /// run the producer through `ctx.lists().spawn(key, …)` so logout and shutdown
    /// cancel it. The default drops the subscription, which ends the UI's stream.
    fn subscribe_list(
        &self,
        sub: ListSubscription,
        ctx: &CoreCtx,
    ) -> impl Future<Output = ()> + Send {
        let _ = ctx;
        async move {
            tracing::warn!(key = ?sub.key, "list not served by this area");
        }
    }
}

/// A decrypted event seen by sync, for core-internal consumers (W10 mods, search).
/// Published by the timeline area (W3.20); never sent to the UI.
///
/// The broadcast has a fixed capacity ([`TAP_CAPACITY`]): a slow receiver may lag and miss
/// taps (`RecvError::Lagged`).
#[derive(Clone, Debug, PartialEq)]
pub enum Tap {
    /// An `m.room.message` (edits carry the new body).
    Message {
        /// The logged-in account whose sync delivered it (the client it was seen on).
        account: UserId,
        /// Room it was sent in.
        room: RoomId,
        /// The event (for edits: the edit event).
        event: EventId,
        /// Sender.
        sender: UserId,
        /// Plain-text body (for edits: the new body from `m.new_content`).
        body: String,
        /// HTML body, when the format is `org.matrix.custom.html`.
        formatted_body: Option<String>,
        /// The original event, when this is an `m.replace` edit.
        replaces: Option<EventId>,
        /// `origin_server_ts`, milliseconds since the Unix epoch.
        timestamp_ms: u64,
    },
    /// An `m.room.redaction`.
    Redaction {
        /// The logged-in account whose sync delivered it (the client it was seen on).
        account: UserId,
        /// Room it was sent in.
        room: RoomId,
        /// The redacted event.
        redacts: EventId,
        /// Who redacted it.
        by: UserId,
    },
}

impl Tap {
    /// The logged-in account the tap was seen on.
    pub fn account(&self) -> &UserId {
        match self {
            Self::Message { account, .. } | Self::Redaction { account, .. } => account,
        }
    }
}

/// Shared state handed to every handler. Cheap to clone.
#[derive(Clone, Debug)]
pub struct CoreCtx {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    config: CoreConfig,
    events: broadcast::Sender<Event>,
    client: watch::Sender<Option<Client>>,
    taps: broadcast::Sender<Tap>,
    lists: ListRegistry,
    tasks: Mutex<HashMap<&'static str, AbortHandle>>,
    /// Set by `abort_all_tasks`, under the `tasks` lock: a task registered later is aborted at once.
    stopped: AtomicBool,
    /// The account this core holds open, from login or restore until logout (see `shared`).
    claim: Mutex<Option<AccountClaim>>,
    /// Rooms hidden by the user (W10 hide room).
    hidden_rooms: watch::Sender<Arc<BTreeSet<RoomId>>>,
    /// The folders of the account (Room folders & labels).
    folders: watch::Sender<Arc<Folders>>,
    /// The counts of the folders last sent to the UI.
    folder_counts: Mutex<Vec<FolderCount>>,
    /// Rooms whose live timeline list runs (the rooms on screen). The rooms area subscribes them
    /// in sliding sync: the server sends the receipts of a room only once it is subscribed.
    timeline_rooms: watch::Sender<Arc<BTreeSet<RoomId>>>,
    /// The tap handlers attached to the current client, with the late-decryption task (see
    /// `set_client`). Dropping it detaches both. A std `Mutex`: it is only held for a few sync calls.
    tap_guards: Mutex<Option<Attachment>>,
    /// Counts the moments the sync found the homeserver answering again after a failure (see
    /// `signal_server_recovered`).
    server_recovered: watch::Sender<u64>,
    /// Which events are thread replies (see `ThreadMembers`).
    thread_members: Arc<crate::timeline::thread_members::ThreadMembers>,
    /// Per-run verdicts of the key backup downloads (negative cache and backoff).
    backup_downloads: Arc<crate::crypto::Downloads>,
    /// The latest frame of every video track (calls), sent to the UI through the handle, with the
    /// writer that owns each entry.
    video: VideoChannel,
    /// The camera for calls and the preview: set once by the app (see `CoreHandle::set_camera_source`).
    camera: Arc<OnceLock<Arc<dyn CameraSource>>>,
    /// The screen source for calls: set once by the app (see `CoreHandle::set_screen_source`).
    screen: Arc<OnceLock<Arc<dyn ScreenSource>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let tasks = self
            .tasks
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (_, task) in tasks.drain() {
            task.abort();
        }
    }
}

impl CoreCtx {
    /// Builds the context around the core's event sender, with fresh video and camera channels.
    pub fn new(config: CoreConfig, events: broadcast::Sender<Event>) -> Self {
        Self::with_media(
            config,
            events,
            watch::Sender::new(Arc::default()),
            Arc::default(),
            Arc::default(),
        )
    }

    /// Builds the context around the core's event sender, the video frames channel the handle
    /// reads (see `CoreHandle::video_frames`), the camera slot and the screen slot the handle sets
    /// (see `CoreHandle::set_camera_source` and `CoreHandle::set_screen_source`).
    pub fn with_media(
        config: CoreConfig,
        events: broadcast::Sender<Event>,
        video_frames: watch::Sender<VideoFrames>,
        camera: Arc<OnceLock<Arc<dyn CameraSource>>>,
        screen: Arc<OnceLock<Arc<dyn ScreenSource>>>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                events,
                video: VideoChannel::new(video_frames),
                camera,
                screen,
                client: watch::Sender::new(None),
                taps: broadcast::Sender::new(TAP_CAPACITY),
                lists: ListRegistry::default(),
                tasks: Mutex::default(),
                stopped: AtomicBool::new(false),
                claim: Mutex::default(),
                hidden_rooms: watch::Sender::new(Arc::default()),
                folders: watch::Sender::new(Arc::default()),
                folder_counts: Mutex::default(),
                timeline_rooms: watch::Sender::new(Arc::default()),
                tap_guards: Mutex::default(),
                server_recovered: watch::Sender::new(0),
                thread_members: Arc::default(),
                backup_downloads: Arc::default(),
            }),
        }
    }

    /// The latest video frames: the calls write them, and the handle's receivers read them.
    #[cfg(test)]
    pub(crate) fn video_frames(&self) -> &watch::Sender<VideoFrames> {
        self.inner.video.frames()
    }

    /// The video channel of the core: the writers of the calls and the preview write through it.
    pub(crate) fn video_channel(&self) -> VideoChannel {
        self.inner.video.clone()
    }

    /// The camera for calls and the preview, once the app has set it; `None` before, or when the
    /// app sets none.
    pub(crate) fn camera(&self) -> Option<Arc<dyn CameraSource>> {
        self.inner.camera.get().cloned()
    }

    /// The screen source for calls, once the app has set it; `None` before, or when the app sets none.
    pub(crate) fn screen(&self) -> Option<Arc<dyn ScreenSource>> {
        self.inner.screen.get().cloned()
    }

    /// Ports and directories the core was started with.
    pub fn config(&self) -> &CoreConfig {
        &self.inner.config
    }

    /// The keyring port.
    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.inner.config.secrets
    }

    /// The device settings store, shared by every core of the process (see `SharedStores`).
    pub async fn settings(&self) -> Result<Arc<SettingsStore>, SettingsError> {
        self.config().shared.settings().await
    }

    /// Sets (or with `None` releases) the account claim of this core. Replacing it releases the
    /// previous claim. Only the session area calls it.
    pub(crate) fn set_claim(&self, claim: Option<AccountClaim>) {
        let previous = {
            let mut slot = self
                .inner
                .claim
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::replace(&mut *slot, claim)
        };
        // Released after the lock: the claim's own lock is a different one.
        drop(previous);
    }

    /// The user ID of the account this core holds, if it holds one. A soft logout keeps the claim,
    /// so a core that logged in on a fresh slot still knows its account to sign in again.
    pub(crate) fn claimed_user(&self) -> Option<String> {
        self.inner
            .claim
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|claim| claim.user_id().to_owned())
    }

    /// The URL opener port.
    pub fn url_opener(&self) -> &Arc<dyn UrlOpener> {
        &self.inner.config.url_opener
    }

    /// The logged-in client, if any.
    pub fn client(&self) -> Option<Client> {
        self.inner.client.borrow().clone()
    }

    /// Sets (login, restore) or clears (logout) the client. Only the session area calls it.
    ///
    /// The tap handlers move with the client, synchronously: before the new client is
    /// published, the previous client's handlers are removed, and the new client gets its
    /// own. So no sync of a client misses its taps, and when this returns no handler of the
    /// previous client is left. Setting the same client again re-attaches it once.
    /// Attaching needs a running tokio runtime (it starts the late-decryption task).
    pub fn set_client(&self, client: Option<Client>) {
        let mut guards = self.tap_guards();
        // Detach first: the old attachment is dropped here, before the new one is created.
        *guards = None;
        if let Some(client) = &client {
            *guards = Some(crate::timeline::taps::attach(client, self));
        }
        self.inner.client.send_replace(client);
    }

    /// Watches login/logout, for areas that start tasks once a client exists.
    pub fn client_changes(&self) -> watch::Receiver<Option<Client>> {
        self.inner.client.subscribe()
    }

    /// Tells the send queue watch that the homeserver answers again after a failure: the sync
    /// calls it when the probes get an answer after an outage, and on the first sync response
    /// after a failure. Rooms whose queue was left disabled by failures without an answer resume.
    pub fn signal_server_recovered(&self) {
        self.inner
            .server_recovered
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Wakes on every [`CoreCtx::signal_server_recovered`] made after this call.
    pub fn server_recovered(&self) -> watch::Receiver<u64> {
        self.inner.server_recovered.subscribe()
    }

    /// Rooms hidden by the user (W10 hide room): room lists and space views leave them out
    /// and filter again when it changes. Empty unless the feature is on.
    pub fn hidden_rooms(&self) -> watch::Receiver<Arc<BTreeSet<RoomId>>> {
        self.inner.hidden_rooms.subscribe()
    }

    /// The folders of the account, for the room list and the badges. Empty unless the feature is on.
    pub(crate) fn folders(&self) -> watch::Receiver<Arc<Folders>> {
        self.inner.folders.subscribe()
    }

    /// Replaces the folders (extras area only). Watchers are woken only on a change.
    pub(crate) fn set_folders(&self, folders: Folders) {
        self.inner.folders.send_if_modified(|current| {
            if **current == folders {
                return false;
            }
            *current = Arc::new(folders);
            true
        });
    }

    /// Sends the counts of `folders` to the UI if they changed. Counts of folders replaced since (by
    /// a change, or by a logout) are dropped: another account never gets them.
    pub(crate) fn set_folder_counts(&self, folders: &Arc<Folders>, counts: Vec<FolderCount>) {
        self.send_folder_counts(Some((folders, counts)));
    }

    /// Sends the last counts of the folders to the UI again.
    pub(crate) fn resend_folder_counts(&self) {
        self.send_folder_counts(None);
    }

    /// Replaces the folders by none and their counts by none, at logout.
    pub(crate) fn clear_folders(&self) {
        self.set_folders(Folders::default());
        let none = self.inner.folders.borrow().clone();
        self.set_folder_counts(&none, Vec::new());
    }

    /// The lock is held while the counts are sent, so the last sent are the last counted.
    fn send_folder_counts(&self, new: Option<(&Arc<Folders>, Vec<FolderCount>)>) {
        let mut last = self
            .inner
            .folder_counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((folders, counts)) = new {
            if *last == counts || !Arc::ptr_eq(folders, &self.inner.folders.borrow()) {
                return;
            }
            *last = counts;
        }
        let counts = last.clone();
        self.emit(RoomFoldersEvt::Counts { counts }.into());
    }

    /// Rooms whose live timeline list runs. Watchers are woken only on a change.
    pub fn timeline_rooms(&self) -> watch::Receiver<Arc<BTreeSet<RoomId>>> {
        self.inner.timeline_rooms.subscribe()
    }

    /// Replaces the rooms whose live timeline list runs (timeline area only). Watchers are woken
    /// only on a change.
    pub(crate) fn set_timeline_rooms(&self, rooms: BTreeSet<RoomId>) {
        self.inner.timeline_rooms.send_if_modified(|current| {
            if **current == rooms {
                return false;
            }
            *current = Arc::new(rooms);
            true
        });
    }

    /// Replaces the hidden rooms (extras area only). Watchers are woken only on a change.
    pub fn set_hidden_rooms(&self, rooms: BTreeSet<RoomId>) {
        self.inner.hidden_rooms.send_if_modified(|current| {
            if **current == rooms {
                return false;
            }
            *current = Arc::new(rooms);
            true
        });
    }

    /// Broadcasts an event to the UI. Having no subscriber is not an error.
    pub fn emit(&self, event: Event) {
        let _ = self.inner.events.send(event);
    }

    /// Subscribes to the events the core emits, for core-internal watchers (the UI gets the same
    /// stream). A receiver that falls behind gets `RecvError::Lagged` and misses events.
    pub fn subscribe_events(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// Broadcasts `Event::Error`.
    pub fn error(&self, area: Area, request: Option<RequestId>, kind: ErrorKind) {
        self.emit(Event::Error {
            area,
            request,
            kind,
        });
    }

    /// The thread membership store of this core.
    pub(crate) fn thread_members(&self) -> &Arc<crate::timeline::thread_members::ThreadMembers> {
        &self.inner.thread_members
    }

    /// The per-run cache of the key backup downloads.
    pub(crate) fn backup_downloads(&self) -> &Arc<crate::crypto::Downloads> {
        &self.inner.backup_downloads
    }

    /// Subscribes to the internal taps.
    pub fn taps(&self) -> broadcast::Receiver<Tap> {
        self.inner.taps.subscribe()
    }

    /// Publishes a tap (timeline area only).
    pub fn publish_tap(&self, tap: Tap) {
        let _ = self.inner.taps.send(tap);
    }

    /// Producer tasks of the live list subscriptions.
    pub fn lists(&self) -> &ListRegistry {
        &self.inner.lists
    }

    /// Registers a long-lived background task (a watcher, a backup loop…) under `key`,
    /// aborting the task previously registered there. Tasks belong to this core: they are
    /// aborted when the core stops (its last `CoreHandle` is dropped), even if they hold a
    /// `CoreCtx` clone, so several cores (e.g. parallel tests) never share one.
    /// Use a key prefixed by the area, e.g. `"crypto.status"`.
    pub fn replace_task(&self, key: &'static str, task: AbortHandle) {
        let mut tasks = self.tasks();
        // A task that was mid-poll when the core stopped (a startup task opening a store) may
        // register its own tasks after the stop drained the map: they would hold this context,
        // and with it the event sender, forever.
        if self.inner.stopped.load(Ordering::Acquire) {
            task.abort();
            return;
        }
        if let Some(previous) = tasks.insert(key, task) {
            previous.abort();
        }
    }

    /// Aborts every registered task and detaches the tap handlers. Called by the dispatch
    /// loop when the core stops. The tap handlers hold `CoreCtx` clones and the client holds
    /// the handlers, so they must go here too: otherwise they would keep the core alive.
    /// A stopped core also drops its client and then releases its account claim, so another core
    /// may open the account only once this core no longer holds its store.
    pub fn abort_all_tasks(&self) {
        {
            let mut tasks = self.tasks();
            self.inner.stopped.store(true, Ordering::Release);
            for (_, task) in tasks.drain() {
                task.abort();
            }
        }
        // Also detaches the tap handlers.
        self.set_client(None);
        self.set_claim(None);
    }

    /// Aborts and forgets the task registered under `key`, if any.
    pub fn abort_task(&self, key: &'static str) {
        if let Some(task) = self.tasks().remove(key) {
            task.abort();
        }
    }

    /// Whether a task is registered under `key` (tests: a logout must forget its task).
    #[cfg(test)]
    pub(crate) fn has_task(&self, key: &'static str) -> bool {
        self.tasks().contains_key(&key)
    }

    fn tasks(&self) -> std::sync::MutexGuard<'_, HashMap<&'static str, AbortHandle>> {
        // A panic while holding this lock leaves the map consistent: recover it.
        self.inner
            .tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn tap_guards(&self) -> std::sync::MutexGuard<'_, Option<Attachment>> {
        // The guards are plain values: a panic while holding this lock leaves them valid.
        self.inner
            .tap_guards
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod task_tests {
    use super::*;
    use crate::test_util::test_config;

    fn ctx(dir: &std::path::Path) -> CoreCtx {
        CoreCtx::new(test_config(dir), broadcast::Sender::new(8))
    }

    #[tokio::test]
    async fn replace_task_aborts_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let first = tokio::spawn(std::future::pending::<()>());
        ctx.replace_task("test.watch", first.abort_handle());
        ctx.replace_task(
            "test.watch",
            tokio::spawn(std::future::pending::<()>()).abort_handle(),
        );
        assert!(first.await.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn task_registered_after_the_stop_is_aborted() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        ctx.abort_all_tasks();
        let late = tokio::spawn(std::future::pending::<()>());
        ctx.replace_task("test.late", late.abort_handle());
        assert!(late.await.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn stopping_the_core_releases_its_account() {
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::shared::SharedStores::new(&dir.path().join("data"));
        let config = CoreConfig {
            shared: shared.clone(),
            ..test_config(dir.path())
        };
        let ctx = CoreCtx::new(config, broadcast::Sender::new(8));
        ctx.set_claim(shared.claim("@alice:example.org"));
        assert!(shared.claim("@alice:example.org").is_none());

        ctx.abort_all_tasks();
        assert!(shared.claim("@alice:example.org").is_some());
    }

    #[tokio::test]
    async fn dropping_the_core_aborts_its_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let task = tokio::spawn(std::future::pending::<()>());
        ctx(dir.path()).replace_task("test.watch", task.abort_handle());
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
