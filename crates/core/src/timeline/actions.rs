//! Message actions: view source, forward, report (F15).

use matrix_sdk::RoomState;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

use crate::api::timeline::TimelineEvt;
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::registry::{self, Registry};

/// The message types a forward may carry. Anything else (reactions, membership, calls…)
/// is refused.
const FORWARDABLE: [&str; 3] = ["m.room.message", "m.sticker", "m.poll.start"];

/// What the open timeline knows of an event.
struct Known {
    /// The event as the server sent it (the decrypted one in an E2EE room). `None` for a
    /// local echo, and for a redacted event: the SDK drops its JSON.
    original: Option<Raw<AnySyncTimelineEvent>>,
    /// The latest edit of the event, when it was edited.
    latest_edit: Option<Raw<AnySyncTimelineEvent>>,
    /// The event was redacted.
    redacted: bool,
}

/// Handles `TimelineCmd::GetEventSource`: answers `EventSource`, with `None` when the event
/// is not in the open timeline or has no JSON yet.
pub(super) async fn event_source(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) {
    match source_of(reg, &room, &event).await {
        Ok(json) => ctx.emit(Event::Timeline(TimelineEvt::EventSource { request, json })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// Handles `TimelineCmd::Forward`: answers `Forwarded`, or an error when the copy is not sent.
pub(super) async fn forward(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    event: EventId,
    to: RoomId,
    ctx: &CoreCtx,
) {
    match forward_of(reg, ctx, &room, &event, &to).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Forwarded { request, to })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// Handles `TimelineCmd::Report`: answers `Reported`, or the error of the server.
pub(super) async fn report(
    request: RequestId,
    room: RoomId,
    event: EventId,
    reason: String,
    ctx: &CoreCtx,
) {
    match report_of(ctx, &room, &event, reason).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Reported { request })),
        Err(kind) => reject(ctx, request, kind),
    }
}

/// The pretty-printed original JSON of `event`, or `None` when it has none to show.
async fn source_of(
    reg: &Registry,
    room: &RoomId,
    event: &EventId,
) -> Result<Option<String>, ErrorKind> {
    let event = parse_event(event)?;
    let Some(Known {
        original: Some(original),
        ..
    }) = known_event(reg, room, &event).await?
    else {
        return Ok(None);
    };
    let value = json_value(&original)?;
    serde_json::to_string_pretty(&value)
        .map(Some)
        .map_err(|err| ErrorKind::Other(err.to_string()))
}

/// Sends the type and content of `event` to `to`. An event the timeline does not hold is
/// not found; `to` must be a room the user has joined.
async fn forward_of(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    event: &EventId,
    to: &RoomId,
) -> Result<(), ErrorKind> {
    let event = parse_event(event)?;
    let known = known_event(reg, room, &event)
        .await?
        .ok_or(ErrorKind::NotFound)?;
    let (event_type, content) = forwarded(&known)?;
    let target = known_room(ctx, to)?;
    if target.state() != RoomState::Joined {
        return Err(ErrorKind::Forbidden);
    }
    target
        .send_raw(event_type.as_str(), content)
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::Sdk(err).kind())
}

/// Reports `event` of `room` with `reason`.
async fn report_of(
    ctx: &CoreCtx,
    room: &RoomId,
    event: &EventId,
    reason: String,
) -> Result<(), ErrorKind> {
    let event = parse_event(event)?;
    let room = known_room(ctx, room)?;
    room.report_content(event, Some(reason))
        .await
        .map(|_| ())
        .map_err(|err| TimelineError::Sdk(err).kind())
}

/// What the open timeline of `room` knows of `event`, `None` when the timeline is not open
/// or the item is not there. Only an open timeline is read: it is never built here.
async fn known_event(
    reg: &Registry,
    room: &RoomId,
    event: &OwnedEventId,
) -> Result<Option<Known>, ErrorKind> {
    let Some(timeline) = reg.cached(room) else {
        return Ok(None);
    };
    Ok(timeline.item_by_event_id(event).await.map(|item| Known {
        original: item.original_json().cloned(),
        latest_edit: item.latest_edit_json().cloned(),
        redacted: item.content().is_redacted(),
    }))
}

