//! The cached user-defined notification mode of a room, and the notable update that
//! makes the room list re-read it. Shared by the classic sync backend, which fills the
//! cache from each sync response, and by Lattice's own notification-mode changes
//! (`rooms::notifications`, `extras::mute`), whose server echo arrives only on a later
//! sync and fills the cache without a notable update.

use matrix_sdk::Room;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk_base::RoomInfoNotableUpdateReasons;

/// Sets (or clears, for `None`) the cached user-defined notification mode of `room`, and
/// emits a room-info notable update when it changed.
///
/// `update_cached_user_defined_notification_mode` and
/// `clear_user_defined_notification_mode` only update the room's observable
/// `RoomInfo` (matrix-sdk-base `Room::info.update_if`): eyeball subscribers
/// are notified, but no `RoomInfoNotableUpdate` is broadcast. The room list
/// feed re-reads a room only on such an update (`merged_stream` in
/// `rooms/room_list/feed.rs`), so the badge would stay stale. Rewriting the
/// unchanged info through `update_room_info` broadcasts one, with the `NONE`
/// reason the SDK uses for changes it has no dedicated flag for; the feed
/// drops only recency-stamp-only updates, so this one re-renders the room.
pub(crate) async fn set_cached_notification_mode(room: &Room, mode: Option<RoomNotificationMode>) {
    if room.cached_user_defined_notification_mode() == mode {
        return;
    }
    match mode {
        Some(mode) => room.update_cached_user_defined_notification_mode(mode),
        None => room.clear_user_defined_notification_mode(),
    }
    emit_notable_update(room).await;
}

/// Broadcasts a room-info notable update for `room` with the `NONE` reason, so the
/// room list feed re-reads it. See [`set_cached_notification_mode`].
pub(crate) async fn emit_notable_update(room: &Room) {
    room.update_room_info(|info| (info, RoomInfoNotableUpdateReasons::NONE))
        .await;
}
