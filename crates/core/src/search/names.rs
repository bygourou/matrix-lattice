//! Sender names of search hits and of their context lines: the display name in the room, read
//! from the local state. No request is made, so a member the client does not know keeps `None`.

use matrix_sdk::Client;
use matrix_sdk::ruma::{RoomId as SdkRoomId, UserId as SdkUserId};

use crate::api::search::SearchHit;
use crate::api::{RoomId, UserId};

/// Fills `sender_name` of the hits and of their context lines. A context line is in the room of
/// its hit, so both use the same room.
pub(super) async fn fill(client: &Client, hits: &mut [SearchHit]) {
    for hit in hits {
        hit.sender_name = name_of(client, &hit.room, &hit.sender).await;
        for line in hit.before.iter_mut().chain(hit.after.iter_mut()) {
            line.sender_name = name_of(client, &hit.room, &line.sender).await;
        }
    }
}

/// The display name of `sender` in `room`, `None` when the room or the member is not known
/// locally, or when the member has no display name.
async fn name_of(client: &Client, room: &RoomId, sender: &UserId) -> Option<String> {
    let room_id = SdkRoomId::parse(room.as_str()).ok()?;
    let sender_id = SdkUserId::parse(sender.as_str()).ok()?;
    let room = client.get_room(&room_id)?;
    let member = room.get_member_no_sync(&sender_id).await.ok()??;
    member.display_name().map(str::to_owned)
}
