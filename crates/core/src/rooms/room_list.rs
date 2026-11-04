//! 2.2 Room list (stub, W2.2 fills it).

use super::RoomsState;
use crate::api::ListSubscription;
use crate::ctx::CoreCtx;

/// Serves `ListKey::RoomList`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(_sub: ListSubscription, _state: &RoomsState, _ctx: &CoreCtx) {}
