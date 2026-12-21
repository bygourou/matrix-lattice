//! State shared by the rooms area's tasks: the sync backend, the room list query and scope.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use tokio::sync::{Notify, watch};

use super::sync::SyncBackend;

use crate::api::RoomId;
use crate::api::rooms::{RoomListQuery, SpaceScope, UnreadThreadRoom};

/// Whether the current backend has answered its first sync response, with the generation of
/// the last reset: a consumer that missed a coalesced false-then-true still sees the new
/// generation, so it can announce the list loaded again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    /// Whether the backend answered its first sync response.
    pub answered: bool,
    /// Counts the resets (start, stop, client change): the generation of `answered`.
    pub generation: u64,
}

/// The rooms with unread threads, as the thread activity scanner last saw them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ThreadUnread {
    /// The rows of the `UnreadThreads` list, in the activity centre's order.
    pub(super) rows: Vec<UnreadThreadRoom>,
    /// The room IDs that have at least one unread thread.
    pub(super) rooms: BTreeSet<RoomId>,
}

impl ThreadUnread {
    /// Whether `room` has at least one unread thread.
    pub(super) fn contains(&self, room: &RoomId) -> bool {
        self.rooms.contains(room)
    }
}

/// Shared by every command and list task of the rooms area. Cheap to share by `&`.
pub struct RoomsState {
    /// The running sync backend; `None` until `StartSync` and after `StopSync`.
    pub(super) sync: watch::Sender<Option<Arc<SyncBackend>>>,
    /// Whether the current client has answered a first sync response, with its generation:
    /// the sync watcher sets `answered` on that response, and every reset (stop, replacement,
    /// failed start) bumps `generation` and clears `answered` under the watch lock, so a
    /// stale watcher of the previous backend can no longer set it (see the lifecycle). The
    /// room list producer reads `RoomListLoaded` from it.
    pub(super) synced: watch::Sender<Synced>,
    /// Current room list query; the room list producer reacts to changes.
    pub query: watch::Sender<RoomListQuery>,
    /// Current room list scope (home or one space); the room list producer reacts to changes.
    pub scope: watch::Sender<SpaceScope>,
    /// Rooms with unread threads: published by the thread activity scanner whether or not
    /// the `UnreadThreads` list is subscribed, read by the Unread filter, mark all read and
    /// the list subscription.
    pub(super) thread_unread: watch::Sender<Arc<ThreadUnread>>,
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
            synced: watch::Sender::new(Synced::default()),
            query: watch::Sender::new(RoomListQuery::default()),
            scope: watch::Sender::new(SpaceScope::Home {
                show_all_rooms: false,
            }),
            thread_unread: watch::Sender::new(Arc::default()),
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
