//! 2.16 Pinned events (stub, filled by its W2 task).

use crate::api::{EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::PinnedEvents`.
pub(super) async fn list(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Pins an event.
pub(super) async fn pin(_request: RequestId, _room: RoomId, _event: EventId, _ctx: &CoreCtx) {}

/// Unpins an event.
pub(super) async fn unpin(_request: RequestId, _room: RoomId, _event: EventId, _ctx: &CoreCtx) {}
