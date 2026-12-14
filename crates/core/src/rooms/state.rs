//! State shared by the rooms area's tasks: the sync backend, the room list query and scope.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use tokio::sync::{Notify, watch};

use super::sync::SyncBackend;

use crate::api::rooms::{RoomListQuery, SpaceScope};

/// Shared by every command and list task of the rooms area. Cheap to share by `&`.
pub struct RoomsState {
    /// The running sync backend; `None` until `StartSync` and after `StopSync`.
    pub(super) sync: watch::Sender<Option<Arc<SyncBackend>>>,
    /// Whether the current client has answered a first sync response. The sync
    /// watcher sets it on that first response; every reset (stop, replacement, failed
    /// start) bumps `sync_generation` with it, so a stale watcher of the previous
    /// backend can no longer set it (see the lifecycle). The room list producer (R2b)
    /// reads `RoomListLoaded` from this flag.
    pub(super) synced: watch::Sender<bool>,
    /// Generation of `synced`: bumped on every reset of the flag. A backend's watcher
    /// captures it at install and may set `synced` only while it still matches.
    pub(super) sync_generation: Arc<AtomicU64>,
    /// Current room list query; the room list producer reacts to changes.
    pub query: watch::Sender<RoomListQuery>,
    /// Current room list scope (home or one space); the room list producer reacts to changes.
    pub scope: watch::Sender<SpaceScope>,
    /// Notified by `LoadMoreRooms`; the room list producer adds one page.
    pub more_rooms: Arc<Notify>,
    /// Bumped by `StopSync`; `StartSync` compares it before installing a service built
    /// while a stop arrived.
    pub stops: AtomicU64,
}

impl Default for RoomsState {
    fn default() -> Self {
        Self {
            sync: watch::Sender::new(None),
            synced: watch::Sender::new(false),
            sync_generation: Arc::new(AtomicU64::new(0)),
            query: watch::Sender::new(RoomListQuery::default()),
            scope: watch::Sender::new(SpaceScope::Home {
                show_all_rooms: false,
            }),
            more_rooms: Arc::new(Notify::new()),
            stops: AtomicU64::new(0),
        }
    }
}

impl std::fmt::Debug for RoomsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomsState")
            .field("syncing", &self.sync.borrow().is_some())
            .field("synced", &*self.synced.borrow())
            .field("query", &*self.query.borrow())
            .field("scope", &*self.scope.borrow())
            .finish_non_exhaustive()
    }
}
