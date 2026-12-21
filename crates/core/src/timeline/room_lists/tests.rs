use std::time::Duration;

use matrix_sdk::config::SyncSettings;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{
    method, path_regex, query_param, query_param_contains, query_param_is_missing,
};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::ErrorKind;
use crate::test_util::{self, await_event};

const TIMEOUT: Duration = Duration::from_secs(5);
const ROOM: &str = "!room:localhost";

/// A mock server, a logged-in client synced with `ROOM`, and a core context on it.
struct Harness {
    server: MatrixMockServer,
    ctx: CoreCtx,
    rx: broadcast::Receiver<Event>,
    _dir: tempfile::TempDir,
}

async fn harness() -> Harness {
    harness_with_state(Vec::new()).await
}

/// A harness whose room is encrypted: its `m.room.encryption` state event is synced.
async fn encrypted_harness() -> Harness {
    harness_with_state(vec![json!({
        "type": "m.room.encryption",
        "state_key": "",
        "sender": "@alice:localhost",
        "event_id": "$enc:localhost",
        "origin_server_ts": 1,
        "content": { "algorithm": "m.megolm.v1.aes-sha2" },
    })])
    .await
}

/// A harness whose room has the state events `state`, as synced.
async fn harness_with_state(state: Vec<Value>) -> Harness {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/sync$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": "s1",
            "rooms": {
                "join": {
                    ROOM: {
                        "state": { "events": state },
                        "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                    }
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

/// A raw timeline event from its JSON, as the SDK hands it over.
fn raw(event: Value) -> Raw<AnySyncTimelineEvent> {
    Raw::new(&event)
        .unwrap()
        .cast_unchecked::<AnySyncTimelineEvent>()
}

/// A thread root of `sender` with `body`, bundling the thread summary `thread` when given.
fn root(id: &str, sender: &str, body: &str, ts: u64, thread: Option<Value>) -> Value {
    let mut event = json!({
        "event_id": id,
        "type": "m.room.message",
        "sender": sender,
        "origin_server_ts": ts,
        "room_id": ROOM,
        "content": { "msgtype": "m.text", "body": body },
    });
    if let Some(thread) = thread {
        event["unsigned"] = json!({ "m.relations": { "m.thread": thread } });
    }
    event
}

/// A message of `content` sent by `bob`, with the given ID.
fn message(id: &str, content: Value) -> Value {
    json!({
        "event_id": id,
        "type": "m.room.message",
        "sender": "@bob:localhost",
        "origin_server_ts": 1000,
        "room_id": ROOM,
        "content": content,
    })
}

/// Mounts the thread list of `ROOM`, answering `body`.
async fn mount_threads(server: &MatrixMockServer, body: Value) {
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/threads$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server.server())
        .await;
}

/// Mounts the messages of `ROOM`, answering `body`.
async fn mount_messages(server: &MatrixMockServer, body: Value) {
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server.server())
        .await;
}

/// Mounts the messages of `ROOM` read from `from` (`None` for the first page), answering
/// `body` and expected `times` times.
async fn mount_page(server: &MatrixMockServer, from: Option<&str>, body: Value, times: u64) {
    let mock =
        Mock::given(method("GET")).and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"));
    let mock = match from {
        Some(token) => mock.and(query_param("from", token)),
        None => mock.and(query_param_is_missing("from")),
    };
    mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(times)
        .mount(server.server())
        .await;
}

/// A messages page of `chunk`, with the `end` token when given.
fn page(chunk: Vec<Value>, end: Option<&str>) -> Value {
    let mut body = json!({ "start": "s", "chunk": chunk });
    if let Some(end) = end {
        body["end"] = json!(end);
    }
    body
}

/// `n` image messages with the IDs `$<prefix>1:localhost` to `$<prefix><n>:localhost`.
fn images(prefix: &str, n: usize) -> Vec<Value> {
    (1..=n)
        .map(|i| {
            message(
                &format!("${prefix}{i}:localhost"),
                json!({
                    "msgtype": "m.image", "body": "cat.png",
                    "url": "mxc://localhost/cat",
                }),
            )
        })
        .collect()
}

/// The IDs of the files of an answer, in order.
fn ids(files: &[RoomFile]) -> Vec<&str> {
    files.iter().map(|file| file.event.as_str()).collect()
}

#[tokio::test]
async fn list_threads_maps_roots_and_summary() {
    let mut h = harness().await;
    mount_threads(
        &h.server,
        json!({
            "chunk": [
                root(
                    "$root1:localhost",
                    "@bob:localhost",
                    "hello thread",
                    1000,
                    Some(json!({
                        "count": 3,
                        "current_user_participated": false,
                        "latest_event": {
                            "event_id": "$reply:localhost",
                            "type": "m.room.message",
                            "sender": "@carol:localhost",
                            "origin_server_ts": 2000,
                            "content": { "msgtype": "m.text", "body": "latest reply" },
                        },
                    })),
                ),
                root("$root2:localhost", "@alice:localhost", "second", 900, None),
            ],
            "next_batch": "tok2",
        }),
    )
    .await;
    let request = RequestId::next();

    threads(request, RoomId::from(ROOM), None, ThreadFilter::All, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Threads { request: got, .. }) if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Threads {
            request,
            room: RoomId::from(ROOM),
            threads: vec![
                ThreadRoot {
                    event: EventId::from("$root1:localhost"),
                    sender: UserId::from("@bob:localhost"),
                    body: Some("hello thread".to_owned()),
                    redacted: false,
                    timestamp_ms: Some(1000),
                    replies: Some(3),
                    latest_sender: Some(UserId::from("@carol:localhost")),
                    latest_body: Some("latest reply".to_owned()),
                    latest_event: Some(EventId::from("$reply:localhost")),
                    latest_timestamp_ms: Some(2000),
                    unread: true,
                },
                ThreadRoot {
                    event: EventId::from("$root2:localhost"),
                    sender: UserId::from("@alice:localhost"),
                    body: Some("second".to_owned()),
                    redacted: false,
                    timestamp_ms: Some(900),
                    replies: None,
                    latest_sender: None,
                    latest_body: None,
                    latest_event: None,
                    latest_timestamp_ms: None,
                    unread: false,
                },
            ],
            next: Some("tok2".to_owned()),
        }))
    );
}

