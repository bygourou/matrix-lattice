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
        None,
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
        None,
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
            decrypted: None,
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
        None,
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
        None,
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
        None,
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
        None,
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
        None,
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
        None,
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
        None,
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
        None,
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

const THREAD_ROOT: &str = "$root:localhost";
const THREAD_REPLY: &str = "$reply:localhost";

/// A reply to the thread of `THREAD_ROOT`, sent by `sender`.
fn thread_reply(sender: &str) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": THREAD_REPLY,
        "sender": sender,
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {
            "msgtype": "m.text",
            "body": "in the thread",
            "m.relates_to": {
                "rel_type": "m.thread",
                "event_id": THREAD_ROOT,
                "is_falling_back": true,
                "m.in_reply_to": { "event_id": THREAD_ROOT },
            },
        },
    })
}

/// Serves the root of the thread and its reply, for any room (what `registry::thread`
/// fetches).
async fn mount_thread(server: &MatrixMockServer, sender: &str) {
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "m.room.message",
            "event_id": THREAD_ROOT,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": "root" },
        })))
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [thread_reply(sender)],
            "prev_batch": null,
        })))
        .mount(server.server())
        .await;
}

#[tokio::test]
async fn source_of_thread_reply_reads_thread_timeline() {
    let (server, client) = logged_in_room().await;
    let own = client.user_id().unwrap().to_owned();
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread(&server, own.as_str()).await;
    registry::paginate_thread(
        &reg,
        RequestId::next(),
        room.clone(),
        EventId::from(THREAD_ROOT),
        20,
        &ctx,
    )
    .await;
    let thread = registry::thread(&reg, &ctx, &room, &EventId::from(THREAD_ROOT))
        .await
        .unwrap();
    wait_for_event(
        &thread,
        &own,
        &EventKey::Remote(EventId::from(THREAD_REPLY)),
        |_| true,
    )
    .await;
    let request = RequestId::next();

    event_source(
        &reg,
        request,
        room.clone(),
        Some(EventId::from(THREAD_ROOT)),
        EventId::from(THREAD_REPLY),
        &ctx,
    )
    .await;

    let answer = answer_to(&mut rx, request).await;
    let Some(Event::Timeline(TimelineEvt::EventSource {
        json: Some(json), ..
    })) = answer
    else {
        panic!("the thread reply has no source: {answer:?}");
    };
    let value: Value = serde_json::from_str(&json).expect("the source is JSON");
    assert_eq!(value["event_id"], THREAD_REPLY);
    assert_eq!(value["content"]["body"], "in the thread");
}

#[tokio::test]
async fn forward_thread_reply_sends_copy() {
    let (server, client) = logged_in_room().await;
    let own = client.user_id().unwrap().to_owned();
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread(&server, own.as_str()).await;
    registry::paginate_thread(
        &reg,
        RequestId::next(),
        room.clone(),
        EventId::from(THREAD_ROOT),
        20,
        &ctx,
    )
    .await;
    let thread = registry::thread(&reg, &ctx, &room, &EventId::from(THREAD_ROOT))
        .await
        .unwrap();
    wait_for_event(
        &thread,
        &own,
        &EventKey::Remote(EventId::from(THREAD_REPLY)),
        |_| true,
    )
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
        Some(EventId::from(THREAD_ROOT)),
        EventId::from(THREAD_REPLY),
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
    assert_eq!(sent[0]["body"], "in the thread");
    assert!(sent[0].get("m.relates_to").is_none(), "{}", sent[0]);
}

/// The JSON pair of an encrypted event: the stored one and the decrypted one. A decrypted
/// item needs a megolm session, which the mocks do not build; the pair is tested here.
#[test]
fn source_of_encrypted_event_has_both() {
    assert_eq!(
        sources(true, "decrypted".to_owned(), Some("stored".to_owned())),
        Sources {
            original: Some("stored".to_owned()),
            decrypted: Some("decrypted".to_owned()),
        }
    );
    assert_eq!(
        sources(true, "decrypted".to_owned(), None),
        Sources {
            original: None,
            decrypted: Some("decrypted".to_owned()),
        }
    );
    assert_eq!(
        sources(false, "plain".to_owned(), None),
        Sources {
            original: Some("plain".to_owned()),
            decrypted: None,
        }
    );
}
