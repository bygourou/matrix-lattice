//! State shared by the rooms area's tasks: the sync service and the room list query.

use std::sync::Arc;

use matrix_sdk_ui::sync_service::SyncService;
use tokio::sync::{Notify, watch};

use crate::api::rooms::RoomListQuery;

/// Shared by every command and list task of the rooms area. Cheap to share by `&`.
pub struct RoomsState {
    /// The running sync service; `None` until `StartSync` and after `StopSync`.
    pub sync: watch::Sender<Option<Arc<SyncService>>>,
    /// Current room list query; the room list producer reacts to changes.
    pub query: watch::Sender<RoomListQuery>,
    /// Notified by `LoadMoreRooms`; the room list producer adds one page.
    pub more_rooms: Notify,
}

impl Default for RoomsState {
    fn default() -> Self {
        Self {
            sync: watch::Sender::new(None),
            query: watch::Sender::new(RoomListQuery::default()),
            more_rooms: Notify::new(),
        }
    }
}

impl std::fmt::Debug for RoomsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomsState")
            .field("syncing", &self.sync.borrow().is_some())
            .field("query", &*self.query.borrow())
            .finish_non_exhaustive()
    }
}
