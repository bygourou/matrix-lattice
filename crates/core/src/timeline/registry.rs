//! Open timelines: one per room, the 3 most recent kept warm (W3.1).
//! Stub written by the orchestrator: task 3.1 replaces the bodies, keeping the signatures.

use std::sync::Arc;

use matrix_sdk_ui::timeline::Timeline;

use crate::api::{EventId, ListSubscription, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;

/// The open timeline of `room`, building it if needed.
pub(super) async fn timeline_for(
    ctx: &CoreCtx,
    room: &RoomId,
) -> Result<Arc<Timeline>, TimelineError> {
    let _ = (ctx, room);
    Err(TimelineError::RoomNotFound)
}

/// Serves `ListKey::Timeline(room)`: snapshot as a `Reset`, then every diff.
pub(super) async fn subscribe(sub: ListSubscription, ctx: &CoreCtx) {
    let _ = (sub, ctx, super::item::content_to_vm);
}

/// Stops the producer of `room`'s list.
pub(super) fn close(ctx: &CoreCtx, room: &RoomId) {
    let _ = (ctx, room);
}

/// Handles `TimelineCmd::PaginateBackwards`.
pub(super) async fn paginate(request: RequestId, room: RoomId, num_events: u16, ctx: &CoreCtx) {
    let _ = (request, room, num_events, ctx);
}

/// Handles `TimelineCmd::Focus`.
pub(super) async fn focus(request: RequestId, room: RoomId, event: Option<EventId>, ctx: &CoreCtx) {
    let _ = (request, room, event, ctx);
}
