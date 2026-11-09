//! 2.12 Roles & permissions (stub, filled by its W2 task).

use crate::api::rooms::PowerDefaults;
use crate::api::{RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Permissions`.
pub(super) async fn get(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Sets one user's level.
pub(super) async fn set_user_level(
    _request: RequestId,
    _room: RoomId,
    _user: UserId,
    _level: i64,
    _ctx: &CoreCtx,
) {
}

/// Sets the level needed for an event type.
pub(super) async fn set_event_level(
    _request: RequestId,
    _room: RoomId,
    _event_type: String,
    _level: i64,
    _ctx: &CoreCtx,
) {
}

/// Sets the room-wide defaults.
pub(super) async fn set_defaults(
    _request: RequestId,
    _room: RoomId,
    _defaults: PowerDefaults,
    _ctx: &CoreCtx,
) {
}
