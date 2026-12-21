use std::sync::Arc;
use std::time::{Duration, Instant};

use matrix_sdk::Client;
use matrix_sdk::ruma::events::AnyTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::*;
use crate::calls::test_support::{ROOM, joined_room_of, serve_sync};

/// A room message of `sender`, `$id` at `ts`.
fn message(id: &str, sender: &str, ts: u64) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": {"msgtype": "m.text", "body": "hello"},
    })
}

/// `count` messages of bob, `$<prefix><n>` for n in `first..first + count`.
fn burst(prefix: &str, first: u64, count: u64) -> Vec<Value> {
    (0..count)
        .map(|i| {
            message(
                &format!("${prefix}{}", first + i),
                "@bob:localhost",
                2000 + first + i,
            )
        })
        .collect()
}

/// The state of a room alice and bob joined.
fn state() -> Vec<Value> {
    let join = |id: &str, user: &str| {
        json!({
            "type": "m.room.member", "event_id": id, "sender": user,
            "origin_server_ts": 1000, "state_key": user,
            "content": {"membership": "join"},
        })
    };
    vec![
        json!({
            "type": "m.room.create", "event_id": "$create:b.c", "sender": "@bob:localhost",
            "origin_server_ts": 1000, "state_key": "",
            "content": {"creator": "@bob:localhost", "room_version": "11"},
        }),
        json!({
            "type": "m.room.power_levels", "event_id": "$levels:b.c",
            "sender": "@bob:localhost", "origin_server_ts": 1000, "state_key": "",
            "content": {"users": {"@bob:localhost": 100}},
        }),
        join("$bob-member", "@bob:localhost"),
        join("$alice-member", "@alice:localhost"),
    ]
}

/// A client of `server` logged in as alice, event cache subscribed (the SDK
/// counts unread messages there).
async fn alice(server: &MatrixMockServer) -> Client {
    let user = matrix_sdk::ruma::user_id!("@alice:localhost").to_owned();
    let device: matrix_sdk::ruma::OwnedDeviceId = "DEVICEID".into();
    let client = server
        .client_builder()
        .logged_in_with_token("1234".to_owned(), user, device)
        .build()
        .await;
    client.event_cache().subscribe().unwrap();
    client
}

/// Serves the limited first sync of the repro: a timeline slice holding only
/// `slice`, the receipt of alice at `receipt_target`, and server counts of
/// zero as sliding sync sends them.
async fn serve_slice(
    server: &MatrixMockServer,
    client: &Client,
    slice: Vec<Value>,
    receipt_target: &str,
) {
    serve_sync(
        server,
        client,
        json!({"next_batch": "s2", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": slice, "limited": true, "prev_batch": "pb1"},
            "ephemeral": {"events": [{
                "type": "m.receipt",
                "content": {receipt_target: {"m.read": {"@alice:localhost": {"ts": 1500}}}},
            }]},
            "unread_notifications": {"notification_count": 0, "highlight_count": 0},
        }}}}),
    )
    .await;
}

/// Waits until `ready` holds (the event cache runs behind the sync), else fails.
async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(Duration::from_secs(5), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting for {what}");
}

/// How many `/messages` requests the server has seen so far.
async fn messages_requests(server: &MatrixMockServer) -> usize {
    server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().contains("/messages"))
        .count()
}

/// The receipt ids `room` currently chases (pending, or its latest active).
fn receipt_targets_of(room: &Room) -> HashSet<OwnedEventId> {
    let receipts = room.read_receipts();
    let mut targets: HashSet<OwnedEventId> = receipts.pending.iter().cloned().collect();
    if let Some(active) = &receipts.latest_active {
        targets.insert(active.event_id.clone());
    }
    targets
}

/// Joins the room, serves the slice of a room where alice read up to `$read`
/// and bob then posted `unread` messages, and waits until the event cache has
/// counted the slice (`$u<unread>` alone) with `$read` still missing.
async fn room_with_unread_after_receipt(server: &MatrixMockServer, unread: u64) -> (Client, Room) {
    let client = alice(server).await;
    let (client, room) = joined_room_of(server, client, state()).await;
    let slice = vec![message(
        &format!("$u{unread}"),
        "@bob:localhost",
        2000 + unread,
    )];
    serve_slice(server, &client, slice, "$read").await;
    let room = room.clone();
    wait_until("the slice to be counted with its receipt missing", || {
        room.num_unread_messages() == 1
            && receipt_targets_of(&room).contains(&OwnedEventId::try_from("$read").unwrap())
    })
    .await;
    (client, room)
}

/// Mounts one `/messages` answer: `chunk` newest-first, as a backwards
/// pagination returns it, with `end` as the next token.
async fn serve_messages(
    server: &MatrixMockServer,
    from: Option<&str>,
    chunk: Vec<Value>,
    end: Option<&str>,
) {
    let raw: Vec<Raw<AnyTimelineEvent>> = chunk
        .into_iter()
        .map(|event| serde_json::from_value(event).expect("the event parses"))
        .collect();
    let template = RoomMessagesResponseTemplate::default().events(raw);
    let template = match end {
        Some(end) => template.end_token(end.to_owned()),
        None => template,
    };
    let endpoint = server.mock_room_messages();
    let endpoint = match from {
        Some(from) => endpoint.match_from(from),
        None => endpoint,
    };
    endpoint.ok(template).mount().await;
}

