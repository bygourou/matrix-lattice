//! 2.14c Spaces: manage (stub, filled by its W2 task).

use crate::api::rooms::RoomAccess;
use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Adds a child to a space.
pub(super) async fn add_child(
    _request: RequestId,
    _space: RoomId,
    _child: RoomId,
    _suggested: bool,
    _ctx: &CoreCtx,
) {
}

/// Removes a child from a space.
pub(super) async fn remove_child(
    _request: RequestId,
    _space: RoomId,
    _child: RoomId,
    _ctx: &CoreCtx,
) {
}

/// Creates a space.
pub(super) async fn create_space(
    _request: RequestId,
    _name: String,
    _topic: Option<String>,
    _access: RoomAccess,
    _ctx: &CoreCtx,
) {
}
