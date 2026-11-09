//! 2.17 Account notification rules (stub, filled by its W2 task).

use crate::api::RequestId;
use crate::api::rooms::{ChatCategory, NotifyMode, NotifyRule};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::NotificationSettings`.
pub(super) async fn get(_request: RequestId, _ctx: &CoreCtx) {}

/// Sets the default mode of one kind of chat.
pub(super) async fn set_default_mode(
    _request: RequestId,
    _category: ChatCategory,
    _mode: NotifyMode,
    _ctx: &CoreCtx,
) {
}

/// Turns one rule on or off.
pub(super) async fn set_rule(
    _request: RequestId,
    _rule: NotifyRule,
    _enabled: bool,
    _ctx: &CoreCtx,
) {
}

/// Adds a keyword.
pub(super) async fn add_keyword(_request: RequestId, _keyword: String, _ctx: &CoreCtx) {}

/// Removes a keyword.
pub(super) async fn remove_keyword(_request: RequestId, _keyword: String, _ctx: &CoreCtx) {}

/// Turns email notifications on or off for an address.
pub(super) async fn set_email(_request: RequestId, _email: String, _enabled: bool, _ctx: &CoreCtx) {
}