#[tokio::test]
async fn list_threads_passes_from_token() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/threads$"))
        .and(query_param("from", "tok1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [],
            "next_batch": "tok3",
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    threads(
        request,
        RoomId::from(ROOM),
        Some("tok1".to_owned()),
        ThreadFilter::All,
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Threads { request: got, .. }) if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Threads {
            request,
            room: RoomId::from(ROOM),
            threads: Vec::new(),
            next: Some("tok3".to_owned()),
        }))
    );
    h.server.server().verify().await;
}

#[tokio::test]
async fn list_threads_unknown_room_reports_not_found() {
    let mut h = harness().await;
    let request = RequestId::next();

    threads(
        request,
        RoomId::from("!missing:localhost"),
        None,
        ThreadFilter::All,
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Error { area: Area::Timeline, request: Some(got), .. } if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
}

#[tokio::test]
async fn list_threads_mine_sends_participated() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/threads$"))
        .and(query_param("include", "participated"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": [] })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    threads(
        request,
        RoomId::from(ROOM),
        None,
        ThreadFilter::Mine,
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Threads { request: got, .. }) if *got == request)
    })
    .await;
    assert!(
        matches!(got, Some(Event::Timeline(TimelineEvt::Threads { .. }))),
        "unexpected answer: {got:?}"
    );
    h.server.server().verify().await;
}

