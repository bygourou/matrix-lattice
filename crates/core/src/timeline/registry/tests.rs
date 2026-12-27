use futures_util::FutureExt;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::{AnySyncTimelineEvent, AnyTimelineEvent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{event_id, room_id};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomContextResponseTemplate};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::super::TimelineHandler;
use super::*;
use crate::api::extras::PreloadAggressiveness;
use crate::api::timeline::{
    EventKey, TextFormat, TextKind, TimelineCmd, TimelineContent, TimelineItemKind,
};
use crate::api::{LIST_CAPACITY, ListStream, UserId, list_channel};
use crate::ctx::AreaHandler;
use crate::test_util::{self, await_event};

/// Upper bound for any wait in these tests. A passing test never comes close.
const TIMEOUT: Duration = Duration::from_secs(5);

const ROOM: &str = "!room:localhost";
const ROOT: &str = "$root:localhost";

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

/// Syncs `events` into `ROOM`, with a back-pagination token.
async fn sync_events(server: &MatrixMockServer, client: &Client, events: Value) {
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": "s2",
            "rooms": { "join": { ROOM: {
                "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                "state": { "events": [] }
            } } }
        })))
        .mount(server.server())
        .await;
    client
        .sync_once(Default::default())
        .await
        .expect("sync succeeds");
}

fn text(id: &str, body: &str) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": { "msgtype": "m.text", "body": body },
    })
}

/// A reply to thread `root`, as the server returns it.
fn thread_reply(id: &str, root: &str, body: &str) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {
            "msgtype": "m.text",
            "body": body,
            "m.relates_to": {
                "rel_type": "m.thread",
                "event_id": root,
                "is_falling_back": true,
                "m.in_reply_to": { "event_id": root },
            },
        },
    })
}

/// Serves the root event `root` and the replies `replies` of a thread, for any room.
async fn mount_thread(server: &MatrixMockServer, root: Value, replies: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(root))
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": replies,
            "prev_batch": null,
        })))
        .mount(server.server())
        .await;
}

/// Waits until the list ends, i.e. its producer was cancelled. Diffs before that are
/// read and dropped.
async fn wait_for_end(stream: &mut ListStream<TimelineItem>) {
    tokio::time::timeout(TIMEOUT, async { while stream.next().await.is_some() {} })
        .await
        .expect("the list ends in time");
}

/// The next diff of `stream`, within `TIMEOUT`.
async fn next_diff(stream: &mut ListStream<TimelineItem>) -> ListDiff<TimelineItem> {
    tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("diff arrives in time")
        .expect("stream still open")
}

/// The error event of `request`, within `TIMEOUT`.
async fn error_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> ErrorKind {
    let got = await_event(
        rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Error { request: Some(got), .. } if *got == request),
    )
    .await;
    match got {
        Some(Event::Error { kind, .. }) => kind,
        other => panic!("no error event: {other:?}"),
    }
}

#[test]
fn fourth_timeline_evicts_least_recent() {
    let mut lru = Lru::new(WARM);
    assert_eq!(lru.insert("a", 1, |_| false), None);
    assert_eq!(lru.insert("b", 2, |_| false), None);
    assert_eq!(lru.insert("c", 3, |_| false), None);
    // Using "a" makes "b" the least recent.
    assert_eq!(lru.get(&"a"), Some(1));

    assert_eq!(lru.insert("d", 4, |_| false), Some(("b", 2)));
    assert_eq!(lru.get(&"b"), None);
    assert_eq!(lru.get(&"a"), Some(1));
    assert_eq!(lru.get(&"c"), Some(3));
    assert_eq!(lru.get(&"d"), Some(4));
}

#[test]
fn pinned_entries_are_not_evicted() {
    let mut lru = Lru::new(WARM);
    lru.insert("a", 1, |_| false);
    lru.insert("b", 2, |_| false);
    lru.insert("c", 3, |_| false);

    // "a" is the least recent, but a running list pins it: "b" goes instead.
    assert_eq!(lru.insert("d", 4, |k| *k == "a"), Some(("b", 2)));
    assert_eq!(lru.get(&"a"), Some(1));
}

#[test]
fn pinned_thread_is_not_evicted() {
    let mut lru = Lru::new(WARM_THREADS);
    let thread = |n: u32| (n, n);
    for n in [1, 2, 3] {
        lru.insert(thread(n), n, |_| false);
    }

    // Thread 1 is the least recent and has a running list: thread 2 is evicted.
    assert_eq!(
        lru.insert(thread(4), 4, |key| key.0 == 1),
        Some((thread(2), 2))
    );
    assert_eq!(lru.get(&thread(1)), Some(1));
}

#[test]
fn reinserting_a_room_does_not_evict() {
    let mut lru = Lru::new(WARM);
    lru.insert("a", 1, |_| false);
    lru.insert("b", 2, |_| false);
    lru.insert("c", 3, |_| false);

    assert_eq!(lru.insert("a", 10, |_| false), None);
    assert_eq!(lru.get(&"a"), Some(10));
    assert_eq!(lru.get(&"b"), Some(2));
}

#[tokio::test]
async fn unknown_room_reports_not_found() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();

    let err = open(&reg, &ctx, &RoomId::from("!nowhere:localhost"))
        .await
        .unwrap_err();

    assert!(
        matches!(err, Failure::Timeline(TimelineError::RoomNotFound)),
        "{err:?}"
    );
}

#[tokio::test]
async fn invalid_room_id_reports_other_kind() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let request = RequestId::next();

    paginate(&reg, request, RoomId::from("not a room"), 20, &ctx).await;

    let kind = error_of(&mut rx, request).await;
    assert!(
        matches!(&kind, ErrorKind::Other(msg) if msg == "invalid room id"),
        "{kind:?}"
    );
}

#[tokio::test]
async fn invalid_event_id_reports_other_kind() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let request = RequestId::next();

    focus(
        &reg,
        request,
        RoomId::from(ROOM),
        Some(EventId::from("not an event id")),
        &ctx,
    )
    .await;

    let kind = error_of(&mut rx, request).await;
    assert!(
        matches!(&kind, ErrorKind::Other(msg) if msg.starts_with("invalid event id")),
        "{kind:?}"
    );
}

#[tokio::test]
async fn invalid_thread_root_reports_other_kind() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let request = RequestId::next();

    paginate_thread(
        &reg,
        request,
        RoomId::from(ROOM),
        EventId::from("not an event id"),
        20,
        &ctx,
    )
    .await;

    let kind = error_of(&mut rx, request).await;
    assert!(
        matches!(&kind, ErrorKind::Other(msg) if msg == "invalid event id"),
        "{kind:?}"
    );
}

#[tokio::test]
async fn thread_list_serves_replies_after_pagination() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread(
        &server,
        text(ROOT, "root"),
        vec![thread_reply("$reply:localhost", ROOT, "reply")],
    )
    .await;
    let request = RequestId::next();

    // The thread's events arrive by pagination: the list shows them once loaded.
    paginate_thread(&reg, request, room.clone(), EventId::from(ROOT), 20, &ctx).await;
    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
    assert!(
        matches!(got, Some(Event::Timeline(TimelineEvt::Paginated { .. }))),
        "no Paginated event: {got:?}"
    );

    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(
            ListKey::Thread {
                room: room.clone(),
                root: EventId::from(ROOT),
            },
            sink,
        ),
        &ctx,
    )
    .await;
    let ListDiff::Reset(items) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let keys: Vec<EventKey> = items
        .iter()
        .filter_map(|item| match &item.kind {
            crate::api::timeline::TimelineItemKind::Event(event) => Some(event.key.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            EventKey::Remote(EventId::from(ROOT)),
            EventKey::Remote(EventId::from("$reply:localhost")),
        ]
    );
}

#[tokio::test]
async fn thread_list_starts_with_a_reset() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    mount_thread(&server, text(ROOT, "root"), vec![]).await;
    let reg = Registry::default();
    let key = ListKey::Thread {
        room: RoomId::from(ROOM),
        root: EventId::from(ROOT),
    };
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;

    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    assert!(
        ctx.lists().is_active(&key),
        "the thread list is not running"
    );
}

/// Whether the first poll of `list` is ended, if it has one.
fn poll_ended(list: &[TimelineItem]) -> Option<bool> {
    list.iter().find_map(|item| match &item.kind {
        crate::api::timeline::TimelineItemKind::Event(event) => match &event.content {
            crate::api::timeline::TimelineContent::Poll(poll) => Some(poll.ended),
            _ => None,
        },
        crate::api::timeline::TimelineItemKind::Virtual(_) => None,
    })
}

/// Syncs `events` into `ROOM` once, with a mock that is removed afterwards, so the next call
/// delivers its own events.
async fn sync_more(server: &MatrixMockServer, client: &Client, events: Value) {
    let guard = Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": format!("s{}", events),
            "rooms": { "join": { ROOM: {
                "timeline": { "events": events, "limited": false },
                "state": { "events": [] }
            } } }
        })))
        .mount_as_scoped(server.server())
        .await;
    client
        .sync_once(Default::default())
        .await
        .expect("sync succeeds");
    drop(guard);
}

