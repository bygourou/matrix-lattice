//! Locally recording the read receipts Lattice itself sent.
//!
//! The SDK only saves a receipt when sync echoes it back. Under sliding sync the
//! receipts extension only covers subscribed rooms, and the room list action marks
//! read a room that may not be open, so without a local copy the room badge, the
//! unread-thread dots and the threads centre could keep the old unread state for
//! good. After the homeserver accepted the receipt, we store it in the state store
//! (where the thread unread scan reads read receipts) and, for a whole-room mark,
//! clear the room's local unread counts and announce the change to the room list.

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex, PoisonError};

use matrix_sdk::Room;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::{
    Receipt, ReceiptEventContent, ReceiptThread, ReceiptType as ContentReceiptType,
};
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedRoomId, OwnedUserId};
use matrix_sdk_base::read_receipts::{LatestReadReceipt, ReadReceipts};
use matrix_sdk_base::sync::UnreadNotificationsCount;
use matrix_sdk_base::{RoomInfoNotableUpdateReasons, StateChanges};

use super::notification_mode::emit_notable_update;

/// Saves an own receipt in the state store, then announces the room-info update so
/// the room list and the unread-thread scan re-read the room.
pub(crate) async fn record_own_receipt(
    room: &Room,
    event: OwnedEventId,
    timestamp: Option<MilliSecondsSinceUnixEpoch>,
    receipt_type: ReceiptType,
    thread: ReceiptThread,
) {
    if let Err(err) = save_receipt(room, &event, timestamp, &receipt_type, thread).await {
        tracing::warn!(%err, "could not save own receipt locally");
    }
    emit_notable_update(room).await;
}

/// Saves an own unthreaded receipt marking the whole room read and clears the room's
/// local unread counts. `latest_main` is the event the SDK's client-side unread count
/// can match: a receipt on a thread reply is not part of its main timeline, so using
/// that event id there would make the count fall back to counting every loaded event.
pub(crate) async fn mark_room_read_locally(
    room: &Room,
    receipt_event: OwnedEventId,
    latest_main: OwnedEventId,
    timestamp: Option<MilliSecondsSinceUnixEpoch>,
    receipt_type: ReceiptType,
) {
    if let Err(err) = save_receipt(
        room,
        &receipt_event,
        timestamp,
        &receipt_type,
        ReceiptThread::Unthreaded,
    )
    .await
    {
        tracing::warn!(%err, "could not save own receipt locally");
    }
    clear_counts_locally(room, latest_main).await;
}

/// Clears the room's local unread counts after an own receipt covered its latest event of
/// the main timeline (`latest_main`, which the SDK's client-side count matches from now on),
/// and remembers the room's latest message as read so a server count computed before the
/// receipt reached the server cannot bring the badge back (see [`read_to_latest`]).
pub(crate) async fn clear_counts_locally(room: &Room, latest_main: OwnedEventId) {
    note_read_to_latest(room);
    let receipts = ReadReceipts {
        latest_active: Some(LatestReadReceipt {
            event_id: latest_main,
        }),
        ..ReadReceipts::default()
    };
    let saved = room
        .update_and_save_room_info(move |mut info| {
            info.update_notification_count(UnreadNotificationsCount::default());
            info.set_read_receipts(receipts);
            (info, RoomInfoNotableUpdateReasons::READ_RECEIPT)
        })
        .await;
    if let Err(err) = saved {
        tracing::warn!(%err, "could not clear local unread counts after marking read");
        emit_notable_update(room).await;
    }
}

/// Rooms Lattice marked read up to their latest message, with that message's id. Kept in
/// memory: after a restart the server counts of the first sync already include the receipt.
/// `None` when the latest message was not computed yet: the next one computed ends the mark.
static READ_TO: LazyLock<Mutex<HashMap<ReadKey, ReadMark>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// What a room looked like when Lattice marked it read: its latest message, and the
/// server's notification and highlight counts of that moment.
#[derive(Clone, Debug, PartialEq)]
struct ReadMark {
    latest: Option<OwnedEventId>,
    notifications: u64,
    highlights: u64,
}

/// A room of one account: the homeserver, the own user and the room.
type ReadKey = (String, OwnedUserId, OwnedRoomId);

fn read_key(room: &Room) -> ReadKey {
    (
        room.client().homeserver().to_string(),
        room.own_user_id().to_owned(),
        room.room_id().to_owned(),
    )
}

/// Remembers that `room` was read up to its current latest message.
fn note_read_to_latest(room: &Room) {
    let counts = room.unread_notification_counts();
    let mark = ReadMark {
        latest: room.latest_event().event_id(),
        notifications: counts.notification_count,
        highlights: counts.highlight_count,
    };
    READ_TO
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(read_key(room), mark);
}

/// Whether Lattice marked `room` read and no newer message arrived since. The server's
/// notification and highlight counts then lag behind (a sync answered before the receipt
/// was applied, or a homeserver slow to recompute them) and must not count: the
/// client-side counts, computed from the own receipt, are the truth. Once a newer message
/// arrives, or a server count rises above its value at mark time, the server has seen the
/// receipt and a newer event, so its counts are trusted again.
pub(crate) fn read_to_latest(room: &Room) -> bool {
    let mut read_to = READ_TO.lock().unwrap_or_else(PoisonError::into_inner);
    let key = read_key(room);
    let Some(marked) = read_to.get(&key) else {
        return false;
    };
    let counts = room.unread_notification_counts();
    // A server count above its value at mark time means a newer notifying event reached
    // the server, even one that never becomes the latest message (an undecryptable one).
    if room.latest_event().event_id() == marked.latest
        && counts.notification_count <= marked.notifications
        && counts.highlight_count <= marked.highlights
    {
        return true;
    }
    read_to.remove(&key);
    false
}

/// Stores one own receipt in the state store.
async fn save_receipt(
    room: &Room,
    event: &OwnedEventId,
    timestamp: Option<MilliSecondsSinceUnixEpoch>,
    receipt_type: &ReceiptType,
    thread: ReceiptThread,
) -> Result<(), matrix_sdk_base::StoreError> {
    let ts = timestamp.unwrap_or_else(MilliSecondsSinceUnixEpoch::now);
    let mut receipt = Receipt::new(ts);
    if thread != ReceiptThread::Unthreaded {
        receipt.thread = thread;
    }
    let mut users = BTreeMap::new();
    users.insert(room.own_user_id().to_owned(), receipt);
    let kind = match receipt_type {
        ReceiptType::Read => ContentReceiptType::Read,
        ReceiptType::ReadPrivate => ContentReceiptType::ReadPrivate,
        _ => return Ok(()),
    };
    let mut kinds = BTreeMap::new();
    kinds.insert(kind, users);
    let mut content = BTreeMap::new();
    content.insert(event.clone(), kinds);
    let mut changes = StateChanges::default();
    changes.add_receipts(room.room_id(), ReceiptEventContent(content));
    room.client().state_store().save_changes(&changes).await
}
