//! The homeserver side of a scheduled message: an MSC4140 delayed event. The homeserver holds the
//! message and sends it when its delay runs out, so it goes out even when this device is closed.
//!
//! The delay is the `org.matrix.msc4140.delay` query parameter (what the call leave uses, see
//! `calls/delayed.rs`). The actions on a delayed event (send, cancel) are authenticated: ruma marks
//! them unauthenticated, so the token is forced.

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::FeatureFlag;
use matrix_sdk::ruma::api::client::delayed_events::{
    DelayParameters,
    delayed_message_event::unstable as create,
    get_delayed_event::unstable as get,
    update_delayed_event::{UpdateAction, unstable_v2 as act},
};
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{OwnedRoomId, OwnedTransactionId};

use super::error::ScheduledError;

/// The unstable feature that says the homeserver supports delayed events.
const MSC4140: &str = "org.matrix.msc4140";

/// Whether the homeserver advertises delayed events (`unstable_features`).
pub(super) async fn supported(client: &Client) -> Result<bool, ScheduledError> {
    let features = client.unstable_features().await?;
    Ok(features.contains(&FeatureFlag::from(MSC4140)))
}

/// Asks the homeserver to send `content` to `room` in `delay`: returns the delay ID.
pub(super) async fn create_delayed(
    client: &Client,
    room: OwnedRoomId,
    txn: OwnedTransactionId,
    delay: Duration,
    content: &RoomMessageEventContent,
) -> Result<String, ScheduledError> {
    let request = create::Request::new(
        room,
        txn,
        DelayParameters::Timeout { timeout: delay },
        content,
    )?;
    let response = client.send(request).await?;
    Ok(response.delay_id)
}

/// Acts on a delayed event: send it now, or cancel it.
pub(super) async fn update(
    client: &Client,
    delay_id: &str,
    action: UpdateAction,
) -> Result<(), ScheduledError> {
    let request = act::Request::new(delay_id.to_owned(), action);
    client
        .send(request)
        .with_request_config(RequestConfig::short_retry().force_auth())
        .await?;
    Ok(())
}

/// Reads a delayed event back: whether it was sent, failed, or still waits.
pub(super) async fn read(client: &Client, delay_id: &str) -> Result<get::Response, ScheduledError> {
    let request = get::Request::new(delay_id.to_owned());
    let response = client
        .send(request)
        .with_request_config(RequestConfig::short_retry().force_auth())
        .await?;
    Ok(response)
}
