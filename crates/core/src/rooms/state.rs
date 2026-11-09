//! State shared by the rooms area's tasks: the sync service, the room list query and scope.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use matrix_sdk_ui::sync_service::SyncService;
use tokio::sync::{Notify, watch};

use crate::api::rooms::{RoomListQuery, SpaceScope};

/// Shared by every command and list task of the rooms area. Cheap to share by `&`.
pub struct RoomsState {
    /// The running sync service; `None` until `StartSync` and after `StopSync`.
    pub sync: watch::Sender<Option<Arc<SyncService>>>,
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
            .field("query", &*self.query.borrow())
            .field("scope", &*self.scope.borrow())
            .finish_non_exhaustive()
    }
}