/// A stable poll start by alice.
fn stable_poll_start() -> Value {
    json!({
        "type": "m.poll.start",
        "event_id": "$poll:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {
            "m.poll": {
                "question": { "m.text": [{ "body": "Lunch?" }] },
                "kind": "m.disclosed",
                "max_selections": 1,
                "answers": [
                    { "m.id": "0", "m.text": [{ "body": "Pizza" }] },
                    { "m.id": "1", "m.text": [{ "body": "Soup" }] }
                ]
            },
            "m.text": [{ "body": "Lunch?\n1. Pizza\n2. Soup" }]
        }
    })
}

/// A stable response of bob to the stable poll.
fn stable_vote(answer: &str) -> Value {
    json!({
        "type": "m.poll.response",
        "event_id": "$vote:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {
            "m.selections": [answer],
            "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
        }
    })
}

/// The first poll of `list`.
fn first_poll(list: &[TimelineItem]) -> Option<crate::api::timeline::Poll> {
    list.iter().find_map(|item| match &item.kind {
        TimelineItemKind::Event(event) => match &event.content {
            TimelineContent::Poll(poll) => Some(poll.clone()),
            _ => None,
        },
        TimelineItemKind::Virtual(_) => None,
    })
}

#[tokio::test]
async fn stable_poll_is_shown_and_tallied_in_the_list() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(RoomId::from(ROOM)), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };

    // The server holds no vote when the poll arrives, and bob's vote once it is sent.
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(move |_: &wiremock::Request| {
            let first = counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
            let chunk = if first {
                vec![]
            } else {
                vec![stable_vote("1")]
            };
            ResponseTemplate::new(200).set_body_json(json!({
                "chunk": chunk, "prev_batch": null, "next_batch": null,
            }))
        })
        .mount(server.server())
        .await;

    sync_more(&server, &client, json!([stable_poll_start()])).await;
    tokio::time::timeout(TIMEOUT, async {
        while first_poll(&list).is_none() {
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the stable poll is shown");
    let shown = first_poll(&list).expect("a poll");
    assert_eq!(shown.question, "Lunch?");
    assert_eq!(shown.answers.len(), 2);

    // A stable response arrives: the poll is read again and shows the vote.
    sync_more(&server, &client, json!([stable_vote("1")])).await;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if first_poll(&list).is_some_and(|poll| poll.total_votes == 1) {
                return;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the list shows the vote");
    let tallied = first_poll(&list).expect("a poll");
    assert_eq!(tallied.answers[1].votes, 1);
    assert!(!tallied.ended);
}

#[tokio::test]
async fn stranger_poll_end_reopens_the_poll_in_the_list() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let snapshot = next_diff(&mut stream).await;
    let ListDiff::Reset(mut list) = snapshot else {
        panic!("expected a snapshot, got {snapshot:?}");
    };

    // The server holds the end, sent by a user who may not end the poll.
    let stranger_end = json!({
        "type": "org.matrix.msc3381.poll.end",
        "event_id": "$end:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {
            "org.matrix.msc1767.text": "Poll ended",
            "org.matrix.msc3381.poll.end": {},
            "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll:localhost" }
        }
    });
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/.*/rooms/[^/]+/relations/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [stranger_end.clone()],
            "prev_batch": null,
            "next_batch": null,
        })))
        .mount(server.server())
        .await;
    let poll_start = json!({
        "type": "org.matrix.msc3381.poll.start",
        "event_id": "$poll:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {
            "org.matrix.msc3381.poll.start": {
                "question": { "org.matrix.msc1767.text": "Lunch?" },
                "kind": "org.matrix.msc3381.poll.disclosed",
                "max_selections": 1,
                "answers": [
                    { "id": "0", "org.matrix.msc1767.text": "Pizza" },
                    { "id": "1", "org.matrix.msc1767.text": "Soup" }
                ]
            },
            "org.matrix.msc1767.text": "Lunch?"
        }
    });
    sync_events(&server, &client, json!([poll_start, stranger_end])).await;

    // The list first shows the poll ended, as the SDK sees it, then restarts and shows it
    // open again.
    tokio::time::timeout(TIMEOUT, async {
        loop {
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
            if poll_ended(&list) == Some(false) {
                return;
            }
        }
    })
    .await
    .expect("the list shows the poll open");
}

/// The display name of the sender of the first event of `list` that is a message.
fn first_sender_name(list: &[TimelineItem]) -> Option<Option<String>> {
    list.iter().find_map(|item| match &item.kind {
        TimelineItemKind::Event(event) => Some(event.sender_name.clone()),
        TimelineItemKind::Virtual(_) => None,
    })
}

#[tokio::test]
async fn sender_without_a_known_member_gets_its_display_name_from_the_members() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    // The member list holds the sender, as the server returns it. Sync lazy-loads members, so
    // the sender of an old event is not in the store when the timeline shows it.
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/members$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": [{
            "type": "m.room.member",
            "event_id": "$join:localhost",
            "sender": "@alice:localhost",
            "state_key": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "room_id": ROOM,
            "content": { "membership": "join", "displayname": "Alice Liddell" },
        }] })))
        .mount(server.server())
        .await;
    let reg = Registry::default();
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(RoomId::from(ROOM)), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    sync_events(&server, &client, json!([text("$hi:localhost", "hi")])).await;

    tokio::time::timeout(TIMEOUT, async {
        loop {
            if first_sender_name(&list) == Some(Some("Alice Liddell".to_owned())) {
                return;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the sender shows its display name");
}

#[tokio::test]
async fn subscribe_sends_snapshot_then_diffs_after_sync() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;

    // The snapshot shows the producer has built and subscribed the timeline, so the
    // sync below reaches it.
    let snapshot = next_diff(&mut stream).await;
    let ListDiff::Reset(items) = snapshot else {
        panic!("expected a snapshot, got {snapshot:?}");
    };
    let mut list = items;
    sync_events(&server, &client, json!([text("$hi:localhost", "hi")])).await;

    let own = client.user_id().expect("logged in").to_owned();
    tokio::time::timeout(TIMEOUT, async {
            loop {
                let timeline = open(&reg, &ctx, &room).await.expect("open");
                let expected: Vec<TimelineItem> = timeline
                    .items()
                    .await
                    .iter()
                    .map(|item| item::to_vm(item, &own))
                    .collect();
                let has_message = list.iter().any(|item| {
                    matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                        if event.key == crate::api::timeline::EventKey::Remote(EventId::from("$hi:localhost")))
                });
                if has_message && list == expected {
                    return;
                }
                let diff = next_diff(&mut stream).await;
                diff.apply(&mut list).expect("diff applies to the snapshot");
            }
        })
        .await
        .expect("message arrives as a diff");
}

/// Syncs `events` into `ROOM` with a mock that is removed again once the sync is done, so a
/// later sync can deliver other events.
async fn sync_once_scoped(server: &MatrixMockServer, client: &Client, events: Value) {
    static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(10);
    let batch = BATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let guard = Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": format!("s{batch}"),
            "rooms": { "join": { ROOM: {
                "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                "state": { "events": [] }
            } } }
        })))
        .mount_as_scoped(server.server())
        .await;
    client
        .sync_once(Default::default())
        .await
        .expect("sync succeeds");
    drop(guard);
}

/// A redaction that a sync delivers while the list is open names its sender and its reason.
#[tokio::test]
async fn live_redaction_keeps_its_sender_and_reason() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    sync_once_scoped(&server, &client, json!([text("$gone:localhost", "spam")])).await;
    sync_once_scoped(
        &server,
        &client,
        json!([{
            "type": "m.room.redaction",
            "event_id": "$red:localhost",
            "sender": "@bob:localhost",
            "origin_server_ts": 1_700_000_000_500u64,
            "redacts": "$gone:localhost",
            "content": { "redacts": "$gone:localhost", "reason": "spam reason" }
        }]),
    )
    .await;

    let redacted = |list: &[TimelineItem]| {
        list.iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event)
                if event.key == EventKey::Remote(EventId::from("$gone:localhost"))
                    && matches!(event.content, TimelineContent::Redacted) =>
            {
                Some((**event).clone())
            }
            _ => None,
        })
    };
    let event = tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Some(event) = redacted(&list) {
                return event;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the list");
        }
    })
    .await
    .expect("the message is redacted in the list");

    let redaction = event
        .redaction
        .expect("the live redaction names its author");
    assert_eq!(redaction.by, UserId::from("@bob:localhost".to_owned()));
    assert_eq!(redaction.reason.as_deref(), Some("spam reason"));
}

/// An undecryptable message sent before this device existed, as the server returns it.
fn historical_utd(id: &str) -> Value {
    json!({
        "type": "m.room.encrypted",
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEnBGv",
            "sender_key": "Gp4QmZp5y1g6Rj9T3kmXwRZdv4wAjOTxU9mqh1A9GBY",
            "session_id": "Sess",
            "device_id": "DEV"
        }
    })
}

#[tokio::test]
async fn historical_utd_reaches_the_live_list() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    sync_once_scoped(&server, &client, json!([historical_utd("$old:localhost")])).await;
    fill_until(&mut stream, &mut list, 1).await;
    assert!(
        has_event(&list, "$old:localhost"),
        "the historical UTD is not in the list: {:?}",
        event_keys(&list)
    );
}