#[tokio::test]
async fn scan_threads_marks_a_root_without_receipt_unread() {
    let h = harness().await;
    mount_threads(
        &h.server,
        json!({
            "chunk": [root(
                "$root:localhost",
                "@bob:localhost",
                "hi",
                1000,
                Some(json!({
                    "count": 1,
                    "latest_event": {
                        "event_id": "$last:localhost",
                        "type": "m.room.message",
                        "sender": "@carol:localhost",
                        "origin_server_ts": 2500,
                        "content": { "msgtype": "m.text", "body": "last" },
                    },
                })),
            )],
        }),
    )
    .await;
    let client = h.ctx.client().expect("the harness logs in");
    let room = client
        .get_room(matrix_sdk::ruma::room_id!("!room:localhost"))
        .expect("the room is synced");

    let roots = scan_threads(&room).await.expect("the scan answers");

    assert_eq!(roots.len(), 1);
    assert!(roots[0].unread, "no receipt: the thread is unread");
    assert_eq!(roots[0].latest_timestamp_ms, Some(2500));
}

/// Answers one `/sync` for `ROOM` with the ephemeral `m.receipt` events of `content`.
async fn sync_receipts(h: &Harness, content: Value) {
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/sync$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": "s-receipts",
            "rooms": { "join": { ROOM: {
                "ephemeral": { "events": [{ "type": "m.receipt", "content": content }] }
            } } }
        })))
        .with_priority(1)
        .up_to_n_times(1)
        .mount(h.server.server())
        .await;
    h.ctx
        .client()
        .expect("the harness logs in")
        .sync_once(SyncSettings::default())
        .await
        .expect("receipt sync succeeds");
}

/// Mounts one thread of `ROOM` whose latest reply is `$last:localhost` at `ts`, by
/// `@carol:localhost`.
async fn mount_unread_thread(h: &Harness, ts: u64) {
    mount_threads(
        &h.server,
        json!({
            "chunk": [root(
                "$root:localhost",
                "@bob:localhost",
                "hi",
                1000,
                Some(json!({
                    "count": 1,
                    "latest_event": {
                        "event_id": "$last:localhost",
                        "type": "m.room.message",
                        "sender": "@carol:localhost",
                        "origin_server_ts": ts,
                        "content": { "msgtype": "m.text", "body": "last" },
                    },
                })),
            )],
        }),
    )
    .await;
}

/// A thread receipt older than the latest reply does not hide a newer unthreaded receipt:
/// marking the room read clears the thread even after the user had read an earlier reply.
#[tokio::test]
async fn newer_unthreaded_receipt_clears_a_stale_thread_receipt() {
    let h = harness().await;
    let own = h
        .ctx
        .client()
        .expect("the harness logs in")
        .user_id()
        .expect("logged in")
        .to_string();
    sync_receipts(
        &h,
        json!({
            "$old:localhost": {
                "m.read": { (own.clone()): { "ts": 1500, "thread_id": "$root:localhost" } }
            },
            "$main:localhost": {
                "m.read": { (own): { "ts": 3000 } }
            },
        }),
    )
    .await;
    mount_unread_thread(&h, 2500).await;
    let client = h.ctx.client().expect("the harness logs in");
    let room = client
        .get_room(matrix_sdk::ruma::room_id!("!room:localhost"))
        .expect("the room is synced");

    let roots = scan_threads(&room).await.expect("the scan answers");

    assert_eq!(roots.len(), 1);
    assert!(
        !roots[0].unread,
        "the newer unthreaded receipt marks the thread read"
    );
}

/// A main-threaded receipt only covers the main timeline and leaves thread replies unread.
#[tokio::test]
async fn main_receipt_does_not_clear_a_thread() {
    let h = harness().await;
    let own = h
        .ctx
        .client()
        .expect("the harness logs in")
        .user_id()
        .expect("logged in")
        .to_string();
    sync_receipts(
        &h,
        json!({
            "$main:localhost": {
                "m.read": { (own): { "ts": 3000, "thread_id": "main" } }
            },
        }),
    )
    .await;
    mount_unread_thread(&h, 2500).await;
    let client = h.ctx.client().expect("the harness logs in");
    let room = client
        .get_room(matrix_sdk::ruma::room_id!("!room:localhost"))
        .expect("the room is synced");

    let roots = scan_threads(&room).await.expect("the scan answers");

    assert_eq!(roots.len(), 1);
    assert!(roots[0].unread, "a main receipt is not a thread receipt");
}

