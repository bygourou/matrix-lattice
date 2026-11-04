//! 2.1 Sync service (stub, W2.1 fills it).

use super::RoomsState;
use crate::ctx::CoreCtx;

/// Builds and starts the `SyncService` and publishes its state as `RoomsEvt::SyncState`.
pub(super) async fn start(_state: &RoomsState, _ctx: &CoreCtx) {}

/// Stops the `SyncService` and emits `SyncStatus::Idle`.
pub(super) async fn stop(_state: &RoomsState, _ctx: &CoreCtx) {}
