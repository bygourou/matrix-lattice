//! 2.14b Spaces: hierarchy browse (stub, filled by its W2 task).

use crate::api::{ListSubscription, RoomId};
use crate::ctx::CoreCtx;

/// Loads the next page of a space hierarchy.
pub(super) async fn load_more(_space: RoomId, _ctx: &CoreCtx) {}

/// Serves `ListKey::SpaceChildren(space)`.
pub(super) fn subscribe(_sub: ListSubscription, _space: RoomId, _ctx: &CoreCtx) {}