/// The same message, loaded by back-pagination (carol2 opens a DM whose last event is older than
/// the device).
#[tokio::test]
async fn historical_utd_reaches_the_list_by_pagination() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    sync_events(&server, &client, json!([])).await;
    let old: Raw<AnyTimelineEvent> =
        serde_json::from_value(historical_utd("$old:localhost")).expect("event parses");
    server
        .mock_room_messages()
        .ok(
            matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default()
                .events(vec![old]),
        )
        .mount()
        .await;

    paginate_once(&reg, &ctx, &room, 20)
        .await
        .expect("paginates");
    fill_until(&mut stream, &mut list, 1).await;

    assert!(
        has_event(&list, "$old:localhost"),
        "the paginated historical UTD is not in the list: {:?}",
        event_keys(&list)
    );
}

#[tokio::test]
async fn paginate_backwards_reports_hit_start() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    // Built before the sync, as the item tests do: events synced earlier never reach it.
    open(&reg, &ctx, &room).await.expect("timeline builds");
    sync_events(&server, &client, json!([])).await;
    server
        .mock_room_messages()
        .ok(matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default())
        .expect(1)
        .mount()
        .await;
    let request = RequestId::next();

    paginate(&reg, request, room.clone(), 20, &ctx).await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
        })
        .await;
    let Some(Event::Timeline(TimelineEvt::Paginated {
        hit_start,
        room: got_room,
        ..
    })) = got
    else {
        panic!("no Paginated event: {got:?}");
    };
    assert!(hit_start, "a room with no end token is at its start");
    assert_eq!(got_room, room);
}

#[tokio::test]
async fn focus_already_live_answers_without_reset() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    let request = RequestId::next();

    // Live focus is already applied: the list is not rebuilt.
    focus(&reg, request, room.clone(), None, &ctx).await;

    let queued = stream.next().now_or_never();
    assert!(queued.is_none(), "unexpected Reset: {queued:?}");
    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
    assert!(got.is_some(), "no Focused event");
}

#[tokio::test]
async fn focus_back_to_live_diffs_without_reset() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    sync_events(
        &server,
        &client,
        json!([
            text("$target:localhost", "target"),
            text("$new:localhost", "new"),
        ]),
    )
    .await;
    mock_context(&server, "$target:localhost").await;
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

    let target = EventId::from("$target:localhost");
    let request = RequestId::next();
    focus(&reg, request, room.clone(), Some(target), &ctx).await;
    // A live diff may still arrive before the focused snapshot.
    let mut list = None;
    for _ in 0..10 {
        if let ListDiff::Reset(items) = next_diff(&mut stream).await {
            list = Some(items);
            break;
        }
    }
    let mut list = list.expect("the focused snapshot");

    let request = RequestId::next();
    focus(&reg, request, room.clone(), None, &ctx).await;
    let mut diffs = 0;
    while let Some(diff) = stream.try_next() {
        assert!(
            !matches!(diff, ListDiff::Reset(_)),
            "returning to live reset the list: {diff:?}"
        );
        diff.apply(&mut list).expect("diff applies");
        diffs += 1;
    }
    assert!(diffs > 0, "returning to live sent no diff at all");
    assert!(
        has_event(&list, "$new:localhost"),
        "the live event did not reach the list"
    );
    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
    assert!(got.is_some(), "no Focused event");
}

#[tokio::test]
async fn focus_before_subscribe_lists_the_focused_event() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    // The `room_id!` literal is ROOM.
    server
        .mock_room_event_context()
        .room(room_id!("!room:localhost"))
        .ok(RoomContextResponseTemplate::new(
            TimelineEvent::from_plaintext(
                serde_json::from_value::<Raw<AnySyncTimelineEvent>>(text(
                    "$target:localhost",
                    "target",
                ))
                .expect("event parses"),
            ),
        ))
        .mount()
        .await;
    let request = RequestId::next();

    // No list runs yet: the focus is answered before the first Reset.
    focus(
        &reg,
        request,
        room.clone(),
        Some(EventId::from("$target:localhost")),
        &ctx,
    )
    .await;
    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
    assert!(got.is_some(), "no Focused event");

    // The first Reset of the list shows the focused event.
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    match next_diff(&mut stream).await {
        ListDiff::Reset(items) if has_event(&items, "$target:localhost") => {}
        other => panic!("the first Reset lacks the focused event: {other:?}"),
    }
}

/// Serves the context of event `id` in `ROOM`, so a focus on it can be built.
async fn mock_context(server: &MatrixMockServer, id: &str) {
    server
        .mock_room_event_context()
        .room(room_id!("!room:localhost"))
        .match_event_id()
        .ok(RoomContextResponseTemplate::new(
            TimelineEvent::from_plaintext(
                serde_json::from_value::<Raw<AnySyncTimelineEvent>>(text(id, id))
                    .expect("event parses"),
            ),
        ))
        .mount()
        .await;
}

#[tokio::test]
async fn focus_older_request_after_newer_is_superseded() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mock_context(&server, "$new:localhost").await;
    // The older request is never looked up: it must be refused before any build.
    let older = RequestId::next();
    let newer = RequestId::next();

    focus(
        &reg,
        newer,
        room.clone(),
        Some(EventId::from("$new:localhost")),
        &ctx,
    )
    .await;
    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == newer)
        })
        .await;
    assert!(got.is_some(), "no Focused event for the newer request");

    focus(
        &reg,
        older,
        room.clone(),
        Some(EventId::from("$old:localhost")),
        &ctx,
    )
    .await;
    match error_of(&mut rx, older).await {
        ErrorKind::Other(msg) => {
            assert!(msg.contains("superseded"), "unexpected message: {msg}");
        }
        other => panic!("expected a superseded error, got {other:?}"),
    }
    assert_eq!(
        reg.focus_of(&room),
        Some(event_id!("$new:localhost").to_owned()),
        "the older request replaced the newer focus"
    );
}

#[tokio::test]
async fn closing_a_focused_room_forgets_the_focus() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mock_context(&server, "$old:localhost").await;
    let target = || Some(EventId::from("$old:localhost"));

    let request = RequestId::next();
    focus(&reg, request, room.clone(), target(), &ctx).await;
    assert!(reg.focus_of(&room).is_some());
    let late = RequestId::next();
    close(&reg, &ctx, RequestId::next(), &room);
    assert!(reg.focus_of(&room).is_none());
    assert!(
        reg.cached(&room).is_none(),
        "its timeline is not the live one"
    );

    // Asked before the close, run after it.
    focus(&reg, late, room.clone(), target(), &ctx).await;
    assert!(matches!(error_of(&mut rx, late).await, ErrorKind::Other(_)));
    assert!(reg.focus_of(&room).is_none());

    // Opened again before the close ran.
    let close_request = RequestId::next();
    let request = RequestId::next();
    focus(&reg, request, room.clone(), target(), &ctx).await;
    close(&reg, &ctx, close_request, &room);
    assert!(reg.focus_of(&room).is_some(), "the newer focus stays");
}

#[tokio::test]
async fn focus_same_room_runs_one_at_a_time() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mock_context(&server, "$older:localhost").await;
    mock_context(&server, "$newer:localhost").await;
    let older = RequestId::next();
    let newer = RequestId::next();

    // `join!` polls the older request first, so it takes the room's lock first.
    tokio::join!(
        focus(
            &reg,
            older,
            room.clone(),
            Some(EventId::from("$older:localhost")),
            &ctx
        ),
        focus(
            &reg,
            newer,
            room.clone(),
            Some(EventId::from("$newer:localhost")),
            &ctx
        ),
    );

    // Both are answered once: a duplicate answer would already be queued.
    let mut answers = Vec::new();
    while let Ok(evt) = rx.try_recv() {
        match evt {
            Event::Timeline(TimelineEvt::Focused { request, .. }) => answers.push(request),
            Event::Error {
                request: Some(request),
                ..
            } => answers.push(request),
            _ => {}
        }
    }
    answers.sort();
    assert_eq!(answers, vec![older, newer], "each request is answered once");
    assert_eq!(
        reg.focus_of(&room),
        Some(event_id!("$newer:localhost").to_owned()),
        "the final focus is not the newer request's event"
    );
}

#[tokio::test]
async fn evicted_room_with_running_list_keeps_one_timeline() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!a:localhost"))
        .await;
    server
        .sync_joined_room(&client, room_id!("!b:localhost"))
        .await;
    server
        .sync_joined_room(&client, room_id!("!c:localhost"))
        .await;
    server
        .sync_joined_room(&client, room_id!("!d:localhost"))
        .await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room_a = RoomId::from("!a:localhost");
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room_a.clone()), sink),
        &ctx,
    )
    .await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    let running = open(&reg, &ctx, &room_a).await.expect("open");

    // Three more rooms push "a" out of the warm cache, but its list still runs.
    for id in ["!b:localhost", "!c:localhost", "!d:localhost"] {
        open(&reg, &ctx, &RoomId::from(id)).await.expect("open");
    }

    let again = open(&reg, &ctx, &room_a).await.expect("open");
    assert!(Arc::ptr_eq(&running, &again), "a second Timeline was built");
}