/// The type and content to forward. Refused: undecryptable events (`Crypto`), state events,
/// redacted events, events without JSON, and types outside `FORWARDABLE`. An edited message
/// goes on with its latest text, and never with `m.relates_to`: a forward is a new message.
fn forwarded(known: &Known) -> Result<(String, Value), ErrorKind> {
    let refuse = || ErrorKind::Other("cannot forward this event".to_owned());
    let Some(original) = &known.original else {
        return Err(refuse());
    };
    if known.redacted {
        return Err(refuse());
    }
    let value = json_value(original)?;
    let event_type = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| ErrorKind::Other("event without type".to_owned()))?;
    if event_type == "m.room.encrypted" {
        return Err(ErrorKind::Crypto);
    }
    let refused = value.get("state_key").is_some()
        || value.pointer("/unsigned/redacted_because").is_some()
        || !FORWARDABLE.contains(&event_type);
    if refused {
        return Err(refuse());
    }
    let edited = match &known.latest_edit {
        Some(edit) => json_value(edit)?.pointer("/content/m.new_content").cloned(),
        None => None,
    };
    let content = edited
        .or_else(|| value.get("content").cloned())
        .ok_or_else(|| ErrorKind::Other("event without content".to_owned()))?;
    let Value::Object(mut content) = content else {
        return Err(ErrorKind::Other("event without content".to_owned()));
    };
    content.remove("m.relates_to");
    Ok((event_type.to_owned(), Value::Object(content)))
}

/// `raw` as a JSON value.
fn json_value(raw: &Raw<AnySyncTimelineEvent>) -> Result<Value, ErrorKind> {
    raw.deserialize_as()
        .map_err(|err| ErrorKind::Other(err.to_string()))
}

/// The SDK form of `id`, or the error to report for a malformed one.
fn parse_event(id: &EventId) -> Result<OwnedEventId, ErrorKind> {
    registry::parse_event(id).map_err(|failure| failure.kind())
}

/// The SDK room of `room`: `RoomNotFound` when the client does not know it.
fn known_room(ctx: &CoreCtx, room: &RoomId) -> Result<matrix_sdk::Room, ErrorKind> {
    let client = ctx
        .client()
        .ok_or_else(|| TimelineError::NotLoggedIn.kind())?;
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str())
        .map_err(|_| TimelineError::RoomNotFound.kind())?;
    client
        .get_room(&id)
        .ok_or_else(|| TimelineError::RoomNotFound.kind())
}