#[tokio::test]
async fn list_threads_reads_latest_event_id_and_ts() {
    let mut h = harness().await;
    mount_threads(
        &h.server,
        json!({
            "chunk": [root(
                "$root:localhost",
                "@bob:localhost",
                "hi",
                1000,
                Some(json!({
                    "count": 1,
                    "latest_event": {
                        "event_id": "$last:localhost",
                        "type": "m.room.message",
                        "sender": "@carol:localhost",
                        "origin_server_ts": 2500,
                        "content": { "msgtype": "m.text", "body": "last" },
                    },
                })),
            )],
        }),
    )
    .await;
    let request = RequestId::next();

    threads(request, RoomId::from(ROOM), None, ThreadFilter::All, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Threads { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Threads { threads, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    assert_eq!(threads.len(), 1);
    assert_eq!(
        threads[0].latest_event,
        Some(EventId::from("$last:localhost"))
    );
    assert_eq!(threads[0].latest_timestamp_ms, Some(2500));
    assert!(threads[0].unread, "no receipt: the thread is unread");
}

#[tokio::test]
async fn list_files_keeps_media_messages_only() {
    let mut h = harness().await;
    let mut redacted = message("$gone:localhost", json!({}));
    redacted["unsigned"] = json!({
        "redacted_because": {
            "event_id": "$redaction:localhost",
            "type": "m.room.redaction",
            "sender": "@bob:localhost",
            "origin_server_ts": 1001,
            "room_id": ROOM,
            "content": {},
            "redacts": "$gone:localhost",
        },
    });
    mount_messages(
        &h.server,
        json!({
            "start": "s",
            "chunk": [
                message("$img:localhost", json!({
                    "msgtype": "m.image", "body": "cat.png",
                    "url": "mxc://localhost/cat",
                })),
                message("$text:localhost", json!({ "msgtype": "m.text", "body": "hi" })),
                message("$file:localhost", json!({
                    "msgtype": "m.file", "body": "notes.pdf",
                    "url": "mxc://localhost/notes",
                })),
                redacted,
                message("$song:localhost", json!({
                    "msgtype": "m.audio", "body": "song.ogg",
                    "url": "mxc://localhost/song",
                })),
            ],
        }),
    )
    .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { files, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    let ids: Vec<&str> = files.iter().map(|file| file.event.as_str()).collect();
    assert_eq!(
        ids,
        ["$img:localhost", "$file:localhost", "$song:localhost"]
    );
    assert!(matches!(files[0].kind, MessageKind::Image(_)));
    assert!(matches!(files[1].kind, MessageKind::File(_)));
    assert!(matches!(files[2].kind, MessageKind::Audio(_)));
    assert_eq!(files[1].body, "notes.pdf");
    assert_eq!(files[1].sender, UserId::from("@bob:localhost"));
    assert_eq!(files[1].timestamp_ms, Some(1000));
}

#[tokio::test]
async fn list_files_returns_end_token() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .and(query_param("from", "e1"))
        .and(query_param("dir", "b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "start": "e1",
            "end": "e2",
            "chunk": [message("$img:localhost", json!({
                "msgtype": "m.image", "body": "cat.png", "url": "mxc://localhost/cat",
            }))],
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), Some("e1".to_owned()), &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { next, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    assert_eq!(next, Some("e2".to_owned()));
    h.server.server().verify().await;
}

#[tokio::test]
async fn list_files_without_end_is_last_page() {
    let mut h = harness().await;
    mount_messages(&h.server, json!({ "start": "s", "chunk": [] })).await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), Some("e1".to_owned()), &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Files {
            request,
            room: RoomId::from(ROOM),
            files: Vec::new(),
            next: None,
        }))
    );
}

#[tokio::test]
async fn list_files_repeated_token_is_last_page() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .and(query_param("from", "e1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "start": "e1",
            "end": "e1",
            "chunk": [],
        })))
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), Some("e1".to_owned()), &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Files {
            request,
            room: RoomId::from(ROOM),
            files: Vec::new(),
            next: None,
        }))
    );
}

