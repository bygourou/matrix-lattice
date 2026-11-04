//! 2.4 Room actions (stub, W2.4 fills it).

use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Sets or clears the favourite tag.
pub(super) async fn set_favourite(
    _request: RequestId,
    _room: RoomId,
    _value: bool,
    _ctx: &CoreCtx,
) {
}

/// Sets or clears the low-priority tag.
pub(super) async fn set_low_priority(
    _request: RequestId,
    _room: RoomId,
    _value: bool,
    _ctx: &CoreCtx,
) {
}

/// Marks a room read or unread.
pub(super) async fn set_unread(_request: RequestId, _room: RoomId, _unread: bool, _ctx: &CoreCtx) {}

/// Leaves a room.
pub(super) async fn leave(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Forgets a room.
pub(super) async fn forget(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}
