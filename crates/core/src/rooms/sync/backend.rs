//! The sync backend seam: one closed enum behind which every sync transport hides.
//!
//! The sliding-sync backend ships with the seam; the classic `/sync` backend is its
//! second variant (see `plan/legacy-sync.md`). The method set below is the one both fit:
//! `set_focus_rooms` is a no-op there (every room syncs), its `responses()` beats come
//! from its `sync_once` loop, and its phases come from that loop's outcome.
//!
//! An enum, not a trait object: async methods cannot be used through `dyn` without the
//! `async-trait` dependency, which this crate does not have.

use std::pin::Pin;

use futures_util::Stream;
use matrix_sdk_ui::room_list_service::RoomListService;

use super::classic::ClassicBackend;
use super::sliding::SlidingBackend;
use crate::api::RoomId;

/// Which sync transport a backend runs, chosen at every start by `mode::detect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncMode {
    /// Simplified sliding sync (`SyncService`, MSC4186).
    Sliding,
    /// Classic `/sync` (`Client::sync_once` loop), for servers without MSC4186.
    Classic,
}

/// What a backend reports, reduced to what the status supervisor needs. Backend-neutral:
/// each backend maps its own transport states onto these.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Phase {
    /// Not running (our own stop).
    Idle,
    /// The sync loop is running.
    Running,
    /// The transport is offline.
    Offline,
    /// The sync loop failed (or ended on its own): the supervisor restarts it.
    Error(String),
}

/// The running sync transport. Exactly one backend exists at a time, held by
/// `RoomsState::sync` as `Arc<SyncBackend>`; replacing it (client change, stop) is how
/// the lifecycle swaps transports.
pub(in crate::rooms) enum SyncBackend {
    /// Simplified sliding sync over `SyncService`.
    Sliding(SlidingBackend),
    /// Classic `/sync` over a `sync_once` loop.
    Classic(ClassicBackend),
}

impl SyncBackend {
    /// The transport this backend runs.
    pub(super) fn mode(&self) -> SyncMode {
        match self {
            Self::Sliding(_) => SyncMode::Sliding,
            Self::Classic(_) => SyncMode::Classic,
        }
    }

    /// Starts (or restarts) the sync loop. Idempotent, like the SDK's `start`.
    pub(super) async fn start(&self) {
        match self {
            Self::Sliding(backend) => backend.start().await,
            Self::Classic(backend) => backend.start().await,
        }
    }

    /// Stops the sync loop. Mirrors the SDK's `stop`, which reports the `Idle` phase.
    pub(super) async fn stop(&self) {
        match self {
            Self::Sliding(backend) => backend.stop().await,
            Self::Classic(backend) => backend.stop().await,
        }
    }

    /// The backend's phases (`Idle` / `Running` / `Offline` / `Error`), until stopped.
    pub(super) fn phases(&self) -> Pin<Box<dyn Stream<Item = Phase> + Send>> {
        match self {
            Self::Sliding(backend) => backend.phases(),
            Self::Classic(backend) => backend.phases(),
        }
    }

    /// One item per successful sync response (also an empty one). The supervisor turns
    /// these beats into `Running` / `Stalled` and into recovery reports.
    pub(super) fn responses(&self) -> Pin<Box<dyn Stream<Item = ()> + Send>> {
        match self {
            Self::Sliding(backend) => backend.responses(),
            Self::Classic(backend) => backend.responses(),
        }
    }

    /// Subscribes the transport to the rooms with an open timeline, so the server sends
    /// their receipts. The classic backend needs nothing here: it syncs every room.
    pub(super) async fn set_focus_rooms(&self, rooms: &[RoomId]) {
        match self {
            Self::Sliding(backend) => backend.set_focus_rooms(rooms).await,
            Self::Classic(backend) => backend.set_focus_rooms(rooms).await,
        }
    }

    /// TEMPORARY, for R2b: the room list producer still reads the SDK's
    /// `RoomListService` through this accessor. R2b replaces that producer with the
    /// shared `RoomFeed`, this accessor goes away, and a backend without the SDK room
    /// list service (classic) returns `None` here until then.
    pub(in crate::rooms) fn room_list_service(&self) -> Option<&RoomListService> {
        match self {
            Self::Sliding(backend) => Some(backend.room_list_service()),
            Self::Classic(_) => None,
        }
    }
}