#[tokio::test]
async fn list_files_empty_page_keeps_next() {
    let mut h = harness().await;
    mount_messages(&h.server, json!({ "start": "s", "end": "e2", "chunk": [] })).await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Timeline(TimelineEvt::Files {
            request,
            room: RoomId::from(ROOM),
            files: Vec::new(),
            next: Some("e2".to_owned()),
        }))
    );
}

#[tokio::test]
async fn encrypted_files_reads_more_pages_until_enough() {
    let mut h = encrypted_harness().await;
    // Each page has 4 files: the third one reaches MIN_FILES, the fourth is not read.
    mount_page(&h.server, None, page(images("a", 4), Some("e1")), 1).await;
    mount_page(&h.server, Some("e1"), page(images("b", 4), Some("e2")), 1).await;
    mount_page(&h.server, Some("e2"), page(images("c", 4), Some("e3")), 1).await;
    mount_page(&h.server, Some("e3"), page(images("d", 4), Some("e4")), 0).await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { files, next, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    let expected: Vec<String> = ["a", "b", "c"]
        .iter()
        .flat_map(|prefix| (1..=4).map(move |i| format!("${prefix}{i}:localhost")))
        .collect();
    assert_eq!(ids(&files), expected);
    assert_eq!(next, Some("e3".to_owned()));
    h.server.server().verify().await;
}

#[tokio::test]
async fn encrypted_files_stops_after_max_pages() {
    let mut h = encrypted_harness().await;
    // Every page has one file and a next token: MAX_PAGES pages are read, no more.
    for i in 0..MAX_PAGES {
        let from = (i > 0).then(|| format!("e{i}"));
        let end = format!("e{}", i + 1);
        mount_page(
            &h.server,
            from.as_deref(),
            page(images(&format!("p{i}"), 1), Some(end.as_str())),
            1,
        )
        .await;
    }
    let after = format!("e{MAX_PAGES}");
    mount_page(
        &h.server,
        Some(after.as_str()),
        page(images("x", 1), Some("e6")),
        0,
    )
    .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { files, next, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    assert_eq!(files.len(), MAX_PAGES);
    assert_eq!(next, Some(after));
    h.server.server().verify().await;
}

#[tokio::test]
async fn encrypted_files_stops_at_end() {
    let mut h = encrypted_harness().await;
    mount_page(&h.server, None, page(images("a", 2), Some("e1")), 1).await;
    // The last page has no `end` token: the list is over.
    mount_page(&h.server, Some("e1"), page(images("b", 3), None), 1).await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { files, next, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    assert_eq!(files.len(), 5);
    assert_eq!(next, None);
    h.server.server().verify().await;
}

#[tokio::test]
async fn later_page_failure_returns_collected_files() {
    let mut h = encrypted_harness().await;
    mount_page(&h.server, None, page(images("a", 2), Some("e1")), 1).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .and(query_param("from", "e1"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "boom",
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
            || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
    })
    .await;
    let Some(Event::Timeline(TimelineEvt::Files { files, next, .. })) = got else {
        panic!("unexpected answer: {got:?}");
    };
    assert_eq!(ids(&files), ["$a1:localhost", "$a2:localhost"]);
    assert_eq!(next, Some("e1".to_owned()));
    h.server.server().verify().await;
}

#[tokio::test]
async fn list_files_filters_unencrypted_by_url() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .and(query_param_contains("filter", "contains_url"))
        .and(query_param_contains("filter", "m.room.message"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "start": "s",
            "chunk": [],
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
    })
    .await;
    assert!(matches!(
        got,
        Some(Event::Timeline(TimelineEvt::Files { .. }))
    ));
    h.server.server().verify().await;
}

#[tokio::test]
async fn list_threads_server_error_answers_error_once() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/threads$"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "boom",
        })))
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    threads(request, RoomId::from(ROOM), None, ThreadFilter::All, &h.ctx).await;

    // The command has returned, so every answer it sends is already in the channel.
    let mut answers = Vec::new();
    while let Ok(evt) = h.rx.try_recv() {
        if matches!(&evt, Event::Error { request: Some(got), .. } if *got == request)
            || matches!(&evt, Event::Timeline(TimelineEvt::Threads { request: got, .. }) if *got == request)
        {
            answers.push(evt);
        }
    }
    assert_eq!(answers.len(), 1, "unexpected answers: {answers:?}");
    assert!(
        matches!(
            &answers[0],
            Event::Error {
                area: Area::Timeline,
                kind: ErrorKind::Other(_),
                ..
            }
        ),
        "unexpected answer: {answers:?}"
    );
}

