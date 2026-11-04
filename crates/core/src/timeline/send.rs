//! Sending messages (W3.2a). Stub written by the orchestrator: task 3.2a replaces the
//! body, keeping the signature.

use crate::api::timeline::{TextFormat, TextKind};
use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::{compose, registry};

/// Handles `TimelineCmd::SendText`.
pub(super) async fn handle(
    request: RequestId,
    room: RoomId,
    body: String,
    format: TextFormat,
    kind: TextKind,
    ctx: &CoreCtx,
) {
    let _ = (
        request,
        ctx,
        registry::timeline_for,
        compose::build(&body, format, kind),
        room,
    );
}
