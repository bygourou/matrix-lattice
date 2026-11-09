//! 2.13 Room notifications (stub, filled by its W2 task).

use crate::api::rooms::NotifyMode;
use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::RoomNotificationMode`.
pub(super) async fn get(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}

/// Sets the per-room mode; `Default` removes the per-room rule.
pub(super) async fn set(_request: RequestId, _room: RoomId, _mode: NotifyMode, _ctx: &CoreCtx) {}
