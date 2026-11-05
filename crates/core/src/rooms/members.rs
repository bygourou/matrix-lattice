//! 2.9 Members (stub, W2.9 fills it).

use crate::api::{ListSubscription, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

/// Serves `ListKey::Members(room)`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(_sub: ListSubscription, _room: RoomId, _ctx: &CoreCtx) {}

/// Which membership action to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moderation {
    /// Kick.
    Kick,
    /// Ban.
    Ban,
    /// Unban.
    Unban,
}

/// Invites a user; answers `RoomsEvt::ActionDone`.
pub(super) async fn invite(_request: RequestId, _room: RoomId, _user: UserId, _ctx: &CoreCtx) {}

/// Kicks, bans or unbans; answers `RoomsEvt::ActionDone`.
pub(super) async fn moderate(
    _request: RequestId,
    _action: Moderation,
    _room: RoomId,
    _user: UserId,
    _reason: Option<String>,
    _ctx: &CoreCtx,
) {
}

/// Searches the user directory; answers `RoomsEvt::UserSearchResults`.
pub(super) async fn search_users(_request: RequestId, _term: String, _limit: u64, _ctx: &CoreCtx) {}