/// Answers a command that failed, with the kind the UI shows for it.
fn reject(ctx: &CoreCtx, request: RequestId, kind: ErrorKind) {
    tracing::warn!(?kind, "timeline action failed");
    ctx.error(Area::Timeline, Some(request), kind);
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{UserId as SdkUserId, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::Timeline;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::timeline::{EventItem, EventKey, TimelineContent, TimelineItemKind};
    use crate::test_util::{self, await_event};
    use crate::timeline::item;

    const ROOM: &str = "!room:localhost";
    const TARGET: &str = "!target:localhost";
    const SEND_PATH: &str = r"^/_matrix/client/v3/rooms/.*/send/m\.room\.message/.*$";
    const REPORT_PATH: &str = r"^/_matrix/client/v3/rooms/.*/report/.*$";

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A logged-in client that has joined `ROOM`.
    async fn logged_in_room() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        (server, client)
    }

    /// A core context holding `client`, with a temporary data directory.
    fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    /// Syncs `events` into `ROOM`. Each call answers with its own batch, once. Every batch
    /// has a new token: a sync that repeats the last one is taken for a replay.
    async fn sync_events(server: &MatrixMockServer, client: &Client, events: Value) {
        static BATCH: AtomicU64 = AtomicU64::new(10);
        let batch = BATCH.fetch_add(1, Ordering::Relaxed);
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": format!("s{batch}"),
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] }
                } } }
            })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    /// Syncs an invitation to `room`: the client knows the room, but has not joined it.
    async fn sync_invite(server: &MatrixMockServer, client: &Client, room: &str) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s3",
                "rooms": { "invite": { room: { "invite_state": { "events": [] } } } }
            })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    fn message(id: &str, sender: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// An edit of `target` whose new text is `body`.
    fn edit_of(id: &str, sender: &str, target: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_001_000u64,
            "content": {
                "msgtype": "m.text",
                "body": format!("* {body}"),
                "m.new_content": { "msgtype": "m.text", "body": body },
                "m.relates_to": { "rel_type": "m.replace", "event_id": target },
            },
        })
    }

    /// A message the client cannot decrypt: no session for it is known.
    fn undecryptable(id: &str, sender: &str) -> Value {
        json!({
            "type": "m.room.encrypted",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": {
                "algorithm": "m.megolm.v1.aes-sha2",
                "sender_key": "bm90LWEta2V5",
                "device_id": "DEVICE",
                "session_id": "bm90LWEtc2Vzc2lvbg",
                "ciphertext": "AwgAEnNvbWUtY2lwaGVydGV4dA",
            },
        })
    }

    /// The row of `key` in `timeline`, as the contract shows it.
    async fn find_event(timeline: &Timeline, own: &SdkUserId, key: &EventKey) -> Option<EventItem> {
        let rows = timeline.items().await;
        rows.iter()
            .find_map(|row| match item::to_vm(row, own).kind {
                TimelineItemKind::Event(event) if event.key == *key => Some(*event),
                _ => None,
            })
    }

    /// Follows the timeline until the row of `key` satisfies `ready`, within `TIMEOUT`.
    async fn wait_for_event(
        timeline: &Timeline,
        own: &SdkUserId,
        key: &EventKey,
        ready: impl Fn(&EventItem) -> bool,
    ) {
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if find_event(timeline, own, key)
                    .await
                    .is_some_and(|event| ready(&event))
                {
                    return;
                }
                if diffs.next().await.is_none() {
                    panic!("the timeline stopped");
                }
            }
        })
        .await
        .expect("the event reaches the expected state in time");
    }

    /// The text of a message row.
    fn body_of(event: &EventItem) -> Option<&str> {
        match &event.content {
            TimelineContent::Message(message) => Some(message.body.as_str()),
            _ => None,
        }
    }

    /// The JSON bodies the mock server received with `method` on a path containing `segment`.
    async fn bodies_sent(server: &MatrixMockServer, method: &str, segment: &str) -> Vec<Value> {
        server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|req| req.method == method && req.url.path().contains(segment))
            .map(|req| serde_json::from_slice(&req.body).expect("the body is JSON"))
            .collect()
    }

    /// Mounts the send endpoint of any room, answering with `$fwd:localhost`, and the
    /// encryption state of unencrypted rooms.
    async fn mock_send(server: &MatrixMockServer) {
        server.mock_room_state_encryption().plain().mount().await;
        Mock::given(method("PUT"))
            .and(path_regex(SEND_PATH))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$fwd:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
    }

    /// Waits for the answer to the command `request`: its success or its error.
    async fn answer_to(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Timeline(TimelineEvt::Forwarded { request: got, .. })
            | Event::Timeline(TimelineEvt::Reported { request: got })
            | Event::Timeline(TimelineEvt::EventSource { request: got, .. }) => *got == request,
            Event::Error {
                request: Some(got), ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    #[tokio::test]
    async fn event_source_returns_original_json() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "hello")]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        let request = RequestId::next();

        event_source(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            &ctx,
        )
        .await;

        let answer = answer_to(&mut rx, request).await;
        let Some(Event::Timeline(TimelineEvt::EventSource {
            json: Some(json), ..
        })) = answer
        else {
            panic!("no source was answered: {answer:?}");
        };
        assert!(json.contains('\n'), "the JSON is not pretty-printed");
        let value: Value = serde_json::from_str(&json).expect("the source is JSON");
        assert_eq!(value["event_id"], "$orig:localhost");
        assert_eq!(value["type"], "m.room.message");
        assert_eq!(value["content"]["body"], "hello");
    }

    #[tokio::test]
    async fn event_source_none_for_unknown_event() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        registry::current(&reg, &ctx, &room).await.unwrap();
        let request = RequestId::next();

        event_source(
            &reg,
            request,
            room.clone(),
            EventId::from("$unknown:localhost"),
            &ctx,
        )
        .await;

        let answer = answer_to(&mut rx, request).await;
        assert_eq!(
            answer,
            Some(Event::Timeline(TimelineEvt::EventSource {
                request,
                json: None,
            }))
        );
    }

    #[tokio::test]
    async fn forward_sends_type_and_content_without_relation() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        // A reply: its relation must not follow the forward.
        sync_events(
            &server,
            &client,
            json!([{
                "type": "m.room.message",
                "event_id": "$orig:localhost",
                "sender": own.as_str(),
                "origin_server_ts": 1_700_000_000_000u64,
                "content": {
                    "msgtype": "m.text",
                    "body": "to forward",
                    "m.relates_to": { "m.in_reply_to": { "event_id": "$other:localhost" } },
                },
            }]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        server
            .sync_joined_room(&client, room_id!("!target:localhost"))
            .await;
        mock_send(&server).await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Timeline(TimelineEvt::Forwarded {
                request,
                to: RoomId::from(TARGET),
            }))
        );
        let sent = bodies_sent(&server, "PUT", "/send/m.room.message/").await;
        assert_eq!(sent.len(), 1, "the copy was not sent once: {sent:?}");
        assert_eq!(sent[0]["msgtype"], "m.text");
        assert_eq!(sent[0]["body"], "to forward");
        assert!(
            sent[0].get("m.relates_to").is_none(),
            "the forward kept the relation: {}",
            sent[0]
        );
    }

    #[tokio::test]
    async fn forward_of_edited_message_sends_new_content() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "first")]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        sync_events(
            &server,
            &client,
            json!([edit_of(
                "$edit:localhost",
                own.as_str(),
                "$orig:localhost",
                "second"
            )]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |event| {
            body_of(event) == Some("second")
        })
        .await;
        server
            .sync_joined_room(&client, room_id!("!target:localhost"))
            .await;
        mock_send(&server).await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert!(
            matches!(
                answer_to(&mut rx, request).await,
                Some(Event::Timeline(TimelineEvt::Forwarded { .. }))
            ),
            "the edited message was not forwarded"
        );
        let sent = bodies_sent(&server, "PUT", "/send/m.room.message/").await;
        assert_eq!(sent.len(), 1, "the copy was not sent once: {sent:?}");
        assert_eq!(sent[0]["msgtype"], "m.text");
        assert_eq!(sent[0]["body"], "second");
        assert!(sent[0].get("m.relates_to").is_none(), "{}", sent[0]);
    }

    #[tokio::test]
    async fn forward_unknown_event_errors() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        registry::current(&reg, &ctx, &room).await.unwrap();
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$unknown:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn forward_to_unjoined_room_is_forbidden() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "hello")]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        // The client knows the target, but only as an invitation.
        sync_invite(&server, &client, TARGET).await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            })
        );
        assert!(bodies_sent(&server, "PUT", "/send/").await.is_empty());
    }

    #[tokio::test]
    async fn forward_to_unknown_room_is_not_found() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "hello")]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            RoomId::from("!nowhere:localhost"),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn forward_of_undecryptable_event_is_crypto_error() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$utd:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([undecryptable("$utd:localhost", own.as_str())]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        server
            .sync_joined_room(&client, room_id!("!target:localhost"))
            .await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$utd:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Crypto,
            })
        );
        assert!(bodies_sent(&server, "PUT", "/send/").await.is_empty());
    }

    #[tokio::test]
    async fn forward_of_state_event_is_refused() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$topic:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([{
                "type": "m.room.topic",
                "event_id": "$topic:localhost",
                "sender": own.as_str(),
                "origin_server_ts": 1_700_000_000_000u64,
                "state_key": "",
                "content": { "topic": "new topic" },
            }]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        server
            .sync_joined_room(&client, room_id!("!target:localhost"))
            .await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$topic:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Other("cannot forward this event".to_owned()),
            })
        );
        assert!(bodies_sent(&server, "PUT", "/send/").await.is_empty());
    }

    #[tokio::test]
    async fn forward_of_redacted_event_is_refused() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "gone soon")]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |_| true).await;
        sync_events(
            &server,
            &client,
            json!([{
                "type": "m.room.redaction",
                "event_id": "$redaction:localhost",
                "sender": own.as_str(),
                "origin_server_ts": 1_700_000_002_000u64,
                "redacts": "$orig:localhost",
                "content": {},
            }]),
        )
        .await;
        wait_for_event(&timeline, &own, &key, |event| {
            matches!(event.content, TimelineContent::Redacted)
        })
        .await;
        server
            .sync_joined_room(&client, room_id!("!target:localhost"))
            .await;
        let request = RequestId::next();

        forward(
            &reg,
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            RoomId::from(TARGET),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Other("cannot forward this event".to_owned()),
            })
        );
        assert!(bodies_sent(&server, "PUT", "/send/").await.is_empty());
    }

    #[tokio::test]
    async fn report_posts_reason_when_joined() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let room = RoomId::from(ROOM);
        Mock::given(method("POST"))
            .and(path_regex(REPORT_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        report(
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            "spam".to_owned(),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_to(&mut rx, request).await,
            Some(Event::Timeline(TimelineEvt::Reported { request }))
        );
        let sent = bodies_sent(&server, "POST", "/report/").await;
        assert_eq!(sent.len(), 1, "the report was not posted once: {sent:?}");
        assert_eq!(sent[0]["reason"], "spam");
    }

    #[tokio::test]
    async fn report_fails_when_server_errors() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let room = RoomId::from(ROOM);
        Mock::given(method("POST"))
            .and(path_regex(REPORT_PATH))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({
                "errcode": "M_UNKNOWN",
                "error": "boom",
            })))
            .mount(server.server())
            .await;
        let request = RequestId::next();

        report(
            request,
            room.clone(),
            EventId::from("$orig:localhost"),
            "spam".to_owned(),
            &ctx,
        )
        .await;

        let answer = answer_to(&mut rx, request).await;
        let Some(Event::Error {
            request: Some(got),
            kind,
            ..
        }) = answer
        else {
            panic!("the report did not fail: {answer:?}");
        };
        assert_eq!(got, request);
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }
}