#[tokio::test]
async fn list_files_server_error_answers_error_once() {
    let mut h = harness().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "boom",
        })))
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    files(request, RoomId::from(ROOM), None, &h.ctx).await;

    // The command has returned, so every answer it sends is already in the channel.
    let mut answers = Vec::new();
    while let Ok(evt) = h.rx.try_recv() {
        if matches!(&evt, Event::Error { request: Some(got), .. } if *got == request)
            || matches!(&evt, Event::Timeline(TimelineEvt::Files { request: got, .. }) if *got == request)
        {
            answers.push(evt);
        }
    }
    assert_eq!(answers.len(), 1, "unexpected answers: {answers:?}");
    assert!(
        matches!(
            &answers[0],
            Event::Error {
                area: Area::Timeline,
                kind: ErrorKind::Other(_),
                ..
            }
        ),
        "unexpected answer: {answers:?}"
    );
}

#[test]
fn unread_from_without_receipt_is_true() {
    assert!(unread_from(Some("$r"), Some(2000), false, Some(2), None));
}

#[test]
fn unread_from_own_latest_is_false() {
    assert!(!unread_from(Some("$r"), Some(2000), true, Some(2), None));
}

#[test]
fn unread_from_no_replies_or_no_latest_is_false() {
    assert!(!unread_from(Some("$r"), Some(2000), false, Some(0), None));
    assert!(!unread_from(Some("$r"), Some(2000), false, None, None));
    assert!(!unread_from(None, Some(2000), false, Some(2), None));
}

#[test]
fn unread_from_receipt_on_latest_is_false() {
    let receipt = Some(("$r", None));
    assert!(!unread_from(
        Some("$r"),
        Some(2000),
        false,
        Some(2),
        receipt
    ));
}

#[test]
fn unread_from_receipt_at_or_after_latest_ts_is_false() {
    let at = Some(("$other", Some(2000)));
    assert!(!unread_from(Some("$r"), Some(2000), false, Some(2), at));
    let after = Some(("$other", Some(2500)));
    assert!(!unread_from(Some("$r"), Some(2000), false, Some(2), after));
}

#[test]
fn unread_from_receipt_before_latest_ts_is_true() {
    let before = Some(("$other", Some(1500)));
    assert!(unread_from(Some("$r"), Some(2000), false, Some(2), before));
}

#[test]
fn unread_from_missing_ts_and_other_event_is_true() {
    let no_ts = Some(("$other", None));
    assert!(unread_from(Some("$r"), Some(2000), false, Some(2), no_ts));
    let no_latest_ts = Some(("$other", Some(1500)));
    assert!(unread_from(Some("$r"), None, false, Some(2), no_latest_ts));
}

