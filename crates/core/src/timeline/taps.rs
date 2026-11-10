//! Internal taps (W3.20): every `m.room.message` and `m.room.redaction` that sync delivers,
//! published on `CoreCtx::taps` for core-internal consumers (W10 message logger, subscriptions).
//! Nothing here reaches the UI.
//!
//! The SDK calls event handlers after it has decrypted the timeline, so a tap carries the
//! clear event. Events that are still undecryptable are not tapped (they are `m.room.encrypted`
//! when sync delivers them); a key that arrives later is not tapped either.

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::RoomId as MatrixRoomId;
use matrix_sdk::ruma::events::room::message::{
    FormattedBody, MessageFormat, MessageType, OriginalSyncRoomMessageEvent, Relation,
};
use matrix_sdk::ruma::events::room::redaction::OriginalSyncRoomRedactionEvent;
use matrix_sdk::ruma::room_version_rules::RoomVersionRules;

use crate::api::{EventId, RoomId, UserId};
use crate::ctx::{CoreCtx, Tap};

/// Registers the tap handlers on `client`. Dropping the returned guards removes them.
/// Called by `CoreCtx::set_client`, which keeps the guards for as long as the client is set.
pub(crate) fn attach(client: &Client, ctx: &CoreCtx) -> Vec<EventHandlerDropGuard> {
    let message_ctx = ctx.clone();
    let message =
        client.add_event_handler(move |event: OriginalSyncRoomMessageEvent, room: Room| {
            let ctx = message_ctx.clone();
            async move {
                ctx.publish_tap(message_tap(room.room_id(), &event));
            }
        });
    let redaction_ctx = ctx.clone();
    let redaction =
        client.add_event_handler(move |event: OriginalSyncRoomRedactionEvent, room: Room| {
            let ctx = redaction_ctx.clone();
            async move {
                let rules = room.clone_info().room_version_rules_or_default();
                if let Some(tap) = redaction_tap(room.room_id(), &event, &rules) {
                    ctx.publish_tap(tap);
                }
            }
        });
    vec![
        client.event_handler_drop_guard(message),
        client.event_handler_drop_guard(redaction),
    ]
}

/// Maps a sync message to its tap. For an `m.replace` edit the body and HTML come from
/// `m.new_content`, and `replaces` names the original event; `event` stays the edit's id.
fn message_tap(room: &MatrixRoomId, event: &OriginalSyncRoomMessageEvent) -> Tap {
    let (msgtype, replaces) = match &event.content.relates_to {
        Some(Relation::Replacement(replacement)) => (
            &replacement.new_content.msgtype,
            Some(EventId::from(replacement.event_id.as_str())),
        ),
        _ => (&event.content.msgtype, None),
    };
    Tap::Message {
        room: RoomId::from(room.as_str()),
        event: EventId::from(event.event_id.as_str()),
        sender: UserId::from(event.sender.as_str()),
        body: msgtype.body().to_owned(),
        formatted_body: html_body(msgtype),
        replaces,
        timestamp_ms: u64::from(event.origin_server_ts.0),
    }
}

/// The HTML body of a message, when its format is `org.matrix.custom.html`.
fn html_body(msgtype: &MessageType) -> Option<String> {
    let formatted: Option<&FormattedBody> = match msgtype {
        MessageType::Text(m) => m.formatted.as_ref(),
        MessageType::Notice(m) => m.formatted.as_ref(),
        MessageType::Emote(m) => m.formatted.as_ref(),
        MessageType::Audio(m) => m.formatted_caption(),
        MessageType::File(m) => m.formatted_caption(),
        MessageType::Image(m) => m.formatted_caption(),
        MessageType::Video(m) => m.formatted_caption(),
        _ => None,
    };
    formatted
        .filter(|formatted| matches!(formatted.format, MessageFormat::Html))
        .map(|formatted| formatted.body.clone())
}

