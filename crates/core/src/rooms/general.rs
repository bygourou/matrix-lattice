//! 2.10a Room settings: general (stub, filled by its W2 task).

use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::RoomSettings`.
pub(super) async fn get(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Name, topic and URL previews: `ActionDone` on success.
pub(super) async fn set_name(_request: RequestId, _room: RoomId, _name: String, _ctx: &CoreCtx) {}

/// Sets the topic.
pub(super) async fn set_topic(_request: RequestId, _room: RoomId, _topic: String, _ctx: &CoreCtx) {}

/// Uploads and sets the avatar.
pub(super) async fn set_avatar(
    _request: RequestId,
    _room: RoomId,
    _mime: String,
    _data: Vec<u8>,
    _ctx: &CoreCtx,
) {
}

/// Removes the avatar.
pub(super) async fn remove_avatar(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Turns URL previews on or off for us.
pub(super) async fn set_url_previews(
    _request: RequestId,
    _room: RoomId,
    _enabled: bool,
    _ctx: &CoreCtx,
) {
}