/// A room with seven unread messages after its receipt and one loaded event
/// backfills until the receipt is loaded, and the badge shows seven.
#[tokio::test]
async fn backfill_until_receipt_makes_the_badge_exact() {
    let server = MatrixMockServer::new().await;
    let (client, room) = room_with_unread_after_receipt(&server, 7).await;
    assert_eq!(
        super::super::unread_messages(&room),
        1,
        "the slice alone counts one"
    );

    // Newest-first for a backwards pagination: $u6 down to $read last
    // (then the start of the timeline).
    let mut history = vec![message("$read", "@bob:localhost", 1999)];
    history.extend(burst("u", 1, 6));
    history.reverse();
    serve_messages(&server, Some("pb1"), history, None).await;

    let attempted: Attempted = Arc::default();
    backfill_pass(&client, &attempted, &Stop::default()).await;

    assert_eq!(room.num_unread_messages(), 7);
    assert_eq!(super::super::unread_messages(&room), 7);
    assert_eq!(
        messages_requests(&server).await,
        1,
        "one batch reached the receipt"
    );
}

/// A receipt further back than the per-room cap stops at the cap, and a later
/// pass does not chase the same target again.
#[tokio::test]
async fn backfill_stops_at_the_per_room_cap() {
    let server = MatrixMockServer::new().await;
    let (client, room) = room_with_unread_after_receipt(&server, 60).await;

    // Five batches of ten, $u59..$u10, never reaching $read.
    for batch in 0..5u64 {
        let newest = 59 - batch * 10;
        let mut chunk = burst("u", newest - 9, 10);
        chunk.reverse();
        let from = format!("pb{}", batch + 1);
        let end = format!("pb{}", batch + 2);
        serve_messages(&server, Some(&from), chunk, Some(&end)).await;
    }

    let attempted: Attempted = Arc::default();
    let stop = Stop::default();
    backfill_pass(&client, &attempted, &stop).await;

    // The slice plus the capped fifty are counted; $read is not among them.
    assert_eq!(room.num_unread_messages(), 51);
    assert_eq!(messages_requests(&server).await, 5, "five batches of ten");

    backfill_pass(&client, &attempted, &stop).await;
    assert_eq!(
        messages_requests(&server).await,
        5,
        "the same target is not chased again"
    );
}

/// When the receipt target is the newest loaded event itself, nothing is
/// fetched: the count is already exact.
#[tokio::test]
async fn no_pagination_when_the_receipt_is_loaded() {
    let server = MatrixMockServer::new().await;
    let client = alice(&server).await;
    let (client, room) = joined_room_of(&server, client, state()).await;
    serve_slice(
        &server,
        &client,
        vec![
            message("$m1", "@bob:localhost", 2001),
            message("$m2", "@bob:localhost", 2002),
        ],
        "$m2",
    )
    .await;
    let room = room.clone();
    wait_until("the receipt to be active on the latest event", || {
        room.read_receipts()
            .latest_active
            .as_ref()
            .is_some_and(|active| active.event_id == OwnedEventId::try_from("$m2").unwrap())
    })
    .await;

    backfill_pass(&client, &Arc::default(), &Stop::default()).await;

    assert_eq!(messages_requests(&server).await, 0);
    assert_eq!(room.num_unread_messages(), 0);
}

/// Cancelling mid-pagination stops before the next batch: exactly the
/// in-flight request reached the server.
#[tokio::test]
async fn backfill_stops_when_cancelled() {
    let server = MatrixMockServer::new().await;
    let (client, _room) = room_with_unread_after_receipt(&server, 20).await;

    let mut chunk = burst("u", 10, 10);
    chunk.reverse();
    let raw: Vec<Raw<AnyTimelineEvent>> = chunk
        .into_iter()
        .map(|event| serde_json::from_value(event).expect("the event parses"))
        .collect();
    server
        .mock_room_messages()
        .match_from("pb1")
        .ok(RoomMessagesResponseTemplate::default()
            .events(raw)
            .end_token("pb2")
            .with_delay(Duration::from_millis(1500)))
        .mount()
        .await;

    let stop = Stop::default();
    let started = Instant::now();
    let task = tokio::spawn({
        let client = client.clone();
        let stop = stop.clone();
        async move { backfill_pass(&client, &Arc::default(), &stop).await }
    });
    // Wait until the (delayed) request has reached the server, then cancel:
    // the pass ends after that batch and never asks for the next one.
    let server_ref = &server;
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        while messages_requests(server_ref).await == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(seen.is_ok(), "the first batch reached the server");
    stop.cancel();
    let done = tokio::time::timeout(Duration::from_secs(5), task).await;
    assert!(done.is_ok(), "the pass ends after cancellation");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        messages_requests(&server).await,
        1,
        "no batch after the cancelled one"
    );
}

/// The session task ends when its backend goes away (client change, logout),
/// here through the gone future the lifecycle builds from the replacement.
#[tokio::test]
async fn run_ends_when_the_backend_is_replaced() {
    let server = MatrixMockServer::new().await;
    let client = alice(&server).await;
    let (_tx, synced_rx) = watch::channel(super::super::Synced {
        answered: true,
        generation: 1,
    });
    let (gone_tx, gone_rx) = watch::channel(false);
    let task = tokio::spawn(run(client, synced_rx, async move {
        let mut rx = gone_rx;
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                break;
            }
        }
    }));

    // Whether the task is in its first pass or already waiting on the
    // notable stream, replacing the backend ends it.
    gone_tx.send_replace(true);
    let done = tokio::time::timeout(Duration::from_secs(5), task).await;
    assert!(done.is_ok(), "the task ends when its backend is replaced");
}
