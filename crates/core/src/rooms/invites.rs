//! 2.5 Invites (stub, W2.5 fills it).

use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::InvitePreview`.
pub(super) async fn preview(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Accepts the invite.
pub(super) async fn accept(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Declines the invite, optionally ignoring the inviter.
pub(super) async fn decline(
    _request: RequestId,
    _room: RoomId,
    _ignore_inviter: bool,
    _ctx: &CoreCtx,
) {
}
