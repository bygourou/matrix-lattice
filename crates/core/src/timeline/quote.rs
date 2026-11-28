//! Quote cards (message link previews): the text message a matrix link points to, read for the
//! card under the linking message. Only joined rooms are read; the event is read from the client
//! cache or the server, and decrypted when the account can.

use matrix_sdk::ruma::{
    EventId as SdkEventId, RoomAliasId, RoomId as SdkRoomId, UserId as SdkUserId,
};
use matrix_sdk::{Client, Room, RoomState};
use serde_json::Value;

use crate::api::timeline::{QuotePreview, TimelineEvt};
use crate::api::{Area, Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::TimelineError;

/// Characters of the body a quote card keeps; the card cuts the text further when it is drawn.
const EXCERPT_CHARS: usize = 280;

const ENCRYPTED_TYPE: &str = "m.room.encrypted";
const MESSAGE_TYPE: &str = "m.room.message";
const REPLACE_REL: &str = "m.replace";
const TEXT_MSGTYPES: [&str; 3] = ["m.text", "m.notice", "m.emote"];

/// Answers `TimelineEvt::Quote`: the text message `event` of the joined room `room` (an id or a
/// published alias). `into_encrypted` tells whether the card shows in an encrypted room. Any
/// other case answers an `Event::Error` for the request.
pub(super) async fn fetch(
    request: RequestId,
    room: String,
    event: EventId,
    into_encrypted: bool,
    ctx: &CoreCtx,
) {
    match read(&room, &event, into_encrypted, ctx).await {
        Ok(preview) => ctx.emit(Event::Timeline(TimelineEvt::Quote { request, preview })),
        Err(err) => {
            // Fixed text only: the room and event ids are not logged.
            tracing::warn!("quote lookup failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

/// The quote of the event: the room must be joined, the event must be a text message in clear,
/// its sender must not be ignored, and an encrypted room is only read into an encrypted one.
async fn read(
    room: &str,
    event: &EventId,
    into_encrypted: bool,
    ctx: &CoreCtx,
) -> Result<QuotePreview, TimelineError> {
    let client = ctx.client().ok_or(TimelineError::NotLoggedIn)?;
    let sdk_room = find_room(&client, room)?;
    if sdk_room.state() != RoomState::Joined {
        return Err(TimelineError::NotJoined);
    }
    if sdk_room.encryption_state().is_encrypted() && !into_encrypted {
        return Err(TimelineError::EncryptedRoom);
    }
    let event_id = SdkEventId::parse(event.as_str()).map_err(|_| TimelineError::InvalidEventId)?;
    let loaded = sdk_room.load_or_fetch_event(&event_id, None).await?;
    let value: Value =
        serde_json::from_str(loaded.raw().json().get()).map_err(|_| TimelineError::NoText)?;
    let text = message_text(&value)?;

    let sender_id = SdkUserId::parse(&text.sender).map_err(|_| TimelineError::NoText)?;
    if client.is_user_ignored(&sender_id).await {
        return Err(TimelineError::Ignored);
    }
    let member = sdk_room.get_member_no_sync(&sender_id).await.ok().flatten();
    let sender_name = member
        .as_ref()
        .and_then(|member| member.display_name())
        .map_or_else(|| text.sender.clone(), |name| name.to_owned());
    let room_id = sdk_room.room_id().as_str().to_owned();
    let room_name = sdk_room.cached_display_name().map_or_else(
        || room_id.clone(),
        |name| crate::rooms::name::name_text(&name),
    );

    Ok(QuotePreview {
        room: RoomId::from(room_id),
        room_name,
        sender: UserId::from(text.sender),
        sender_name,
        body: text.body.chars().take(EXCERPT_CHARS).collect(),
        event: event.clone(),
    })
}

/// The joined-or-known room named by an id (`!room:server`) or by a published alias
/// (`#alias:server`). An alias is looked up in the rooms the client knows, by canonical and
/// alternative aliases.
fn find_room(client: &Client, room: &str) -> Result<Room, TimelineError> {
    if room.starts_with('#') {
        RoomAliasId::parse(room).map_err(|_| TimelineError::RoomNotFound)?;
        return client
            .joined_rooms()
            .into_iter()
            .find(|candidate| {
                candidate
                    .canonical_alias()
                    .is_some_and(|alias| alias.as_str() == room)
                    || candidate
                        .alt_aliases()
                        .iter()
                        .any(|listed| listed.as_str() == room)
            })
            .ok_or(TimelineError::RoomNotFound);
    }
    let id = SdkRoomId::parse(room).map_err(|_| TimelineError::RoomNotFound)?;
    client.get_room(&id).ok_or(TimelineError::RoomNotFound)
}

/// The parts of a message event that a quote keeps.
#[derive(Debug, PartialEq)]
struct MessageText {
    /// The sender's user ID.
    sender: String,
    /// The `content.body`.
    body: String,
}

/// The text of a message event. Fails with `Encrypted` when the event is still encrypted, and
/// with `NoText` when it is not a plain text message: an edit, another msgtype, or a redacted
/// event (its content is gone).
fn message_text(value: &Value) -> Result<MessageText, TimelineError> {
    let event_type = value.get("type").and_then(Value::as_str);
    if event_type == Some(ENCRYPTED_TYPE) {
        return Err(TimelineError::Encrypted);
    }
    if event_type != Some(MESSAGE_TYPE) {
        return Err(TimelineError::NoText);
    }
    let content = value.get("content").ok_or(TimelineError::NoText)?;
    if content
        .pointer("/m.relates_to/rel_type")
        .and_then(Value::as_str)
        == Some(REPLACE_REL)
    {
        return Err(TimelineError::NoText);
    }
    let msgtype = content.get("msgtype").and_then(Value::as_str);
    if !msgtype.is_some_and(|msgtype| TEXT_MSGTYPES.contains(&msgtype)) {
        return Err(TimelineError::NoText);
    }
    let body = content
        .get("body")
        .and_then(Value::as_str)
        .ok_or(TimelineError::NoText)?;
    let sender = value
        .get("sender")
        .and_then(Value::as_str)
        .ok_or(TimelineError::NoText)?;
    Ok(MessageText {
        sender: sender.to_owned(),
        body: body.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    const ROOM: &str = "!room:localhost";
    const INVITED: &str = "!invited:localhost";
    const EVENT: &str = "$quoted:localhost";
    const SENDER: &str = "@alice:localhost";

    /// A mock server, a logged-in client synced with `ROOM` (joined, with `state`) and `INVITED`
    /// (invited), and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness(state: Vec<Value>) -> Harness {
        harness_with(state, vec![]).await
    }

    /// The same, with the global account data `account` (the ignore list, for one).
    async fn harness_with(state: Vec<Value>, account: Vec<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "account_data": { "events": account },
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": state },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                        }
                    },
                    "invite": {
                        INVITED: { "invite_state": { "events": [] } }
                    }
                },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// Mounts the event endpoint of the server with `event`.
    async fn mount_event(server: &MatrixMockServer, event: Value) {
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/rooms/.*/event/.*"))
            .respond_with(ResponseTemplate::new(200).set_body_json(event))
            .mount(server.server())
            .await;
    }

    /// A text message event of `ROOM` with `content`.
    fn message(content: Value) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": EVENT,
            "room_id": ROOM,
            "sender": SENDER,
            "origin_server_ts": 1_700_000_000_000_u64,
            "content": content,
        })
    }

    /// Runs `fetch` for `room` and `EVENT` and returns the answer to its request: a `Quote`
    /// event, or an error for it. None on timeout.
    async fn answer_of(h: &mut Harness, room: &str) -> (RequestId, Option<Event>) {
        answer_into(h, room, false).await
    }

    /// As `answer_of`, for a card shown in an encrypted room when `into_encrypted`.
    async fn answer_into(
        h: &mut Harness,
        room: &str,
        into_encrypted: bool,
    ) -> (RequestId, Option<Event>) {
        let request = RequestId::next();
        fetch(
            request,
            room.to_owned(),
            EventId::from(EVENT),
            into_encrypted,
            &h.ctx,
        )
        .await;
        let got = await_event(&mut h.rx, TIMEOUT, move |evt| match evt {
            Event::Timeline(TimelineEvt::Quote { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Timeline,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await;
        (request, got)
    }

    /// The error kind of an answer that must be an error for `request`.
    fn error_kind(got: Option<Event>, request: RequestId) -> ErrorKind {
        let Some(Event::Error {
            area,
            request: got_request,
            kind,
        }) = got
        else {
            panic!("not an error: {got:?}");
        };
        assert_eq!(area, Area::Timeline);
        assert_eq!(got_request, Some(request));
        kind
    }

    #[tokio::test]
    async fn fetch_quote_returns_text_event() {
        let mut h = harness(vec![]).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "hello there" })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM).await;

        let Some(Event::Timeline(TimelineEvt::Quote {
            request: got_request,
            preview,
        })) = got
        else {
            panic!("not a quote: {got:?}");
        };
        assert_eq!(got_request, request);
        assert_eq!(preview.room, RoomId::from(ROOM));
        assert_eq!(preview.sender, UserId::from(SENDER));
        assert_eq!(preview.sender_name, SENDER);
        assert_eq!(preview.body, "hello there");
        assert_eq!(preview.event, EventId::from(EVENT));
    }

    #[tokio::test]
    async fn fetch_quote_excerpt_is_cut() {
        let mut h = harness(vec![]).await;
        let long = "a".repeat(EXCERPT_CHARS + 50);
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": long })),
        )
        .await;

        let (_, got) = answer_of(&mut h, ROOM).await;

        let Some(Event::Timeline(TimelineEvt::Quote { preview, .. })) = got else {
            panic!("not a quote: {got:?}");
        };
        assert_eq!(preview.body.chars().count(), EXCERPT_CHARS);
    }

    #[tokio::test]
    async fn fetch_quote_not_joined_is_not_found() {
        let mut h = harness(vec![]).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "hi" })),
        )
        .await;

        let (request, got) = answer_of(&mut h, INVITED).await;

        assert_eq!(error_kind(got, request), ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn fetch_quote_encrypted_event_is_unavailable() {
        let mut h = harness(vec![]).await;
        mount_event(
            &h.server,
            json!({
                "type": "m.room.encrypted",
                "event_id": EVENT,
                "room_id": ROOM,
                "sender": SENDER,
                "origin_server_ts": 1_700_000_000_000_u64,
                "content": {
                    "algorithm": "m.megolm.v1.aes-sha2",
                    "sender_key": "senderkey",
                    "session_id": "session",
                    "device_id": "DEVICE",
                    "ciphertext": "AwgAEnNvbWVjaXBoZXJ0ZXh0",
                },
            }),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM).await;

        assert_eq!(error_kind(got, request), ErrorKind::Crypto);
    }

    #[tokio::test]
    async fn fetch_quote_resolves_alias_of_joined_room() {
        let state = vec![json!({
            "type": "m.room.canonical_alias",
            "state_key": "",
            "event_id": "$alias:localhost",
            "sender": SENDER,
            "origin_server_ts": 1_700_000_000_000_u64,
            "content": { "alias": "#alias:localhost" },
        })];
        let mut h = harness(state).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "via alias" })),
        )
        .await;

        let (_, got) = answer_of(&mut h, "#alias:localhost").await;

        let Some(Event::Timeline(TimelineEvt::Quote { preview, .. })) = got else {
            panic!("not a quote: {got:?}");
        };
        assert_eq!(preview.room, RoomId::from(ROOM));
        assert_eq!(preview.body, "via alias");
    }

    #[tokio::test]
    async fn fetch_quote_redacted_is_unavailable() {
        let mut h = harness(vec![]).await;
        mount_event(
            &h.server,
            json!({
                "type": "m.room.message",
                "event_id": EVENT,
                "room_id": ROOM,
                "sender": SENDER,
                "origin_server_ts": 1_700_000_000_000_u64,
                "content": {},
                "unsigned": {
                    "redacted_because": {
                        "type": "m.room.redaction",
                        "event_id": "$redaction:localhost",
                        "sender": SENDER,
                        "origin_server_ts": 1_700_000_000_001_u64,
                        "content": {},
                        "redacts": EVENT,
                    }
                },
            }),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM).await;

        assert_eq!(
            error_kind(got, request),
            ErrorKind::Other(TimelineError::NoText.to_string())
        );
    }

    /// The state event that makes `ROOM` encrypted.
    fn encryption_state() -> Value {
        json!({
            "type": "m.room.encryption",
            "state_key": "",
            "event_id": "$encryption:localhost",
            "sender": SENDER,
            "origin_server_ts": 1_700_000_000_000_u64,
            "content": { "algorithm": "m.megolm.v1.aes-sha2" },
        })
    }

    #[tokio::test]
    async fn quote_from_an_encrypted_room_needs_an_encrypted_card_room() {
        let mut h = harness(vec![encryption_state()]).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "secret" })),
        )
        .await;

        let (request, got) = answer_into(&mut h, ROOM, false).await;
        assert_eq!(error_kind(got, request), ErrorKind::Forbidden);

        let (_, got) = answer_into(&mut h, ROOM, true).await;
        let Some(Event::Timeline(TimelineEvt::Quote { preview, .. })) = got else {
            panic!("not a quote: {got:?}");
        };
        assert_eq!(preview.body, "secret");
    }

    #[tokio::test]
    async fn quote_from_a_plain_room_shows_in_an_encrypted_card_room() {
        let mut h = harness(vec![]).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "open" })),
        )
        .await;

        let (_, got) = answer_into(&mut h, ROOM, true).await;

        assert!(
            matches!(got, Some(Event::Timeline(TimelineEvt::Quote { .. }))),
            "{got:?}"
        );
    }

    #[tokio::test]
    async fn quote_of_an_ignored_sender_is_not_found() {
        let ignored = json!({
            "type": "m.ignored_user_list",
            "content": { "ignored_users": { SENDER: {} } },
        });
        let mut h = harness_with(vec![], vec![ignored]).await;
        mount_event(
            &h.server,
            message(json!({ "msgtype": "m.text", "body": "hidden" })),
        )
        .await;

        let (request, got) = answer_of(&mut h, ROOM).await;

        assert_eq!(error_kind(got, request), ErrorKind::NotFound);
    }

    #[test]
    fn message_text_refuses_edits_and_other_msgtypes() {
        let edit = json!({
            "type": "m.room.message",
            "sender": SENDER,
            "content": {
                "msgtype": "m.text",
                "body": "* new",
                "m.relates_to": { "rel_type": "m.replace", "event_id": EVENT },
            },
        });
        let image = json!({
            "type": "m.room.message",
            "sender": SENDER,
            "content": { "msgtype": "m.image", "body": "cat.png" },
        });
        assert!(matches!(message_text(&edit), Err(TimelineError::NoText)));
        assert!(matches!(message_text(&image), Err(TimelineError::NoText)));
    }

    #[test]
    fn message_text_keeps_text_notice_and_emote() {
        for msgtype in ["m.notice", "m.emote"] {
            let value = json!({
                "type": "m.room.message",
                "sender": SENDER,
                "content": { "msgtype": msgtype, "body": "waves" },
            });
            assert_eq!(
                message_text(&value).ok(),
                Some(MessageText {
                    sender: SENDER.to_owned(),
                    body: "waves".to_owned(),
                }),
                "{msgtype}"
            );
        }
    }
}
