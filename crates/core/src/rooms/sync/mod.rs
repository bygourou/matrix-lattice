//! 2.1 Sync: the backend seam. `lifecycle` installs and stops the one running backend,
//! `supervisor` turns its phases and responses into the published `SyncStatus`, and
//! `backend` / `sliding` are the transports themselves (phase 1: sliding sync only;
//! the classic `/sync` backend joins as a second `SyncBackend` variant in phase 2,
//! see `plan/legacy-sync.md`).

mod backend;
mod lifecycle;
mod sliding;
mod supervisor;

pub(super) use backend::SyncBackend;
pub(super) use lifecycle::{start, stop, watch_client};
pub(super) use sliding::{SUBSCRIBE_TASK, follow_timeline_rooms};
