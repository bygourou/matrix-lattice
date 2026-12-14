//! 2.1 Sync: the backend seam. `lifecycle` installs and stops the one running backend,
//! `supervisor` turns its phases and responses into the published `SyncStatus`,
//! `backend` / `sliding` / `classic` are the transports themselves, and `mode` picks
//! the transport at every start (`plan/legacy-sync.md`).

mod backend;
mod classic;
mod lifecycle;
mod mode;
mod sliding;
mod supervisor;

pub(super) use backend::SyncBackend;
pub(super) use lifecycle::{start, stop, watch_client};
pub(super) use sliding::{SUBSCRIBE_TASK, follow_timeline_rooms};
