//! 2.11 Room settings: security (stub, filled by its W2 task).

use crate::api::rooms::{HistoryVisibilitySetting, JoinRuleSetting};
use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::SecuritySettings`.
pub(super) async fn get(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Changes the join rule.
pub(super) async fn set_join_rule(
    _request: RequestId,
    _room: RoomId,
    _rule: JoinRuleSetting,
    _ctx: &CoreCtx,
) {
}

/// Allows or forbids guests.
pub(super) async fn set_guest_access(
    _request: RequestId,
    _room: RoomId,
    _allowed: bool,
    _ctx: &CoreCtx,
) {
}

/// Changes the history visibility.
pub(super) async fn set_history_visibility(
    _request: RequestId,
    _room: RoomId,
    _visibility: HistoryVisibilitySetting,
    _ctx: &CoreCtx,
) {
}

/// Turns on encryption.
pub(super) async fn enable_encryption(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}