#[tokio::test]
async fn send_while_focused_returns_to_live_and_emits_event() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!room:localhost"))
        .await;
    // The room is not encrypted: the send queue asks for its encryption state first.
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_room_send()
        .with_delay(Duration::from_millis(0))
        .ok(event_id!("$sent:localhost"))
        .mount()
        .await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let mut list = match next_diff(&mut stream).await {
        ListDiff::Reset(items) => items,
        other => panic!("expected a snapshot, got {other:?}"),
    };
    // Focus is set directly: an event-focused timeline needs a context endpoint that
    // these tests do not mock.
    lock(&reg.state)
        .focus
        .insert(room.clone(), event_id!("$old:localhost").to_owned());
    let request = RequestId::next();

    crate::timeline::send::handle(
        &reg,
        crate::timeline::send::NewText {
            request,
            room: room.clone(),
            body: "hello".to_owned(),
            format: TextFormat::Plain,
            kind: TextKind::Text,
            emoticons: Vec::new(),
            mentions_room: false,
        },
        &ctx,
    )
    .await;

    let returned = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::ReturnedToLive { room: got }) if *got == room)
        })
        .await;
    assert!(returned.is_some(), "no ReturnedToLive event");
    let queued = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Queued { request: got, .. }) if *got == request)
        })
        .await;
    assert!(queued.is_some(), "the message was not queued");
    assert!(reg.focus_of(&room).is_none(), "the room is still focused");
    // The message went into the live timeline, as a local echo. The send queue adds it
    // in the background: the list of the live timeline shows it when it arrives.
    let is_echo = |item: &TimelineItem| {
        matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                if event.send_state.is_some())
    };
    tokio::time::timeout(TIMEOUT, async {
        while !list.iter().any(is_echo) {
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the list");
        }
    })
    .await
    .expect("the message reaches the live list");
}

#[tokio::test]
async fn logout_drops_warm_timelines() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let key = ListKey::Timeline(room.clone());
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    assert!(reg.cached(&room).is_some());

    ctx.set_client(None);

    wait_for_end(&mut stream).await;
    assert!(reg.cached(&room).is_none(), "logout keeps the timeline");
    assert!(!ctx.lists().is_active(&key), "logout keeps the list");
    assert!(reg.focus_of(&room).is_none());
}

#[tokio::test]
async fn relogin_drops_old_timelines() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let key = ListKey::Timeline(room.clone());
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

    // None then Some before the watcher runs: the watch shows only the last value,
    // and the change must still drop the old timeline.
    ctx.set_client(None);
    ctx.set_client(Some(client.clone()));
    wait_for_end(&mut stream).await;
    assert!(reg.cached(&room).is_none(), "login kept the old timeline");
    assert!(!ctx.lists().is_active(&key));

    // Some(A) then Some(B): another account, same process.
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    let other = server.client_builder().build().await;
    ctx.set_client(Some(other));
    wait_for_end(&mut stream).await;
    assert!(
        reg.cached(&room).is_none(),
        "account switch kept the old timeline"
    );
    assert!(!ctx.lists().is_active(&key));
}

#[tokio::test]
async fn open_during_logout_does_not_store_old_timeline() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    // What `open` does around its build: the generation is read first, the build
    // runs while a logout drops everything, then the result is kept.
    let generation = reg.generation();
    let sdk_room = sdk_room(&client, &room).expect("room is known");
    let utd = reg.utd_hook(&ctx, &client);
    let timeline = build(
        &sdk_room,
        None,
        utd,
        false,
        Arc::clone(ctx.thread_members()),
    )
    .await
    .expect("timeline builds");
    ctx.set_client(None);
    reg.drop_all(&ctx);

    let kept = reg.keep(&room, Arc::clone(&timeline), false, generation);
    assert!(
        Arc::ptr_eq(&kept, &timeline),
        "the caller gets its timeline"
    );
    assert!(
        reg.cached(&room).is_none(),
        "the old-account timeline was stored"
    );

    // Control: with the current generation the same timeline is stored.
    reg.keep(&room, Arc::clone(&timeline), false, reg.generation());
    assert!(
        reg.cached(&room).is_some(),
        "a current timeline is not stored"
    );
}

#[tokio::test]
async fn logout_drops_warm_threads() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    mount_thread(&server, text(ROOT, "root"), vec![]).await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let root = OwnedEventId::try_from(ROOT).expect("valid root id");
    let key = thread_key(&room, &root);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    assert!(reg.cached_thread(&room, &root).is_some());

    ctx.set_client(None);

    wait_for_end(&mut stream).await;
    assert!(
        reg.cached_thread(&room, &root).is_none(),
        "logout keeps the thread timeline"
    );
    assert!(!ctx.lists().is_active(&key), "logout keeps the thread list");
}

#[tokio::test]
async fn thread_built_during_logout_is_not_stored() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    mount_thread(&server, text(ROOT, "root"), vec![]).await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let root = OwnedEventId::try_from(ROOT).expect("valid root id");
    // What `open_thread` does around its build: the generation is read first, the build
    // runs while a logout drops everything, then the result is kept.
    let generation = reg.generation();
    let sdk_room = sdk_room(&client, &room).expect("room is known");
    let utd = reg.utd_hook(&ctx, &client);
    let focus = TimelineFocus::Thread {
        thread_id: root.clone(),
    };
    let timeline = build_focused(&sdk_room, focus, utd, false, None)
        .await
        .expect("thread timeline builds");
    ctx.set_client(None);
    reg.drop_all(&ctx);

    let kept = reg.keep_thread(&room, &root, Arc::clone(&timeline), false, generation);
    assert!(
        Arc::ptr_eq(&kept, &timeline),
        "the caller gets its timeline"
    );
    assert!(
        reg.cached_thread(&room, &root).is_none(),
        "the old-account thread timeline was stored"
    );

    // Control: with the current generation the same timeline is stored.
    reg.keep_thread(&room, &root, Arc::clone(&timeline), false, reg.generation());
    assert!(
        reg.cached_thread(&room, &root).is_some(),
        "a current thread timeline is not stored"
    );
}

#[tokio::test]
async fn watcher_stops_with_the_core() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

    // The watcher is a core task: once the core's tasks are aborted, a client change
    // must drop nothing. Yielding lets the runtime run whatever is still alive.
    ctx.abort_all_tasks();
    ctx.set_client(None);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert!(reg.cached(&room).is_some(), "the watcher outlived the core");
}

#[tokio::test]
async fn current_is_the_open_timeline() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);

    let first = current(&reg, &ctx, &room).await.expect("timeline builds");
    let again = current(&reg, &ctx, &room)
        .await
        .expect("timeline is cached");
    assert!(Arc::ptr_eq(&first, &again), "a second timeline was built");

    let unknown = RoomId::from("!unknown:localhost");
    assert!(matches!(
        current(&reg, &ctx, &unknown).await,
        Err(TimelineError::RoomNotFound)
    ));
    let malformed = RoomId::from("not a room id");
    assert!(matches!(
        current(&reg, &ctx, &malformed).await,
        Err(TimelineError::RoomNotFound)
    ));

    ctx.set_client(None);
    assert!(matches!(
        current(&reg, &ctx, &room).await,
        Err(TimelineError::NotLoggedIn)
    ));
}

