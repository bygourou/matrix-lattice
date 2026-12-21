//! Locally recording the read receipts Lattice itself sent.
//!
//! The SDK only saves a receipt when sync echoes it back. Under sliding sync the
//! receipts extension only covers subscribed rooms, and the room list action marks
//! read a room that may not be open, so without a local copy the room badge, the
//! unread-thread dots and the threads centre could keep the old unread state for
//! good. After the homeserver accepted the receipt, we store it in the state store
//! (where the thread unread scan reads read receipts) and, for a whole-room mark,
//! clear the room's local unread counts and announce the change to the room list.

use std::collections::BTreeMap;

use matrix_sdk::Room;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::{
    Receipt, ReceiptEventContent, ReceiptThread, ReceiptType as ContentReceiptType,
};
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, OwnedEventId};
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
