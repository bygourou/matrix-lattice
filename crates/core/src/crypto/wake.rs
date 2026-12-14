//! Flushes the crypto outgoing queue after a verification state change.
//!
//! In-room verification events (a user verified in a DM) reach us on the room-list sync
//! connection. The messages the SDK answers them with on its own (the SAS `key`, `mac`
//! and `done` events) are queued in the `OlmMachine`, and only a sync pass sends that
//! queue: on sliding sync the *encryption* connection does, in `SlidingSync::sync_once`
//! (matrix-sdk 0.19.1, `sliding_sync/mod.rs`), when a request starts and only with the
//! e2ee extension; on classic sync `Client::sync_once` sends the outgoing crypto
//! requests before and after every request (`client/mod.rs`), so this file works
//! unchanged under both backends. Either connection long-polls for 30 s, so without a
//! wake-up each queued message waited up to 30 s (about 1 try in 4 passed the 60 s SAS
//! event timeout and was cancelled).
//!
//! The SDK has no public flush. The server ends the long poll as soon as a to-device event
//! arrives, so the tracker sends one to our own device: an event type nobody handles, with an
//! empty content. The next iteration of the encryption connection then flushes the queue.

use matrix_sdk::Client;
use matrix_sdk::ruma::TransactionId;
use matrix_sdk::ruma::api::client::to_device::send_event_to_device::v3::{Messages, Request};
use matrix_sdk::ruma::events::AnyToDeviceEventContent;
use matrix_sdk::ruma::events::ToDeviceEventType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::to_device::DeviceIdOrAllDevices;

use crate::ctx::CoreCtx;

/// The event type of the wake-up message: the app id keeps it ours and unknown to others.
fn event_type() -> ToDeviceEventType {
    ToDeviceEventType::from(format!("{}.sync_wake", brand::APP_ID))
}

/// Asks the encryption sync to run now, so queued verification messages leave at once.
/// Spawns and returns at once; a failure only delays the messages to the next poll.
pub(super) fn flush_soon(ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        return;
    };
    tokio::spawn(async move {
        if let Err(err) = send(&client).await {
            tracing::debug!(error = %err, "verification: sync wake-up failed");
        }
    });
}

/// Sends the wake-up to our own device.
async fn send(client: &Client) -> Result<(), String> {
    let (Some(user), Some(device)) = (client.user_id(), client.device_id()) else {
        return Ok(());
    };
    let content = Raw::new(&serde_json::json!({}))
        .map_err(|err| err.to_string())?
        .cast_unchecked::<AnyToDeviceEventContent>();
    let mut devices = std::collections::BTreeMap::new();
    devices.insert(DeviceIdOrAllDevices::DeviceId(device.to_owned()), content);
    let mut messages = Messages::new();
    messages.insert(user.to_owned(), devices);
    let request = Request::new_raw(event_type(), TransactionId::new(), messages);
    client.send(request).await.map_err(|err| err.to_string())?;
    Ok(())
}