/// One request-carrying command per kind, all aimed at `room`, each with a fresh id.
fn commands(room: &RoomId) -> Vec<(RequestId, TimelineCmd)> {
    let event = || EventId::from("$event:localhost");
    let key = || EventKey::Local("txn".to_owned());
    let text = || "hello".to_owned();
    let cmd = |request| (request, room.clone());
    let mut out = Vec::new();
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::PaginateBackwards {
            request,
            room: room2,
            num_events: 20,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::Focus {
            request,
            room: room2,
            event: None,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::SendText {
            request,
            room: room2,
            body: text(),
            format: TextFormat::Plain,
            kind: TextKind::Text,
            emoticons: Vec::new(),
            mentions_room: false,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::RetrySend {
            request,
            room: room2,
            key: key(),
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::CancelSend {
            request,
            room: room2,
            key: key(),
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::Reply {
            request,
            room: room2,
            to: event(),
            body: text(),
            format: TextFormat::Plain,
            kind: TextKind::Text,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::Edit {
            request,
            room: room2,
            key: key(),
            body: text(),
            format: TextFormat::Plain,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::Redact {
            request,
            room: room2,
            key: key(),
            reason: None,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::FetchEditHistory {
            request,
            room: room2,
            event: event(),
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::ToggleReaction {
            request,
            room: room2,
            key: EventKey::Remote(event()),
            reaction: "+1".to_owned(),
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::PaginateThread {
            request,
            room: room2,
            root: event(),
            num_events: 20,
        },
    ));
    let (request, room2) = cmd(RequestId::next());
    out.push((
        request,
        TimelineCmd::SendThreadText {
            request,
            room: room2,
            root: event(),
            body: text(),
            format: TextFormat::Plain,
            kind: TextKind::Text,
            in_reply_to: None,
            emoticons: Vec::new(),
        },
    ));
    out
}

/// Asserts exactly one `Error` answers `request`.
fn assert_one_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) {
    let mut answers = 0;
    while let Ok(evt) = rx.try_recv() {
        if matches!(evt, Event::Error { request: Some(got), .. } if got == request) {
            answers += 1;
        }
    }
    assert_eq!(answers, 1, "{request:?} must get exactly one answer");
}

#[tokio::test]
async fn commands_with_a_request_always_get_an_answer() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let handler = TimelineHandler {
        registry: reg.clone(),
        ..Default::default()
    };
    let unknown = RoomId::from("!unknown:localhost");

    // Commands on an unknown room change nothing: each must still answer, once.
    for (request, cmd) in commands(&unknown) {
        handler.handle(cmd, &ctx).await;
        assert_one_answer(&mut rx, request);
    }

    // The same without a client.
    ctx.set_client(None);
    for (request, cmd) in commands(&unknown) {
        handler.handle(cmd, &ctx).await;
        assert_one_answer(&mut rx, request);
    }
}

#[tokio::test]
async fn utd_manager_is_shared_per_client() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();

    let first = reg.utd_hook(&ctx, &client);
    let again = reg.utd_hook(&ctx, &client);
    assert!(
        Arc::ptr_eq(&first, &again),
        "a second manager for the same client"
    );

    reg.drop_all(&ctx);
    let next = reg.utd_hook(&ctx, &client);
    assert!(
        !Arc::ptr_eq(&first, &next),
        "the previous client's manager survived"
    );
}

#[tokio::test]
async fn live_peek_leaves_the_focus_and_the_open_timeline_alone() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let open = current(&reg, &ctx, &room).await.expect("timeline opens");

    // Without a focus the open timeline is the live one.
    let peeked = live_peek(&reg, &ctx, &room).await.expect("live timeline");
    assert!(
        Arc::ptr_eq(&open, &peeked),
        "a second live timeline was built"
    );

    // With a focus, peeking builds a live timeline that is not stored.
    lock(&reg.state)
        .focus
        .insert(room.clone(), event_id!("$old:localhost").to_owned());
    let peeked = live_peek(&reg, &ctx, &room).await.expect("live timeline");
    assert!(
        !Arc::ptr_eq(&open, &peeked),
        "the live timeline is the focused one"
    );
    let cached = reg.cached(&room).expect("the room is still open");
    assert!(
        Arc::ptr_eq(&open, &cached),
        "live_peek replaced the open timeline"
    );
    assert!(reg.focus_of(&room).is_some(), "live_peek cleared the focus");
}

#[tokio::test]
async fn client_change_aborts_the_typing_watch() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    reg.ensure_watcher(&ctx);
    let typing = tokio::spawn(std::future::pending::<()>());
    ctx.replace_task("timeline.typing", typing.abort_handle());

    ctx.set_client(None);

    let end = tokio::time::timeout(TIMEOUT, typing)
        .await
        .expect("the typing watch ends in time");
    assert!(end.unwrap_err().is_cancelled(), "the typing watch survived");
}

#[tokio::test]
async fn close_stops_producer() {
    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let key = ListKey::Timeline(room.clone());
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));
    assert!(ctx.lists().is_active(&key));

    close(&reg, &ctx, RequestId::next(), &room);

    assert!(!ctx.lists().is_active(&key));
    // The aborted producer drops its sink, so the stream ends.
    let end = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("stream ends in time");
    assert_eq!(end, None);
}

#[tokio::test]
async fn producer_reads_exclude_insecure_devices_setting() {
    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    // Unset: the shield stays non-strict.
    assert!(!exclude_insecure_devices(&ctx).await);

    let store = ctx.settings().await.expect("settings store opens");
    store
        .set(
            &crate::api::settings::SettingLevel::Device,
            crate::api::settings::EXCLUDE_INSECURE_DEVICES,
            json!(true),
        )
        .expect("setting is written");
    // Read again on each call, as the producer does on every (re)subscribe.
    assert!(exclude_insecure_devices(&ctx).await);
}

/// Whether the event `id` is a row of `list`.
fn has_event(list: &[TimelineItem], id: &str) -> bool {
    list.iter().any(|item| {
        matches!(&item.kind, crate::api::timeline::TimelineItemKind::Event(event)
                if event.key == crate::api::timeline::EventKey::Remote(EventId::from(id)))
    })
}

/// Whether a message of a type the SDK default filter drops (`org.example.custom`) is a row
/// of the live timeline, with the "show hidden events" setting at `shown`. The same sync
/// carries a plain message, so the list is read once the sync has been processed.
async fn custom_event_listed(shown: bool) -> bool {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let store = ctx.settings().await.expect("settings store opens");
    store
        .set(
            &crate::api::settings::SettingLevel::Device,
            crate::api::settings::SHOW_HIDDEN_EVENTS.key,
            json!(shown),
        )
        .expect("setting is written");
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);

    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;

    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let custom = json!({
        "type": "m.room.message",
        "event_id": "$custom:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": { "msgtype": "org.example.custom", "body": "custom" },
    });
    sync_events(
        &server,
        &client,
        json!([custom, text("$marker:localhost", "marker")]),
    )
    .await;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if has_event(&list, "$marker:localhost") {
                return;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the sync is processed");
    has_event(&list, "$custom:localhost")
}

#[tokio::test]
async fn hidden_event_shown_only_when_setting_on() {
    assert!(custom_event_listed(true).await);
}

#[tokio::test]
async fn hidden_event_dropped_when_setting_off() {
    assert!(!custom_event_listed(false).await);
}

#[tokio::test]
async fn hidden_events_setting_change_rebuilds_open_timeline() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    // The snapshot is sent once the room is open, so the setting watcher runs from here on.
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let custom = json!({
        "type": "m.room.message",
        "event_id": "$custom:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_000u64,
        "content": { "msgtype": "org.example.custom", "body": "custom" },
    });
    sync_events(
        &server,
        &client,
        json!([custom, text("$marker:localhost", "marker")]),
    )
    .await;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if has_event(&list, "$marker:localhost") {
                return;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the sync is processed");
    assert!(
        !has_event(&list, "$custom:localhost"),
        "hidden while the setting is off"
    );

    crate::ctx::AreaHandler::handle(
        &crate::settings::SettingsHandler::default(),
        crate::api::SettingsCmd::Set {
            request: RequestId::next(),
            key: crate::api::settings::SHOW_HIDDEN_EVENTS.key.to_owned(),
            level: crate::api::settings::SettingLevel::Device,
            value: json!(true),
        },
        &ctx,
    )
    .await;

    let rebuilt = tokio::time::timeout(TIMEOUT, async {
        loop {
            if let ListDiff::Reset(list) = next_diff(&mut stream).await {
                return list;
            }
        }
    })
    .await
    .expect("the open timeline is rebuilt in time");
    assert!(
        has_event(&rebuilt, "$custom:localhost"),
        "shown once the setting is on"
    );
}

#[tokio::test]
async fn hidden_events_setting_change_rebuilds_open_thread() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    mount_thread(&server, text(ROOT, "root"), vec![]).await;
    let reg = Registry::default();
    let key = ListKey::Thread {
        room: RoomId::from(ROOM),
        root: EventId::from(ROOT),
    };
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(&reg, ListSubscription::new(key.clone(), sink), &ctx).await;
    // The snapshot is sent once the thread is open, so the setting watcher runs from here on.
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let mut custom = thread_reply("$custom:localhost", ROOT, "custom");
    custom["content"]["msgtype"] = json!("org.example.custom");
    sync_events(
        &server,
        &client,
        json!([custom, thread_reply("$marker:localhost", ROOT, "marker")]),
    )
    .await;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if has_event(&list, "$marker:localhost") {
                return;
            }
            let diff = next_diff(&mut stream).await;
            diff.apply(&mut list).expect("diff applies to the snapshot");
        }
    })
    .await
    .expect("the sync is processed");
    assert!(
        !has_event(&list, "$custom:localhost"),
        "hidden while the setting is off"
    );

    crate::ctx::AreaHandler::handle(
        &crate::settings::SettingsHandler::default(),
        crate::api::SettingsCmd::Set {
            request: RequestId::next(),
            key: crate::api::settings::SHOW_HIDDEN_EVENTS.key.to_owned(),
            level: crate::api::settings::SettingLevel::Device,
            value: json!(true),
        },
        &ctx,
    )
    .await;

    let rebuilt = tokio::time::timeout(TIMEOUT, async {
        loop {
            if let ListDiff::Reset(list) = next_diff(&mut stream).await {
                return list;
            }
        }
    })
    .await
    .expect("the open thread is rebuilt in time");
    assert!(
        has_event(&rebuilt, "$custom:localhost"),
        "shown once the setting is on"
    );
}