#[test]
fn thread_root_skips_events_that_do_not_parse() {
    assert_eq!(thread_root(&raw(json!({ "type": "m.room.message" }))), None);
    assert_eq!(
        thread_root(&raw(json!({
            "event_id": "$root:localhost",
            "type": "m.room.message",
            "sender": "not a user",
            "origin_server_ts": 1,
            "content": { "msgtype": "m.text", "body": "x" },
        }))),
        None
    );
}

#[test]
fn thread_root_ignores_malformed_summary() {
    let event = root(
        "$root:localhost",
        "@bob:localhost",
        "hi",
        1,
        Some(json!({
            "count": "three",
            "latest_event": { "sender": 7, "content": { "body": 9 } },
        })),
    );
    let got = thread_root(&raw(event)).expect("the root parses");
    assert_eq!(got.body, Some("hi".to_owned()));
    assert_eq!(got.replies, None);
    assert_eq!(got.latest_sender, None);
    assert_eq!(got.latest_body, None);
}

#[test]
fn thread_root_of_a_redacted_event_has_no_body() {
    let event = json!({
        "event_id": "$root:localhost",
        "type": "m.room.message",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": {},
        "unsigned": { "redacted_because": {
            "event_id": "$redaction:localhost",
            "type": "m.room.redaction",
            "sender": "@bob:localhost",
            "origin_server_ts": 2,
            "content": {},
            "redacts": "$root:localhost",
        } },
    });
    let got = thread_root(&raw(event)).expect("the redacted root is kept");
    assert_eq!(got.event, EventId::from("$root:localhost"));
    assert_eq!(got.body, None);
    assert!(
        got.redacted,
        "a removed root is told apart from an unreadable one"
    );
}

#[test]
fn thread_root_of_an_unreadable_event_is_not_redacted() {
    // An encrypted root the device cannot read has no body either, but it was not removed.
    let event = json!({
        "event_id": "$root:localhost",
        "type": "m.room.encrypted",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "x",
            "sender_key": "key",
            "device_id": "DEVICE",
            "session_id": "session",
        },
    });
    let got = thread_root(&raw(event)).expect("the root parses");
    assert_eq!(got.body, None);
    assert!(!got.redacted);
}

#[test]
fn file_skips_non_media_and_malformed_events() {
    let text = message(
        "$text:localhost",
        json!({ "msgtype": "m.text", "body": "hi" }),
    );
    assert_eq!(file(&raw(text)), None);
    let location = message(
        "$loc:localhost",
        json!({ "msgtype": "m.location", "body": "here", "geo_uri": "geo:1,2" }),
    );
    assert_eq!(file(&raw(location)), None);
    // An image without a source does not parse as an event: it is not listed.
    let no_source = message(
        "$img:localhost",
        json!({ "msgtype": "m.image", "body": "x" }),
    );
    assert_eq!(file(&raw(no_source)), None);
    assert_eq!(file(&raw(json!({ "type": "m.room.message" }))), None);
}

#[test]
fn preview_body_is_text_and_media_only() {
    let body = |msgtype: Value| {
        let content: MessageType = serde_json::from_value(msgtype).unwrap();
        preview_body(&content)
    };
    assert_eq!(
        body(json!({ "msgtype": "m.text", "body": "hello" })),
        Some("hello".to_owned())
    );
    assert_eq!(
        body(json!({ "msgtype": "m.notice", "body": "heads up" })),
        Some("heads up".to_owned())
    );
    assert_eq!(
        body(json!({ "msgtype": "m.image", "body": "cat.png", "url": "mxc://localhost/cat" })),
        Some("cat.png".to_owned())
    );
    assert_eq!(
        body(json!({ "msgtype": "m.location", "body": "here", "geo_uri": "geo:1,2" })),
        None
    );
}
