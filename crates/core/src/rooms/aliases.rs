//! 2.10b Room aliases (stub, filled by its W2 task).

use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Aliases`.
pub(super) async fn get(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Creates a local alias.
pub(super) async fn add_local(_request: RequestId, _room: RoomId, _alias: String, _ctx: &CoreCtx) {}

/// Deletes a local alias.
pub(super) async fn remove_local(
    _request: RequestId,
    _room: RoomId,
    _alias: String,
    _ctx: &CoreCtx,
) {
}

/// Publishes or unpublishes an alias.
pub(super) async fn set_published(
    _request: RequestId,
    _room: RoomId,
    _alias: String,
    _published: bool,
    _ctx: &CoreCtx,
) {
}

/// Sets or clears the canonical alias.
pub(super) async fn set_canonical(
    _request: RequestId,
    _room: RoomId,
    _alias: Option<String>,
    _ctx: &CoreCtx,
) {
}