#[tokio::test]
async fn unrelated_setting_change_does_not_rebuild() {
    /// How long a list is watched for a rebuild that must not come.
    const QUIET: Duration = Duration::from_millis(300);

    let (_server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    assert!(matches!(next_diff(&mut stream).await, ListDiff::Reset(_)));

    crate::ctx::AreaHandler::handle(
        &crate::settings::SettingsHandler::default(),
        crate::api::SettingsCmd::Set {
            request: RequestId::next(),
            key: crate::api::settings::CTRL_F_FOR_SEARCH.key.to_owned(),
            level: crate::api::settings::SettingLevel::Device,
            value: json!(true),
        },
        &ctx,
    )
    .await;

    // No event tells when the watcher has seen the change: the list is watched for a
    // short time, and any `Reset` in it fails the test.
    let quiet = tokio::time::timeout(QUIET, async {
        while let Some(diff) = stream.next().await {
            assert!(
                !matches!(diff, ListDiff::Reset(_)),
                "the open timeline was rebuilt for an unrelated setting"
            );
        }
    })
    .await;
    assert!(quiet.is_err(), "the list ended");
}

#[test]
fn legacy_call_signalling_is_hidden_and_the_invite_is_not() {
    use super::hides_call_signalling;
    assert!(hides_call_signalling("m.call.candidates"));
    assert!(hides_call_signalling("m.call.select_answer"));
    assert!(hides_call_signalling("m.call.negotiate"));
    assert!(!hides_call_signalling("m.call.invite"));
    assert!(!hides_call_signalling("m.call.hangup"));
    assert!(!hides_call_signalling("m.room.message"));
}

#[test]
fn matrixrtc_membership_is_hidden_and_the_notification_is_not() {
    use super::hides_call_signalling;
    assert!(hides_call_signalling("org.matrix.msc3401.call.member"));
    assert!(hides_call_signalling("org.matrix.msc4143.rtc.member"));
    assert!(!hides_call_signalling(
        "org.matrix.msc4075.rtc.notification"
    ));
}

#[test]
fn legacy_call_outcomes_are_kept_and_the_invite_needs_no_help() {
    use super::shows_call_outcome;
    assert!(shows_call_outcome("m.call.reject"));
    assert!(shows_call_outcome("m.call.hangup"));
    assert!(shows_call_outcome("m.call.answer"));
    assert!(!shows_call_outcome("m.call.candidates"));
    assert!(!shows_call_outcome("org.matrix.msc3401.call.member"));
}

#[test]
fn watched_rooms_are_the_rooms_with_a_running_timeline_list() {
    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(4);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let reg = Registry::default();
    let alpha = RoomId::from("!alpha:localhost");
    let beta = RoomId::from("!beta:localhost");
    let root = EventId::from("$root:localhost");
    let _alpha = reg.start(&ListKey::Timeline(alpha.clone()));
    let _thread = reg.start(&ListKey::Thread {
        room: alpha.clone(),
        root,
    });
    let beta_run = reg.start(&ListKey::Timeline(beta.clone()));
    publish_watched(&reg, &ctx);
    assert_eq!(
        *ctx.timeline_rooms().borrow(),
        Arc::new(BTreeSet::from([alpha.clone(), beta.clone()]))
    );

    reg.stop(&ListKey::Timeline(beta.clone()), beta_run.id);
    publish_watched(&reg, &ctx);
    assert_eq!(
        *ctx.timeline_rooms().borrow(),
        Arc::new(BTreeSet::from([alpha]))
    );
}

/// The ids of the events in `list`, in order.
fn event_keys(list: &[TimelineItem]) -> Vec<EventKey> {
    list.iter()
        .filter_map(|item| match &item.kind {
            crate::api::timeline::TimelineItemKind::Event(event) => Some(event.key.clone()),
            _ => None,
        })
        .collect()
}

/// Applies the diffs of `stream` to `list` until it holds `count` events.
async fn fill_until(
    stream: &mut ListStream<TimelineItem>,
    list: &mut Vec<TimelineItem>,
    count: usize,
) {
    tokio::time::timeout(TIMEOUT, async {
        while event_keys(list).len() < count {
            let Some(diff) = stream.next().await else {
                return;
            };
            diff.apply(list).expect("diff applies to the list");
        }
    })
    .await
    .ok();
}

/// Serves the root of a thread and its relations in two pages: the first, newest replies, carries
/// a token (it may be empty, as a server answers when it filtered the events of the page); the
/// second, asked with that token, holds the older replies and ends the thread.
async fn mount_thread_in_pages(
    server: &MatrixMockServer,
    root: Value,
    newest: Vec<Value>,
    older: Vec<Value>,
) {
    use wiremock::matchers::query_param;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(root))
        .mount(server.server())
        .await;
    let relations = r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$";
    Mock::given(method("GET"))
        .and(path_regex(relations))
        .and(query_param("from", "page2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": older,
        })))
        .with_priority(1)
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(relations))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": newest,
            "next_batch": "page2",
        })))
        .with_priority(5)
        .mount(server.server())
        .await;
}

/// The SDK paginates a thread one step at a time: a step that only resolves a gap shows
/// nothing and has not reached the start. One `PaginateThread` must go on until the thread has
/// rows or its start is reached, or the panel stays on "No replies yet" until it is opened again.
#[tokio::test]
async fn paginate_thread_goes_on_until_the_thread_has_rows() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread_in_pages(
        &server,
        text(ROOT, "root"),
        vec![],
        vec![thread_reply("$reply:localhost", ROOT, "reply")],
    )
    .await;
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(
            ListKey::Thread {
                room: room.clone(),
                root: EventId::from(ROOT),
            },
            sink,
        ),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let request = RequestId::next();

    paginate_thread(&reg, request, room.clone(), EventId::from(ROOT), 20, &ctx).await;

    let answer = await_event(&mut rx, TIMEOUT, |evt| match evt {
        Event::Timeline(TimelineEvt::Paginated { request: got, .. }) => *got == request,
        Event::Error {
            request: Some(got), ..
        } => *got == request,
        _ => false,
    })
    .await;
    assert!(
        matches!(
            answer,
            Some(Event::Timeline(TimelineEvt::Paginated {
                hit_start: true,
                ..
            }))
        ),
        "the answer came before the start of the thread: {answer:?}"
    );
    fill_until(&mut stream, &mut list, 2).await;
    assert_eq!(
        event_keys(&list),
        vec![
            EventKey::Remote(EventId::from(ROOT)),
            EventKey::Remote(EventId::from("$reply:localhost")),
        ]
    );
}

/// A thread shorter than a page is not left cut after the first `/relations` page: the replies of
/// the page show, and the rest of the thread loads with them.
#[tokio::test]
async fn paginate_thread_loads_a_short_thread_whole() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread_in_pages(
        &server,
        text(ROOT, "root"),
        vec![thread_reply("$newer:localhost", ROOT, "newer")],
        vec![thread_reply("$older:localhost", ROOT, "older")],
    )
    .await;
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(
            ListKey::Thread {
                room: room.clone(),
                root: EventId::from(ROOT),
            },
            sink,
        ),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    let request = RequestId::next();

    paginate_thread(&reg, request, room.clone(), EventId::from(ROOT), 20, &ctx).await;

    let answer = await_event(&mut rx, TIMEOUT, |evt| match evt {
        Event::Timeline(TimelineEvt::Paginated { request: got, .. }) => *got == request,
        Event::Error {
            request: Some(got), ..
        } => *got == request,
        _ => false,
    })
    .await;
    assert!(
        matches!(
            answer,
            Some(Event::Timeline(TimelineEvt::Paginated {
                hit_start: true,
                ..
            }))
        ),
        "the answer came before the start of the thread: {answer:?}"
    );
    fill_until(&mut stream, &mut list, 3).await;
    assert_eq!(
        event_keys(&list),
        vec![
            EventKey::Remote(EventId::from(ROOT)),
            EventKey::Remote(EventId::from("$older:localhost")),
            EventKey::Remote(EventId::from("$newer:localhost")),
        ]
    );
}

/// `id` as the server returns it once redacted: no content, no relation.
fn redacted(id: &str) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_001u64,
        "content": {},
        "unsigned": { "redacted_because": {
            "type": "m.room.redaction",
            "event_id": "$redaction:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_900u64,
            "redacts": id,
            "content": { "redacts": id },
        } },
    })
}

/// The event keys of `list`, with whether each is redacted.
fn keys_and_redacted(list: &[TimelineItem]) -> Vec<(EventKey, bool)> {
    list.iter()
        .filter_map(|item| match &item.kind {
            TimelineItemKind::Event(event) => Some((
                event.key.clone(),
                matches!(event.content, TimelineContent::Redacted),
            )),
            _ => None,
        })
        .collect()
}

/// A core context on a new mock server, with the extras store at `store_path` attached to its
/// thread membership, as the extras watcher does at login: a restart of the app.
async fn restarted(
    store_path: &std::path::Path,
) -> (MatrixMockServer, Client, CoreCtx, tempfile::TempDir) {
    let (server, client) = logged_in_room().await;
    let (dir, ctx, _rx) = context(&client);
    let store = crate::extras::ExtrasStore::open(store_path, "passphrase").expect("store opens");
    ctx.thread_members().attach(Arc::new(store));
    (server, client, ctx, dir)
}

