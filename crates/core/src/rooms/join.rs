//! 2.7 Join, knock, preview (stub, W2.7 fills it).

use crate::api::RequestId;
use crate::ctx::CoreCtx;

/// Joins by ID, alias or matrix.to link; answers `RoomsEvt::Joined`.
pub(super) async fn join(_request: RequestId, _target: String, _via: Vec<String>, _ctx: &CoreCtx) {}

/// Knocks; answers `RoomsEvt::ActionDone`.
pub(super) async fn knock(
    _request: RequestId,
    _target: String,
    _via: Vec<String>,
    _reason: Option<String>,
    _ctx: &CoreCtx,
) {
}

/// Previews a room we are not in; answers `RoomsEvt::RoomPreview`.
pub(super) async fn preview(
    _request: RequestId,
    _target: String,
    _via: Vec<String>,
    _ctx: &CoreCtx,
) {
}
