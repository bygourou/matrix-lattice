//! 2.6 Create room / DM (stub, W2.6 fills it).

use crate::api::rooms::CreateRoomOptions;
use crate::api::{RequestId, UserId};
use crate::ctx::CoreCtx;

/// Creates a room; answers `RoomsEvt::RoomCreated`.
pub(super) async fn create_room(_request: RequestId, _options: CreateRoomOptions, _ctx: &CoreCtx) {}

/// Opens or reuses a DM; answers `RoomsEvt::DmReady`.
pub(super) async fn create_dm(_request: RequestId, _user: UserId, _ctx: &CoreCtx) {}