#[tokio::test]
async fn redacted_thread_reply_stays_out_of_the_main_timeline_after_a_restart() {
    let store_dir = tempfile::tempdir().unwrap();
    let store_path = store_dir.path().join("extras.sqlite");
    let reply = "$reply:localhost";

    // First run: the reply arrives in sync, and is remembered as a thread reply.
    let (server, client, ctx, _dir) = restarted(&store_path).await;
    sync_events(&server, &client, json!([thread_reply(reply, ROOT, "hi")])).await;
    tokio::time::timeout(TIMEOUT, async {
        while ctx
            .thread_members()
            .root_of(&RoomId::from(ROOM), &EventId::from(reply))
            .is_none()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the reply is remembered");
    drop((ctx, client, server));

    // Second run: sync gives the reply already redacted, without its relation.
    let (server, client, ctx, _dir) = restarted(&store_path).await;
    sync_events(
        &server,
        &client,
        json!([
            text(ROOT, "root"),
            redacted("$plain:localhost"),
            redacted(reply)
        ]),
    )
    .await;
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(main) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    assert_eq!(
        keys_and_redacted(&main),
        vec![
            (EventKey::Remote(EventId::from(ROOT)), false),
            (EventKey::Remote(EventId::from("$plain:localhost")), true),
        ],
        "only the redacted reply is left out of the main timeline"
    );
}

#[tokio::test]
async fn redacted_event_without_a_remembered_thread_stays_in_the_main_timeline() {
    let store_dir = tempfile::tempdir().unwrap();
    let (server, client, ctx, _dir) = restarted(&store_dir.path().join("extras.sqlite")).await;
    sync_events(&server, &client, json!([redacted("$reply:localhost")])).await;
    let reg = Registry::default();
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(RoomId::from(ROOM)), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(main) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    assert_eq!(
        keys_and_redacted(&main),
        vec![(EventKey::Remote(EventId::from("$reply:localhost")), true)]
    );
}

/// A redaction of `target` that a sync delivers, sent by its author.
fn redaction_of(target: &str) -> Value {
    json!({
        "type": "m.room.redaction",
        "event_id": "$redaction-of-reply:localhost",
        "sender": "@alice:localhost",
        "origin_server_ts": 1_700_000_000_500u64,
        "redacts": target,
        "content": { "redacts": target },
    })
}

/// Applies the diffs of `stream` to `list` for a short while: the list shows what the SDK sends
/// after the sync. Returns how many diffs arrived.
async fn drain(stream: &mut ListStream<TimelineItem>, list: &mut Vec<TimelineItem>) -> usize {
    let mut count = 0;
    let _ = tokio::time::timeout(Duration::from_millis(500), async {
        while let Some(diff) = stream.next().await {
            diff.apply(list).expect("diff applies to the list");
            count += 1;
        }
    })
    .await;
    count
}

/// A reply redacted while its thread is open stays in the thread as a placeholder.
#[tokio::test]
async fn redacted_thread_reply_stays_in_the_open_thread() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread(&server, text(ROOT, "root"), vec![]).await;
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(
            ListKey::Thread {
                room: room.clone(),
                root: EventId::from(ROOT),
            },
            sink,
        ),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    sync_once_scoped(
        &server,
        &client,
        json!([
            text(ROOT, "root"),
            thread_reply("$a:localhost", ROOT, "first"),
            thread_reply("$b:localhost", ROOT, "second")
        ]),
    )
    .await;
    drain(&mut stream, &mut list).await;
    assert_eq!(
        event_keys(&list).len(),
        3,
        "root and both replies are in the thread"
    );

    sync_once_scoped(&server, &client, json!([redaction_of("$b:localhost")])).await;
    assert!(
        drain(&mut stream, &mut list).await > 0,
        "the redaction reaches the thread"
    );

    assert_eq!(
        keys_and_redacted(&list),
        vec![
            (EventKey::Remote(EventId::from(ROOT)), false),
            (EventKey::Remote(EventId::from("$a:localhost")), false),
            (EventKey::Remote(EventId::from("$b:localhost")), true),
        ],
        "the redacted reply stays in the thread"
    );
}

/// A reply loaded from history, then redacted, stays in the thread as a placeholder.
#[tokio::test]
async fn redacted_reply_loaded_from_history_stays_in_the_thread() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, mut rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_thread(
        &server,
        text(ROOT, "root"),
        vec![
            thread_reply("$a:localhost", ROOT, "first"),
            thread_reply("$b:localhost", ROOT, "second"),
        ],
    )
    .await;
    let request = RequestId::next();
    paginate_thread(&reg, request, room.clone(), EventId::from(ROOT), 20, &ctx).await;
    await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
            || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
    })
    .await;
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(
            ListKey::Thread {
                room: room.clone(),
                root: EventId::from(ROOT),
            },
            sink,
        ),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    fill_until(&mut stream, &mut list, 3).await;
    assert_eq!(
        event_keys(&list).len(),
        3,
        "the history replies are in the thread"
    );
    let before = keys_and_redacted(&list);

    sync_once_scoped(&server, &client, json!([redaction_of("$b:localhost")])).await;
    assert!(
        drain(&mut stream, &mut list).await > 0,
        "the redaction reaches the thread"
    );

    // The reply keeps its place in the thread: only its content changes.
    let redacted_b: Vec<(EventKey, bool)> = before
        .into_iter()
        .map(|(key, redacted)| {
            (
                key.clone(),
                redacted || key == EventKey::Remote(EventId::from("$b:localhost")),
            )
        })
        .collect();
    assert_eq!(
        keys_and_redacted(&list),
        redacted_b,
        "the redacted history reply stays in the thread, in its place"
    );
}

/// A text message from `sender`, as the server returns it.
fn message(id: &str, sender: &str, body: &str) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": 1_700_000_000_000u64,
        "content": { "msgtype": "m.text", "body": body },
    })
}

/// Syncs `ignored` as the `m.ignored_user_list` account data, once.
async fn sync_ignored(server: &MatrixMockServer, client: &Client, ignored: &[&str]) {
    static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);
    let batch = BATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let users: serde_json::Map<String, Value> = ignored
        .iter()
        .map(|user| (user.to_string(), json!({})))
        .collect();
    let guard = Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": format!("ig{batch}"),
            "account_data": { "events": [{
                "type": "m.ignored_user_list",
                "content": { "ignored_users": users },
            }] },
        })))
        .mount_as_scoped(server.server())
        .await;
    client
        .sync_once(Default::default())
        .await
        .expect("sync succeeds");
    drop(guard);
}

/// Whether `list` shows the event `id`.
fn shows(list: &[TimelineItem], id: &str) -> bool {
    list.iter().any(|item| {
        matches!(&item.kind, TimelineItemKind::Event(event)
            if event.key == EventKey::Remote(EventId::from(id)))
    })
}

/// Applies the diffs of `stream` to `list` until `done` holds, within `TIMEOUT`.
async fn apply_until(
    stream: &mut ListStream<TimelineItem>,
    list: &mut Vec<TimelineItem>,
    what: &str,
    done: impl Fn(&[TimelineItem]) -> bool,
) {
    let reached = tokio::time::timeout(TIMEOUT, async {
        while !done(list) {
            let diff = stream.next().await.expect("stream still open");
            diff.apply(list).expect("diff applies to the snapshot");
        }
    })
    .await;
    assert!(
        reached.is_ok(),
        "{what}: {} items, hi shown {}, mine shown {}",
        list.len(),
        shows(list, "$hi:localhost"),
        shows(list, "$mine:localhost"),
    );
}

/// Ignoring a user hides their events and keeps the others, including our own. Unignoring
/// brings their history back from the server.
#[tokio::test]
async fn ignore_hides_the_user_and_unignore_restores_history() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let own = client.user_id().expect("logged in").to_string();
    let (sink, mut stream) = list_channel::<TimelineItem>(LIST_CAPACITY);
    subscribe(
        &reg,
        ListSubscription::new(ListKey::Timeline(room.clone()), sink),
        &ctx,
    )
    .await;
    let ListDiff::Reset(mut list) = next_diff(&mut stream).await else {
        panic!("expected a snapshot");
    };
    // The history the server returns when the timeline back-paginates.
    let history: Vec<Raw<AnyTimelineEvent>> = [
        message("$hi:localhost", "@alice:localhost", "hi"),
        message("$mine:localhost", &own, "mine"),
    ]
    .into_iter()
    .map(|event| serde_json::from_value(event).expect("event parses"))
    .collect();
    server
        .mock_room_messages()
        .ok(matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default().events(history))
        .mount()
        .await;
    sync_once_scoped(
        &server,
        &client,
        json!([
            message("$hi:localhost", "@alice:localhost", "hi"),
            message("$mine:localhost", &own, "mine"),
        ]),
    )
    .await;
    apply_until(&mut stream, &mut list, "after sync", |l| {
        shows(l, "$hi:localhost") && shows(l, "$mine:localhost")
    })
    .await;

    sync_ignored(&server, &client, &["@alice:localhost"]).await;
    apply_until(&mut stream, &mut list, "after ignore", |l| {
        shows(l, "$mine:localhost") && !shows(l, "$hi:localhost")
    })
    .await;

    sync_ignored(&server, &client, &[]).await;
    apply_until(&mut stream, &mut list, "after unignore", |l| {
        shows(l, "$hi:localhost") && shows(l, "$mine:localhost")
    })
    .await;
}

/// Serves `events` on the `/messages` endpoint of every room, for preloads.
async fn mount_messages(server: &MatrixMockServer, events: Vec<Raw<AnyTimelineEvent>>) {
    server
        .mock_room_messages()
        .ok(matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default().events(events))
        .mount()
        .await;
}

/// One timeline event as the server returns it.
fn raw_event(id: &str, body: &str) -> Raw<AnyTimelineEvent> {
    serde_json::from_value(text(id, body)).expect("event parses")
}

