//! Delayed events (MSC4140): the leave that the homeserver sends for a device that went away
//! without leaving, so the membership does not outlive the device.
//!
//! The delay is a query parameter of the state event endpoint (the form Synapse 1.164 accepts,
//! measured: `?org.matrix.msc4140.delay=20000`, body `{}`). The actions on the scheduled event
//! are authenticated: Synapse answers 401 without the access token, though ruma marks the
//! endpoint as not needing one, so the request is sent with the token forced.

use std::fmt;
use std::time::Duration;

use matrix_sdk::HttpError;
use matrix_sdk::Room;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::delayed_events::{
    DelayParameters, delayed_state_event::unstable as create, update_delayed_event::UpdateAction,
    update_delayed_event::unstable_v2 as act,
};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::serde::Raw;
use serde_json::json;
use tracing::debug;

use super::CallsError;
use super::membership::MEMBER_EVENT_TYPE;

/// How long the homeserver waits before it sends the leave: the keep-alive restarts the wait.
pub(crate) const LEAVE_DELAY_MS: u64 = 20_000;
/// The longest a restart may take: less than the 5 s keep-alive period.
const RESTART_TIMEOUT: Duration = Duration::from_secs(4);

/// The actions on a scheduled delayed event: restart its wait, or send it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DelayedAction {
    /// Restarts the delay: the keep-alive heartbeat.
    Restart,
    /// Sends the event now.
    Send,
}

impl DelayedAction {
    fn update(self) -> UpdateAction {
        match self {
            Self::Restart => UpdateAction::Restart,
            Self::Send => UpdateAction::Send,
        }
    }
}

impl fmt::Display for DelayedAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Restart => "restart",
            Self::Send => "send",
        })
    }
}

/// Schedules the leave of `state_key` in `room` for [`LEAVE_DELAY_MS`] from now.
///
/// Returns the delay ID, or `None` when the homeserver does not support delayed events, so the
/// caller goes on without a delayed leave.
pub(crate) async fn send_delayed_leave(
    room: &Room,
    state_key: &str,
) -> Result<Option<String>, CallsError> {
    let body = Raw::from_json(serde_json::value::to_raw_value(&json!({}))?);
    let request = create::Request::new_raw(
        room.room_id().to_owned(),
        state_key.to_owned(),
        StateEventType::from(MEMBER_EVENT_TYPE),
        DelayParameters::Timeout {
            timeout: Duration::from_millis(LEAVE_DELAY_MS),
        },
        body,
    );
    match room.client().send(request).await {
        Ok(response) => Ok(Some(response.delay_id)),
        Err(err) if unsupported(&err) => {
            debug!("delayed events are not supported by the homeserver: {err}");
            Ok(None)
        }
        Err(err) => Err(err.into()),
    }
}

/// Acts on a scheduled delayed event: restarts its wait, sends it now, or cancels it.
pub(crate) async fn update_delayed(
    room: &Room,
    delay_id: &str,
    action: DelayedAction,
) -> Result<(), CallsError> {
    let request = act::Request::new(delay_id.to_owned(), action.update());
    // Ruma marks these endpoints unauthenticated, Synapse answers 401 without the token. A restart
    // must fail fast (the keep-alive retries at its next tick, well before the delay runs out),
    // while sending the leave may retry a little.
    let config = match action {
        DelayedAction::Restart => RequestConfig::new()
            .disable_retry()
            .timeout(RESTART_TIMEOUT),
        _ => RequestConfig::short_retry(),
    };
    room.client()
        .send(request)
        .with_request_config(config.force_auth())
        .await?;
    Ok(())
}

/// Whether a failure says the homeserver has no delayed events: the endpoint is missing (404), or
/// the server does not know the request (400 `M_UNRECOGNIZED`).
fn unsupported(err: &HttpError) -> bool {
    let Some(api) = err.as_client_api_error() else {
        return false;
    };
    match api.status_code.as_u16() {
        404 => true,
        400 => matches!(err.client_api_error_kind(), Some(ErrorKind::Unrecognized)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{body_json, header_exists, method, path, path_regex, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::calls::test_support::joined_room_with_state;

    const ALICE_KEY: &str = "_@alice:localhost_PHONE_m.call";

    /// Mounts the create endpoint: answers `response`, and expects `times` calls.
    async fn mount_create(server: &MatrixMockServer, response: ResponseTemplate, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/[^/]+/state/org\.matrix\.msc3401\.call\.member/",
            ))
            .and(query_param("org.matrix.msc4140.delay", "20000"))
            .and(header_exists("authorization"))
            .and(body_json(json!({})))
            .respond_with(response)
            .expect(times)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn create_sends_authenticated_request_with_leave_body() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_create(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({"delay_id": "syd_1"})),
            1,
        )
        .await;

        let delay_id = send_delayed_leave(&room, ALICE_KEY).await.unwrap();

        assert_eq!(delay_id.as_deref(), Some("syd_1"));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn create_on_missing_endpoint_returns_no_delay_id() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_create(
            &server,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "unrecognised request",
            })),
            1,
        )
        .await;

        let delay_id = send_delayed_leave(&room, ALICE_KEY).await.unwrap();

        assert_eq!(delay_id, None);
        server.server().verify().await;
    }

    #[tokio::test]
    async fn create_on_unrecognized_request_returns_no_delay_id() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        mount_create(
            &server,
            ResponseTemplate::new(400).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "unknown parameter",
            })),
            1,
        )
        .await;

        let delay_id = send_delayed_leave(&room, ALICE_KEY).await.unwrap();

        assert_eq!(delay_id, None);
        server.server().verify().await;
    }

    #[tokio::test]
    async fn update_delayed_posts_each_action_authenticated() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        for action in [DelayedAction::Restart, DelayedAction::Send] {
            Mock::given(method("POST"))
                .and(path(format!(
                    "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/syd_1/{action}"
                )))
                .and(header_exists("authorization"))
                .and(body_json(json!({})))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .expect(1)
                .mount(server.server())
                .await;
        }

        for action in [DelayedAction::Restart, DelayedAction::Send] {
            update_delayed(&room, "syd_1", action).await.unwrap();
        }

        server.server().verify().await;
    }

    #[tokio::test]
    async fn update_delayed_failure_is_an_error() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        Mock::given(method("POST"))
            .and(path_regex(r"/delayed_events/syd_1/restart$"))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({
                "errcode": "M_UNKNOWN",
                "error": "failed",
            })))
            .mount(server.server())
            .await;

        let result = update_delayed(&room, "syd_1", DelayedAction::Restart).await;

        assert!(result.is_err());
    }

    #[test]
    fn delayed_action_displays_its_path_segment() {
        assert_eq!(DelayedAction::Restart.to_string(), "restart");
        assert_eq!(DelayedAction::Send.to_string(), "send");
        assert_eq!(LEAVE_DELAY_MS, Duration::from_secs(20).as_millis() as u64);
    }
}
