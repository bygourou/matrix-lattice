//! Identity status per room member (4.10).

use crate::api::RequestId;
use crate::api::RoomId;
use crate::ctx::CoreCtx;

/// Handles `CryptoCmd::GetRoomIdentities`.
pub(super) async fn room_identities(_request: RequestId, _room: RoomId, _ctx: &CoreCtx) {}