/// A logged-in client that has joined every room in `ids`.
async fn joined_rooms(ids: &[&str]) -> (MatrixMockServer, Client) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    for id in ids {
        let room = matrix_sdk::ruma::OwnedRoomId::try_from(*id).expect("valid room id");
        server.sync_joined_room(&client, &room).await;
    }
    (server, client)
}

#[tokio::test]
async fn preload_then_open_reuses_the_preloaded_timeline() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    // One `/messages` request in total: the preload's first page. The open reuses it.
    server
        .mock_room_messages()
        .ok(
            matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default()
                .events(vec![raw_event("$preloaded:localhost", "preloaded")]),
        )
        .expect(1)
        .mount()
        .await;

    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;
    let warmed = reg
        .preloaded_timeline(&room)
        .expect("the room is preloaded");

    let opened = open(&reg, &ctx, &room).await.expect("open");
    assert!(Arc::ptr_eq(&warmed, &opened), "a second Timeline was built");
    assert!(
        reg.preloaded_timeline(&room).is_none(),
        "the preload was not promoted out of its slot"
    );
    assert!(reg.cached(&room).is_some(), "the room is not warm");
    // The open answers from the preloaded timeline: its first page is in it.
    let items = opened.items().await;
    assert!(
        items
            .iter()
            .filter_map(|item| item.as_event())
            .any(|event| event
                .event_id()
                .is_some_and(|id| id.as_str() == "$preloaded:localhost")),
        "the preloaded first page is missing"
    );
}

/// Serves `events` on `/messages` only when the first page asks for `limit` events, `expected`
/// times, for the preload profiles.
async fn mount_messages_with_limit(
    server: &MatrixMockServer,
    events: Vec<Value>,
    limit: &str,
    expected: u64,
) {
    use wiremock::matchers::query_param;
    Mock::given(method("GET"))
        .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/messages$"))
        .and(query_param("limit", limit))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": events,
            "start": "t1",
            "end": "t2",
        })))
        .expect(expected)
        .mount(server.server())
        .await;
}

#[tokio::test]
async fn preload_light_loads_the_first_page_and_keeps_one_room() {
    let (server, client) = joined_rooms(&["!a:localhost", "!b:localhost"]).await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    mount_messages_with_limit(&server, vec![text("$msg:localhost", "hi")], "50", 2).await;

    for id in ["!a:localhost", "!b:localhost"] {
        preload(&reg, &ctx, &RoomId::from(id), PreloadAggressiveness::Light).await;
    }

    assert_eq!(reg.preloaded_rooms(), vec![RoomId::from("!b:localhost")]);
}

#[tokio::test]
async fn preload_balanced_loads_the_first_page() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_messages_with_limit(&server, vec![text("$msg:localhost", "hi")], "50", 1).await;

    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;

    assert!(reg.preloaded_timeline(&room).is_some());
}

#[tokio::test]
async fn preload_aggressive_loads_two_pages_and_keeps_four_rooms() {
    let (server, client) = joined_rooms(&[
        "!a:localhost",
        "!b:localhost",
        "!c:localhost",
        "!d:localhost",
        "!e:localhost",
    ])
    .await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    mount_messages_with_limit(&server, vec![text("$msg:localhost", "hi")], "100", 5).await;

    for id in [
        "!a:localhost",
        "!b:localhost",
        "!c:localhost",
        "!d:localhost",
        "!e:localhost",
    ] {
        preload(
            &reg,
            &ctx,
            &RoomId::from(id),
            PreloadAggressiveness::Aggressive,
        )
        .await;
    }

    assert_eq!(
        reg.preloaded_rooms(),
        vec![
            RoomId::from("!e:localhost"),
            RoomId::from("!d:localhost"),
            RoomId::from("!c:localhost"),
            RoomId::from("!b:localhost"),
        ]
    );
}

#[tokio::test]
async fn preload_never_evicts_warm_rooms_and_caps_slots_at_two() {
    let (server, client) = joined_rooms(&[
        "!a:localhost",
        "!b:localhost",
        "!c:localhost",
        "!d:localhost",
        "!e:localhost",
        "!f:localhost",
    ])
    .await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let mut warm = Vec::new();
    for id in ["!a:localhost", "!b:localhost", "!c:localhost"] {
        warm.push(open(&reg, &ctx, &RoomId::from(id)).await.expect("open"));
    }
    mount_messages(&server, vec![raw_event("$msg:localhost", "hi")]).await;

    for id in ["!d:localhost", "!e:localhost", "!f:localhost"] {
        preload(
            &reg,
            &ctx,
            &RoomId::from(id),
            PreloadAggressiveness::Balanced,
        )
        .await;
    }

    // The three warm rooms are untouched by the preloads.
    for (id, timeline) in ["!a:localhost", "!b:localhost", "!c:localhost"]
        .into_iter()
        .zip(warm.iter())
    {
        let cached = reg.cached(&RoomId::from(id)).expect("still warm");
        assert!(
            Arc::ptr_eq(timeline, &cached),
            "{id} was evicted or rebuilt"
        );
    }
    // At most two preloads are kept, the most recent ones.
    assert_eq!(
        reg.preloaded_rooms(),
        vec![RoomId::from("!f:localhost"), RoomId::from("!e:localhost")]
    );
}

#[tokio::test]
async fn preload_of_an_open_room_does_nothing() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    let opened = open(&reg, &ctx, &room).await.expect("open");
    server
        .mock_room_messages()
        .ok(
            matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default()
                .events(vec![raw_event("$msg:localhost", "hi")]),
        )
        .expect(0)
        .mount()
        .await;

    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;

    assert!(reg.preloaded_timeline(&room).is_none(), "a slot was taken");
    let cached = reg.cached(&room).expect("still open");
    assert!(Arc::ptr_eq(&opened, &cached), "the open timeline changed");
}

#[tokio::test]
async fn preload_of_a_preloaded_room_does_nothing() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    server
        .mock_room_messages()
        .ok(
            matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default()
                .events(vec![raw_event("$msg:localhost", "hi")]),
        )
        .expect(1)
        .mount()
        .await;

    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;
    let warmed = reg
        .preloaded_timeline(&room)
        .expect("the room is preloaded");
    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;

    assert!(Arc::ptr_eq(
        &warmed,
        &reg.preloaded_timeline(&room).expect("still preloaded")
    ));
}

#[tokio::test]
async fn preloaded_timeline_expires_after_its_ttl() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    lock(&reg.state).preload_ttl = Duration::from_millis(30);
    let room = RoomId::from(ROOM);
    mount_messages(&server, vec![raw_event("$msg:localhost", "hi")]).await;
    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;
    let warmed = reg
        .preloaded_timeline(&room)
        .expect("the room is preloaded");

    tokio::time::timeout(TIMEOUT, async {
        while reg.preloaded_timeline(&room).is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the preload expires");

    // Opening now builds cold rather than promoting the expired preload.
    let opened = open(&reg, &ctx, &room).await.expect("open");
    assert!(
        !Arc::ptr_eq(&warmed, &opened),
        "the expired preload was opened"
    );
}

#[tokio::test]
async fn second_preload_abandons_the_first_in_flight_one() {
    let (server, client) = joined_rooms(&["!a:localhost", "!b:localhost"]).await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room_a = RoomId::from("!a:localhost");
    let room_b = RoomId::from("!b:localhost");
    // Every first page is slow, so a preload stays in flight while the next is asked.
    server
        .mock_room_messages()
        .with_delay(Duration::from_millis(300))
        .ok(
            matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate::default()
                .events(vec![raw_event("$msg:localhost", "hi")]),
        )
        .mount()
        .await;
    let building = {
        let (reg, ctx, room_a) = (reg.clone(), ctx.clone(), room_a.clone());
        tokio::spawn(
            async move { preload(&reg, &ctx, &room_a, PreloadAggressiveness::Balanced).await },
        )
    };
    // Wait until the first preload has claimed its flight.
    tokio::time::timeout(TIMEOUT, async {
        while lock(&reg.state).preload_flight.is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first preload starts");

    preload(&reg, &ctx, &room_b, PreloadAggressiveness::Balanced).await;
    tokio::time::timeout(TIMEOUT, building)
        .await
        .expect("the first preload ends")
        .expect("the first preload task");

    assert!(
        reg.preloaded_timeline(&room_a).is_none(),
        "the abandoned preload was stored"
    );
    assert!(
        reg.preloaded_timeline(&room_b).is_some(),
        "the second preload is missing"
    );
}

#[tokio::test]
async fn logout_drops_preloaded_timelines() {
    let (server, client) = logged_in_room().await;
    let (_dir, ctx, _rx) = context(&client);
    let reg = Registry::default();
    let room = RoomId::from(ROOM);
    mount_messages(&server, vec![raw_event("$msg:localhost", "hi")]).await;
    preload(&reg, &ctx, &room, PreloadAggressiveness::Balanced).await;
    assert!(reg.preloaded_timeline(&room).is_some());

    ctx.set_client(None);

    tokio::time::timeout(TIMEOUT, async {
        while reg.preloaded_timeline(&room).is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("logout drops the preload");
}