/// Maps a sync redaction to its tap, or `None` when the event names no redacted event.
/// The redacted id sits in `redacts` (room versions before 11) or in `content.redacts`
/// (version 11 and later); the rules pick the proper one and the other is the fallback.
fn redaction_tap(
    room: &MatrixRoomId,
    event: &OriginalSyncRoomRedactionEvent,
    rules: &RoomVersionRules,
) -> Option<Tap> {
    let redacts = if rules.redaction.content_field_redacts {
        event.content.redacts.as_ref().or(event.redacts.as_ref())
    } else {
        event.redacts.as_ref().or(event.content.redacts.as_ref())
    }?;
    Some(Tap::Redaction {
        room: RoomId::from(room.as_str()),
        redacts: EventId::from(redacts.as_str()),
        by: UserId::from(event.sender.as_str()),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::ruma::RoomVersionId;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast::{self, error::TryRecvError};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_util;

    const ROOM: &str = "!room:localhost";
    const ALICE: &str = "@alice:localhost";
    const BOB: &str = "@bob:localhost";
    const TS: u64 = 1_700_000_000_000;

    #[tokio::test]
    async fn message_in_sync_is_tapped() {
        let dir = tempfile::tempdir().unwrap();
        let (_ctx, server, client, mut taps) = setup(dir.path()).await;

        sync_timeline(
            &server,
            &client,
            vec![text_event("$msg:localhost", "hello")],
        )
        .await;

        assert_eq!(
            next_tap(&mut taps).await,
            Some(Tap::Message {
                room: RoomId::from(ROOM),
                event: EventId::from("$msg:localhost"),
                sender: UserId::from(ALICE),
                body: "hello".to_owned(),
                formatted_body: None,
                replaces: None,
                timestamp_ms: TS,
            })
        );
    }

    #[tokio::test]
    async fn edit_is_tapped_with_new_text_and_original_id() {
        let dir = tempfile::tempdir().unwrap();
        let (_ctx, server, client, mut taps) = setup(dir.path()).await;

        sync_timeline(
            &server,
            &client,
            vec![edit_event("$edit:localhost", "$msg:localhost", "fixed")],
        )
        .await;

        assert_eq!(
            next_tap(&mut taps).await,
            Some(Tap::Message {
                room: RoomId::from(ROOM),
                event: EventId::from("$edit:localhost"),
                sender: UserId::from(ALICE),
                body: "fixed".to_owned(),
                formatted_body: None,
                replaces: Some(EventId::from("$msg:localhost")),
                timestamp_ms: TS,
            })
        );
    }

    #[tokio::test]
    async fn html_message_carries_formatted_body() {
        let dir = tempfile::tempdir().unwrap();
        let (_ctx, server, client, mut taps) = setup(dir.path()).await;
        let content = json!({
            "msgtype": "m.text",
            "body": "hi",
            "format": "org.matrix.custom.html",
            "formatted_body": "<b>hi</b>",
        });

        sync_timeline(
            &server,
            &client,
            vec![message_event("$html:localhost", content)],
        )
        .await;

        let Some(Tap::Message {
            body,
            formatted_body,
            ..
        }) = next_tap(&mut taps).await
        else {
            panic!("expected a message tap");
        };
        assert_eq!(body, "hi");
        assert_eq!(formatted_body.as_deref(), Some("<b>hi</b>"));
    }

    #[tokio::test]
    async fn redaction_is_tapped_through_sync() {
        let dir = tempfile::tempdir().unwrap();
        let (_ctx, server, client, mut taps) = setup(dir.path()).await;
        let redaction = json!({
            "type": "m.room.redaction",
            "event_id": "$red:localhost",
            "sender": BOB,
            "origin_server_ts": TS,
            "redacts": "$msg:localhost",
            "content": {},
        });

        sync_timeline(&server, &client, vec![redaction]).await;

        assert_eq!(
            next_tap(&mut taps).await,
            Some(Tap::Redaction {
                room: RoomId::from(ROOM),
                redacts: EventId::from("$msg:localhost"),
                by: UserId::from(BOB),
            })
        );
    }

    #[tokio::test]
    async fn logout_detaches_handlers_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, server, client, mut taps) = setup(dir.path()).await;
        sync_timeline(&server, &client, vec![text_event("$before:localhost", "a")]).await;
        assert!(next_tap(&mut taps).await.is_some(), "handlers are attached");

        ctx.set_client(None);
        // The old client still syncs, but its handlers are gone: nothing is tapped.
        sync_timeline(&server, &client, vec![text_event("$after:localhost", "b")]).await;

        assert_eq!(taps.try_recv(), Err(TryRecvError::Empty));
    }

    #[tokio::test]
    async fn switching_clients_moves_the_handlers() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, server, client_a, mut taps) = setup(dir.path()).await;
        let client_b = server.client_builder().build().await;

        ctx.set_client(Some(client_b.clone()));
        sync_timeline(&server, &client_a, vec![text_event("$on_a:localhost", "a")]).await;
        assert_eq!(
            taps.try_recv(),
            Err(TryRecvError::Empty),
            "the old client is detached"
        );

        sync_timeline(&server, &client_b, vec![text_event("$on_b:localhost", "b")]).await;
        let Some(Tap::Message { event, .. }) = next_tap(&mut taps).await else {
            panic!("expected a message tap from the new client");
        };
        assert_eq!(event, EventId::from("$on_b:localhost"));
        assert_eq!(taps.try_recv(), Err(TryRecvError::Empty), "tapped once");
    }

    #[tokio::test]
    async fn same_client_set_twice_taps_once() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, server, client, mut taps) = setup(dir.path()).await;

        ctx.set_client(Some(client.clone()));
        sync_timeline(&server, &client, vec![text_event("$once:localhost", "a")]).await;

        assert!(
            next_tap(&mut taps).await.is_some(),
            "the handlers are attached"
        );
        assert_eq!(
            taps.try_recv(),
            Err(TryRecvError::Empty),
            "no duplicate tap"
        );
    }

    #[test]
    fn redaction_reads_the_field_of_its_room_version() {
        let rules_v11 = RoomVersionId::V11.rules().unwrap();
        let rules_v10 = RoomVersionId::V10.rules().unwrap();
        let in_content = redaction_event(None, Some("$in_content:localhost"));
        let at_top = redaction_event(Some("$at_top:localhost"), None);

        assert_eq!(
            redaction_tap(&room(), &in_content, &rules_v11),
            Some(redaction_of("$in_content:localhost"))
        );
        assert_eq!(
            redaction_tap(&room(), &at_top, &rules_v10),
            Some(redaction_of("$at_top:localhost"))
        );
        // The other field is the fallback when the proper one is missing.
        assert_eq!(
            redaction_tap(&room(), &at_top, &rules_v11),
            Some(redaction_of("$at_top:localhost"))
        );
        assert_eq!(
            redaction_tap(&room(), &in_content, &rules_v10),
            Some(redaction_of("$in_content:localhost"))
        );
    }

    async fn setup(dir: &Path) -> (CoreCtx, MatrixMockServer, Client, broadcast::Receiver<Tap>) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let ctx = CoreCtx::new(test_util::test_config(dir), broadcast::Sender::new(8));
        let taps = ctx.taps();
        ctx.set_client(Some(client.clone()));
        (ctx, server, client, taps)
    }

    /// Syncs `client` once, with `events` in the timeline of `ROOM`.
    async fn sync_timeline(server: &MatrixMockServer, client: &Client, events: Vec<Value>) {
        let body = json!({
            "next_batch": "s1",
            "rooms": {
                "join": {
                    ROOM: {
                        "state": { "events": [] },
                        "timeline": { "events": events, "limited": false, "prev_batch": "p0" },
                    }
                }
            }
        });
        let _scope = Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount_as_scoped(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
    }

    async fn next_tap(taps: &mut broadcast::Receiver<Tap>) -> Option<Tap> {
        tokio::time::timeout(Duration::from_secs(5), taps.recv())
            .await
            .ok()?
            .ok()
    }

    fn message_event(event_id: &str, content: Value) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": event_id,
            "sender": ALICE,
            "origin_server_ts": TS,
            "content": content,
        })
    }

    fn text_event(event_id: &str, body: &str) -> Value {
        message_event(event_id, json!({ "msgtype": "m.text", "body": body }))
    }

    /// An edit: the fallback body is `* text`, the real new content sits in `m.new_content`.
    fn edit_event(event_id: &str, original: &str, text: &str) -> Value {
        message_event(
            event_id,
            json!({
                "msgtype": "m.text",
                "body": format!("* {text}"),
                "m.new_content": { "msgtype": "m.text", "body": text },
                "m.relates_to": { "rel_type": "m.replace", "event_id": original },
            }),
        )
    }

    fn redaction_event(
        at_top: Option<&str>,
        in_content: Option<&str>,
    ) -> OriginalSyncRoomRedactionEvent {
        // Both keys are always written (null when absent): ruma wants them present.
        let event = json!({
            "type": "m.room.redaction",
            "event_id": "$red:localhost",
            "sender": BOB,
            "origin_server_ts": TS,
            "redacts": at_top,
            "content": { "redacts": in_content },
        });
        serde_json::from_value(event).unwrap()
    }

    fn redaction_of(redacted: &str) -> Tap {
        Tap::Redaction {
            room: RoomId::from(ROOM),
            redacts: EventId::from(redacted),
            by: UserId::from(BOB),
        }
    }

    fn room() -> matrix_sdk::ruma::OwnedRoomId {
        matrix_sdk::ruma::RoomId::parse(ROOM).unwrap()
    }
}
