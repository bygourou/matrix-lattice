//! Key backup (4.6). Stub: the implementer replaces it.

use matrix_sdk::encryption::EncryptionSettings;

use crate::api::{RequestId, RoomId};
use crate::ctx::CoreCtx;

/// The client encryption settings Lattice wants (W1 passes them to the client builder).
pub fn encryption_settings() -> EncryptionSettings {
    EncryptionSettings::default()
}

/// Handles `CryptoCmd::WatchBackupProgress`.
pub(super) async fn watch_progress(ctx: &CoreCtx) {
    let _ = ctx;
}

/// Handles `CryptoCmd::DownloadRoomKey`.
pub(super) async fn download_room_key(
    request: RequestId,
    room: RoomId,
    session_id: String,
    ctx: &CoreCtx,
) {
    let _ = (request, room, session_id, ctx);
}
