use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use eyeball_im::Vector;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::room_list_service::ALL_ROOMS_LIST_NAME;
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::{ListStream, RoomsCmd, list_channel};
use crate::calls::test_support::{ROOM, joined_room_of, serve_sync};
use crate::ctx::AreaHandler;
use crate::rooms::RoomsHandler;
use crate::test_util;

#[test]
fn diff_batch_maps_in_order() {
    let mut snapshot = vec![1u32, 2];
    let batch = vec![
        VectorDiff::PushBack { value: 3 },
        VectorDiff::Insert { index: 0, value: 0 },
        VectorDiff::Remove { index: 2 },
        VectorDiff::Set { index: 1, value: 9 },
    ];
    let diffs = batch_to_diffs(batch, |n: u32| n * 10, &mut snapshot);
    assert_eq!(
        diffs,
        vec![
            ListDiff::PushBack(30),
            ListDiff::Insert { index: 0, value: 0 },
            ListDiff::Remove { index: 2 },
            ListDiff::Set {
                index: 1,
                value: 90
            },
        ]
    );
    // [1, 2] -> [1, 2, 30] -> [0, 1, 2, 30] -> [0, 1, 30] -> [0, 90, 30]
    assert_eq!(snapshot, vec![0, 90, 30]);
}

#[test]
fn reset_diff_maps_to_reset() {
    let values: Vector<u32> = vec![1, 2].into_iter().collect();
    let mapped = map_diff(VectorDiff::Reset { values }, |n: u32| n + 1);
    assert_eq!(mapped, ListDiff::Reset(vec![2, 3]));

    let mut snapshot = vec![7u32];
    let batch = vec![
        VectorDiff::Clear,
        VectorDiff::Reset {
            values: vec![4u32].into_iter().collect(),
        },
    ];
    let diffs = batch_to_diffs(batch, |n: u32| n, &mut snapshot);
    assert_eq!(diffs, vec![ListDiff::Clear, ListDiff::Reset(vec![4])]);
    assert_eq!(snapshot, vec![4]);
}

fn summary(id: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: id.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
        topic: None,
    }
}

#[tokio::test]
async fn send_batch_full_channel_resets_to_snapshot() {
    let (mut sink, mut stream) = list_channel::<RoomSummary>(1);
    assert_eq!(sink.reset(Vec::new()).await, SinkState::Sent);

    // The snapshot already holds the whole batch.
    let snapshot = vec![summary("!a:b.c"), summary("!c:b.c")];
    let diffs = vec![
        ListDiff::PushBack(summary("!c:b.c")),
        ListDiff::PushBack(summary("!d:b.c")),
    ];
    // The channel is full until the reader takes the first reset, so the reader runs
    // alongside the send and collects both resets.
    let reader = async {
        let first = stream.next().await;
        let second = stream.next().await;
        (first, second)
    };
    let (open, (first, second)) = tokio::join!(send_batch(&mut sink, &snapshot, diffs), reader);

    assert!(open);
    assert_eq!(first, Some(ListDiff::Reset(Vec::new())));
    assert_eq!(second, Some(ListDiff::Reset(snapshot)));
    assert_eq!(stream.try_next(), None);
}

#[tokio::test]
async fn send_batch_dropped_stream_stops() {
    let (mut sink, stream) = list_channel::<RoomSummary>(4);
    assert_eq!(sink.reset(Vec::new()).await, SinkState::Sent);
    drop(stream);

    let diffs = vec![ListDiff::PushBack(summary("!a:b.c"))];
    assert!(!send_batch(&mut sink, &[], diffs).await);
}

/// An `m.room.name` state event: the only place the SDK reads a name from.
fn name_event(name: &str) -> serde_json::Value {
    json!({
        "type": "m.room.name",
        "event_id": "$name:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"name": name},
    })
}

/// A sliding-sync response with one all-rooms list holding `rooms` (id, name) in order.
fn sync_response(rooms: &[(&str, &str)]) -> serde_json::Value {
    let rooms: Vec<(&str, Vec<serde_json::Value>)> = rooms
        .iter()
        .map(|(id, name)| (*id, vec![name_event(name)]))
        .collect();
    sync_response_with_state(&rooms)
}

/// A sliding-sync response with one all-rooms list holding `rooms` (id, required state)
/// in order.
fn sync_response_with_state(rooms: &[(&str, Vec<serde_json::Value>)]) -> serde_json::Value {
    // `v5::Response` is neither serializable nor deserializable, so the wire JSON is built.
    let ids: Vec<&str> = rooms.iter().map(|(id, _)| *id).collect();
    let room_map: serde_json::Map<String, serde_json::Value> = rooms
        .iter()
        .map(|(id, state)| {
            let room = json!({
                "initial": true,
                "required_state": state,
            });
            (id.to_string(), room)
        })
        .collect();
    json!({
        "pos": "0",
        "lists": {
            ALL_ROOMS_LIST_NAME: {
                "count": ids.len(),
                "ops": [{"op": "SYNC", "range": [0, ids.len() - 1], "room_ids": ids}],
            },
        },
        "rooms": room_map,
    })
}

/// Applies the diffs of `stream` to `list` until `done` holds.
async fn fold_until(
    stream: &mut ListStream<RoomSummary>,
    list: &mut Vec<RoomSummary>,
    done: impl Fn(&[RoomSummary]) -> bool,
) {
    while !done(list) {
        let diff = stream.next().await.expect("the list stream ended early");
        diff.apply(list).expect("diff applies to the list");
    }
}

/// A room that syncs after a text query is set reaches the list stream. The SDK names it
/// during the sync, so the filter sees its name when it arrives.
#[tokio::test]
async fn room_list_stream_shows_late_room_matching_query() {
    const LUNCH: &str = "!lunch:b.c";
    const PIZZA: &str = "!pizza:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    // The first sync knows only the lunch room; the second adds the pizza room.
    // `flipped` switches the answers, since a `MatrixMock` always answers the same.
    let first = sync_response(&[(LUNCH, "Lunch Club")]);
    let second = sync_response(&[(LUNCH, "Lunch Club"), (PIZZA, "Pizza Night")]);
    let flipped = Arc::new(AtomicBool::new(false));
    let answer = Arc::clone(&flipped);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(move |_: &wiremock::Request| {
            let body = if answer.load(Ordering::SeqCst) {
                &second
            } else {
                &first
            };
            ResponseTemplate::new(200).set_body_json(body)
        })
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));

    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;

    let has = |list: &[RoomSummary], id: &str| list.iter().any(|room| room.id == RoomId::from(id));
    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        // The lunch room is listed, with its name.
        fold_until(&mut stream, &mut list, |list| has(list, LUNCH)).await;
        // A text query that the lunch room does not match hides it.
        let query = RoomListQuery {
            text: "pizza".to_owned(),
            ..Default::default()
        };
        handler
            .handle(RoomsCmd::SetRoomListQuery(query), &ctx)
            .await;
        fold_until(&mut stream, &mut list, |list| !has(list, LUNCH)).await;
        // The pizza room syncs now, while the query is set.
        flipped.store(true, Ordering::SeqCst);
        fold_until(&mut stream, &mut list, |list| has(list, PIZZA)).await;
    })
    .await
    .expect("the pizza room arrives within 5s");

    let room = list
        .iter()
        .find(|room| room.id == RoomId::from(PIZZA))
        .expect("the pizza room is listed");
    assert_eq!(room.name, "Pizza Night");
    assert_eq!(room.membership, Membership::Joined);
}

/// The rooms of the sort fixture: three named rooms out of A to Z order, and one with no name.
fn sort_rooms() -> Vec<(&'static str, Vec<serde_json::Value>)> {
    vec![
        ("!c:b.c", vec![name_event("charlie")]),
        ("!b:b.c", vec![name_event("Bravo")]),
        ("!a:b.c", vec![name_event("alpha")]),
        ("!z:b.c", Vec::new()),
    ]
}

/// A subscribed room list over the sliding syncs `syncs`, answered in turn: the first one
/// until `advance` moves on. The server is kept, so the syncs it answers stay mounted.
struct SortList {
    _server: MatrixMockServer,
    handler: RoomsHandler,
    ctx: CoreCtx,
    stream: ListStream<RoomSummary>,
    stage: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

impl SortList {
    async fn new() -> Self {
        Self::with_syncs(vec![sync_response_with_state(&sort_rooms())]).await
    }

    async fn with_syncs(syncs: Vec<serde_json::Value>) -> Self {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_simplified_sliding_sync()
            .ok()
            .mount()
            .await;
        let stage = Arc::new(AtomicUsize::new(0));
        let answer = Arc::clone(&stage);
        Mock::given(method("POST"))
            .and(path(
                "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
            ))
            .respond_with(move |_: &wiremock::Request| {
                let index = answer.load(Ordering::SeqCst);
                ResponseTemplate::new(200).set_body_json(&syncs[index])
            })
            .mount(server.server())
            .await;
        let client = server.client_builder().build().await;

        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));

        let handler = RoomsHandler::default();
        let (sink, stream) = list_channel::<RoomSummary>(16);
        handler
            .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
            .await;
        Self {
            _server: server,
            handler,
            ctx,
            stream,
            stage,
            _dir: dir,
        }
    }

    /// Answers the syncs from the `stage`-th one on.
    fn advance(&self, stage: usize) {
        self.stage.store(stage, Ordering::SeqCst);
    }

    /// Sets the query of the list.
    async fn set_query(&self, query: RoomListQuery) {
        self.handler
            .handle(RoomsCmd::SetRoomListQuery(query), &self.ctx)
            .await;
    }

    /// Sets the sort of the list, keeping the default filter and no text.
    async fn set_sort(&self, sort: RoomSort) {
        self.set_query(RoomListQuery {
            sort,
            ..Default::default()
        })
        .await;
    }
}

/// The room IDs of `rows`, in order.
fn ids(rows: &[RoomSummary]) -> Vec<RoomId> {
    rows.iter().map(|room| room.id.clone()).collect()
}

/// The room IDs of `ids`, in order.
fn room_ids(ids: &[&str]) -> Vec<RoomId> {
    ids.iter().map(|id| RoomId::from(*id)).collect()
}

/// The diffs that already reached `stream`, without waiting for more.
fn drain(stream: &mut ListStream<RoomSummary>) -> Vec<ListDiff<RoomSummary>> {
    let mut diffs = Vec::new();
    while let Some(diff) = stream.try_next() {
        diffs.push(diff);
    }
    diffs
}

/// Waits for the next reset of `stream` and returns its rows. The diffs before it are
/// skipped: the SDK may still send batches of the previous sort before the new one applies.
async fn next_reset(stream: &mut ListStream<RoomSummary>) -> Vec<RoomSummary> {
    loop {
        let diff = stream.next().await.expect("the list stream ended early");
        if let ListDiff::Reset(rows) = diff {
            return rows;
        }
    }
}

/// Applies the diffs of `stream` to `list` until `done` holds, and returns them in order.
async fn fold_recording(
    stream: &mut ListStream<RoomSummary>,
    list: &mut Vec<RoomSummary>,
    done: impl Fn(&[RoomSummary]) -> bool,
) -> Vec<ListDiff<RoomSummary>> {
    let mut diffs = Vec::new();
    while !done(list) {
        let diff = stream.next().await.expect("the list stream ended early");
        diff.clone().apply(list).expect("diff applies to the list");
        diffs.push(diff);
    }
    diffs
}

/// Name sort lists the rooms A to Z, ignoring case, and the room without a name last.
#[tokio::test]
async fn name_sort_orders_a_to_z_with_unnamed_last() {
    let mut list = SortList::new().await;
    let mut rows = Vec::new();
    let by_name = vec![
        RoomId::from("!a:b.c"),
        RoomId::from("!b:b.c"),
        RoomId::from("!c:b.c"),
        RoomId::from("!z:b.c"),
    ];
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
    })
    .await
    .expect("the sorted list arrives within 5s");

    let names: Vec<&str> = rows.iter().map(|room| room.name.as_str()).collect();
    assert_eq!(names[..3], ["alpha", "Bravo", "charlie"]);
}

/// Switching the sort back to Activity re-sends the list in the activity (SDK) order.
#[tokio::test]
async fn switching_back_to_activity_restores_activity_order() {
    let mut list = SortList::new().await;
    let mut rows = Vec::new();
    let by_name = vec![
        RoomId::from("!a:b.c"),
        RoomId::from("!b:b.c"),
        RoomId::from("!c:b.c"),
        RoomId::from("!z:b.c"),
    ];
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        let activity = ids(&rows);
        // The test is only meaningful when the two orders differ.
        assert_ne!(activity, by_name);

        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
        list.set_sort(RoomSort::Activity).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == activity).await;
    })
    .await
    .expect("the activity order arrives within 5s");
}

/// Setting only the sort re-sends the list as one reset. The filter is not set again, so
/// the SDK does not refilter and send a second reset.
#[tokio::test]
async fn sort_only_change_sends_one_reset() {
    let mut list = SortList::new().await;
    let mut rows = Vec::new();
    let by_name = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!z:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        let sorted = next_reset(&mut list.stream).await;
        assert_eq!(ids(&sorted), by_name);
    })
    .await
    .expect("the sorted list arrives within 5s");

    tokio::time::sleep(Duration::from_millis(200)).await;
    let extra = drain(&mut list.stream);
    assert!(
        !extra
            .iter()
            .any(|diff| matches!(diff, ListDiff::Reset(_) | ListDiff::Clear)),
        "a second reset reached the list: {extra:?}"
    );
}

/// In name order, a new message in one room changes that row only: one `Set` at its index
/// reaches the list, and the order is not sent again.
#[tokio::test]
async fn name_sort_sends_a_changed_row_as_one_set() {
    let message = json!({
        "type": "m.room.message",
        "event_id": "$hi:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 2,
        "content": {"msgtype": "m.text", "body": "hi"},
    });
    let mut newer = sync_response_with_state(&sort_rooms());
    newer["rooms"]["!b:b.c"]["timeline"] = json!([message]);
    let mut list = SortList::with_syncs(vec![sync_response_with_state(&sort_rooms()), newer]).await;
    let mut rows = Vec::new();
    let by_name = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!z:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
        list.advance(1);
        let mut diffs = fold_recording(&mut list.stream, &mut rows, |rows| {
            rows[1].last_message.as_deref() == Some("hi")
        })
        .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        diffs.extend(drain(&mut list.stream));
        // The message also counts as unread, so the SDK may update the row in two steps:
        // each step is a `Set` at the row's index, and the order is not sent again.
        assert!(!diffs.is_empty(), "{diffs:?}");
        assert!(
            diffs
                .iter()
                .all(|diff| matches!(diff, ListDiff::Set { index: 1, .. })),
            "{diffs:?}"
        );
    })
    .await
    .expect("the changed row arrives within 5s");
}

/// A rename that moves a room in name order sends the whole list in the new order, as one
/// reset.
#[tokio::test]
async fn name_sort_sends_a_moved_row_as_a_reset() {
    let mut renamed = sort_rooms();
    renamed[2].1 = vec![name_event("Zulu")];
    let mut list = SortList::with_syncs(vec![
        sync_response_with_state(&sort_rooms()),
        sync_response_with_state(&renamed),
    ])
    .await;
    let mut rows = Vec::new();
    let by_name = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!z:b.c"]);
    let zulu_order = room_ids(&["!b:b.c", "!c:b.c", "!a:b.c", "!z:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
        list.advance(1);
        let mut diffs =
            fold_recording(&mut list.stream, &mut rows, |rows| ids(rows) == zulu_order).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        diffs.extend(drain(&mut list.stream));
        assert_eq!(diffs.len(), 1, "{diffs:?}");
        assert!(matches!(diffs[0], ListDiff::Reset(_)), "{diffs:?}");
    })
    .await
    .expect("the renamed room arrives within 5s");
}

/// A batch that changes no row sends nothing to a name-sorted list.
#[tokio::test]
async fn name_sort_with_no_change_sends_nothing() {
    let mut list = SortList::with_syncs(vec![
        sync_response_with_state(&sort_rooms()),
        sync_response_with_state(&sort_rooms()),
    ])
    .await;
    let mut rows = Vec::new();
    let by_name = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!z:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
        // The second sync repeats the same rows: nothing may reach the list.
        list.advance(1);
    })
    .await
    .expect("the sorted list arrives within 5s");

    tokio::time::sleep(Duration::from_millis(300)).await;
    let extra = drain(&mut list.stream);
    assert!(
        extra.is_empty(),
        "a no-op batch reached the list: {extra:?}"
    );
}

/// The text filter still applies in name order: only the matching rooms, still A to Z.
#[tokio::test]
async fn name_sort_still_applies_the_text_filter() {
    let mut list = SortList::new().await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_query(RoomListQuery {
            sort: RoomSort::Name,
            text: "a".to_owned(),
            ..Default::default()
        })
        .await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&["!a:b.c", "!b:b.c", "!c:b.c"])
        })
        .await;
    })
    .await
    .expect("the filtered list arrives within 5s");
}

/// A room that arrives while the list is name-sorted lands at its place in the name order.
#[tokio::test]
async fn name_sort_places_a_late_room_in_order() {
    let mut with_delta = sort_rooms();
    with_delta.push(("!d:b.c", vec![name_event("Delta")]));
    let mut list = SortList::with_syncs(vec![
        sync_response_with_state(&sort_rooms()),
        sync_response_with_state(&with_delta),
    ])
    .await;
    let mut rows = Vec::new();
    let by_name = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!z:b.c"]);
    let with_late = room_ids(&["!a:b.c", "!b:b.c", "!c:b.c", "!d:b.c", "!z:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 4).await;
        list.set_sort(RoomSort::Name).await;
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == by_name).await;
        list.advance(1);
        fold_until(&mut list.stream, &mut rows, |rows| ids(rows) == with_late).await;
    })
    .await
    .expect("the late room arrives within 5s");
}

/// Rooms with the same name go by room ID in name order.
#[tokio::test]
async fn name_sort_breaks_ties_by_room_id() {
    let mut list = SortList::with_syncs(vec![sync_response_with_state(&[
        ("!b:b.c", vec![name_event("Same")]),
        ("!a:b.c", vec![name_event("Same")]),
    ])])
    .await;
    let mut rows = Vec::new();
    let activity = room_ids(&["!b:b.c", "!a:b.c"]);
    let by_id = room_ids(&["!a:b.c", "!b:b.c"]);
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        // The test is only meaningful when the two orders differ.
        assert_eq!(ids(&rows), activity);
        list.set_sort(RoomSort::Name).await;
        let sorted = next_reset(&mut list.stream).await;
        assert_eq!(ids(&sorted), by_id);
    })
    .await
    .expect("the tied rooms arrive within 5s");
}

/// A hidden room leaves the room list, and clearing the hidden set brings it back.
#[tokio::test]
async fn room_list_refilters_when_hidden_set_changes() {
    const ALPHA: &str = "!alpha:b.c";
    const BETA: &str = "!beta:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let response = sync_response(&[(ALPHA, "Alpha Team"), (BETA, "Beta Team")]);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&response))
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));

    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;

    let ids = |list: &[RoomSummary]| list.iter().map(|room| room.id.clone()).collect::<Vec<_>>();
    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut stream, &mut list, |list| list.len() == 2).await;
        ctx.set_hidden_rooms(BTreeSet::from([RoomId::from(ALPHA)]));
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(BETA)]
        })
        .await;
        ctx.set_hidden_rooms(BTreeSet::new());
        fold_until(&mut stream, &mut list, |list| list.len() == 2).await;
    })
    .await
    .expect("the room list refilters within 5s");
}

/// The Unread filter lists a room whose only unread is thread replies, and refilters when the
/// shared thread-unread set changes.
#[tokio::test]
async fn unread_filter_follows_the_thread_unread_set() {
    use crate::rooms::state::ThreadUnread;

    const THREADED: &str = "!threaded:b.c";
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": "s1",
            "rooms": { "join": { THREADED: {
                "state": { "events": [name_event("Threads")] },
                "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                "account_data": { "events": [] },
                "ephemeral": { "events": [] },
            } } }
        })))
        .mount(server.server())
        .await;
    client
        .sync_once(matrix_sdk::config::SyncSettings::default())
        .await
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let state = RoomsState::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    super::subscribe(ListSubscription::new(ListKey::RoomList, sink), &state, &ctx);

    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[THREADED])
        })
        .await;
        state.query.send_replace(RoomListQuery {
            filter: RoomListFilter::Unread,
            ..Default::default()
        });
        fold_until(&mut stream, &mut rows, |rows| ids(rows).is_empty()).await;

        let thread_unread = ThreadUnread {
            rows: Vec::new(),
            rooms: [RoomId::from(THREADED)].into_iter().collect(),
        };
        state.thread_unread.send_replace(Arc::new(thread_unread));
        fold_until(&mut stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[THREADED])
        })
        .await;

        state.thread_unread.send_replace(Arc::default());
        fold_until(&mut stream, &mut rows, |rows| ids(rows).is_empty()).await;
    })
    .await
    .expect("the Unread filter follows the thread-unread set within 5s");
}

/// Home hides the children of the joined spaces; a space scope lists only the children
/// of that space, from the `m.space.child` state the sync delivers.
#[tokio::test]
async fn space_scope_lists_the_space_children_only() {
    const WORK: &str = "!work:b.c";
    const CHAT: &str = "!chat:b.c";
    const LOOSE: &str = "!loose:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let create = json!({
        "type": "m.room.create",
        "event_id": "$create:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"type": "m.space"},
    });
    let child = json!({
        "type": "m.space.child",
        "event_id": "$child:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": CHAT,
        "content": {"via": ["b.c"]},
    });
    let response = sync_response_with_state(&[
        (WORK, vec![create, child]),
        (CHAT, vec![name_event("Chat")]),
        (LOOSE, vec![name_event("Loose")]),
    ]);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&response))
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));

    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;

    let ids = |list: &[RoomSummary]| list.iter().map(|room| room.id.clone()).collect::<Vec<_>>();
    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        // Home: the space itself and its child are hidden, the loose room is shown.
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(LOOSE)]
        })
        .await;
        let scope = SpaceScope::Space(RoomId::from(WORK));
        handler
            .handle(RoomsCmd::SetSpaceScope { scope }, &ctx)
            .await;
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(CHAT)]
        })
        .await;
    })
    .await
    .expect("the space scope lists its child within 5s");
}

/// A child synced into a space is listed by its scope and hidden from Home. A later sync
/// that empties the `m.space.child` state takes it out of the scope, and Home shows it.
/// Setting the scope it already has does not reset the list.
#[tokio::test]
async fn space_scope_follows_the_child_state_of_the_space() {
    const WORK: &str = "!work:b.c";
    const CHAT: &str = "!chat:b.c";
    const LOOSE: &str = "!loose:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let create = json!({
        "type": "m.room.create",
        "event_id": "$create:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"type": "m.space"},
    });
    let child = |content: serde_json::Value| {
        json!({
            "type": "m.space.child",
            "event_id": "$child:b.c",
            "sender": "@alice:b.c",
            "origin_server_ts": 1,
            "state_key": CHAT,
            "content": content,
        })
    };
    let response = |work_state: &[serde_json::Value]| {
        sync_response_with_state(&[
            (WORK, work_state.to_vec()),
            (CHAT, vec![name_event("Chat")]),
            (LOOSE, vec![name_event("Loose")]),
        ])
    };
    // Stage 0: no child; stage 1: CHAT linked into WORK; stage 2: the link emptied.
    let responses = [
        response(std::slice::from_ref(&create)),
        response(&[create.clone(), child(json!({"via": ["b.c"]}))]),
        response(&[create.clone(), child(json!({}))]),
    ];
    let stage = Arc::new(AtomicUsize::new(0));
    let answer = Arc::clone(&stage);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(move |_: &wiremock::Request| {
            let index = answer.load(Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(&responses[index])
        })
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));

    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;

    let ids = |list: &[RoomSummary]| list.iter().map(|room| room.id.clone()).collect::<Vec<_>>();
    let home = SpaceScope::Home {
        show_all_rooms: false,
    };
    let work = SpaceScope::Space(RoomId::from(WORK));
    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        // Home, no child yet: WORK is a space, so hidden; CHAT and LOOSE are listed.
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(CHAT), RoomId::from(LOOSE)]
        })
        .await;
        // The sync links CHAT into WORK: Home hides it.
        stage.store(1, Ordering::SeqCst);
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(LOOSE)]
        })
        .await;
        // The space scope lists the linked child.
        handler
            .handle(
                RoomsCmd::SetSpaceScope {
                    scope: work.clone(),
                },
                &ctx,
            )
            .await;
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(CHAT)]
        })
        .await;
        // The sync empties the link: the child leaves the space scope.
        stage.store(2, Ordering::SeqCst);
        fold_until(&mut stream, &mut list, |list| ids(list).is_empty()).await;
        // Home shows CHAT again.
        handler
            .handle(
                RoomsCmd::SetSpaceScope {
                    scope: home.clone(),
                },
                &ctx,
            )
            .await;
        fold_until(&mut stream, &mut list, |list| {
            ids(list) == [RoomId::from(CHAT), RoomId::from(LOOSE)]
        })
        .await;
    })
    .await
    .expect("the child state changes reach the list within 5s");

    // The scope it already has: no reset reaches the list. Ordinary room updates may still
    // arrive as single-item diffs, so only a reset or a clear counts as a refilter.
    handler
        .handle(RoomsCmd::SetSpaceScope { scope: home }, &ctx)
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Some(diff) = stream.try_next() {
        assert!(
            !matches!(diff, ListDiff::Reset(_) | ListDiff::Clear),
            "an equal scope reset the list: {diff:?}"
        );
    }
}

/// A room the account never opened still shows its unread messages: the server's notification
/// count is the badge until the SDK has cached the room's events.
#[tokio::test]
async fn unopened_room_shows_the_server_unread_count() {
    const GENERAL: &str = "!general:b.c";
    let mut sync = sync_response(&[(GENERAL, "General")]);
    // The counts sit at the top of the room (the wire type flattens them).
    sync["rooms"][GENERAL]["notification_count"] = json!(3);
    sync["rooms"][GENERAL]["highlight_count"] = json!(1);
    let mut list = SortList::with_syncs(vec![sync]).await;
    let mut rows = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(5),
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 1),
    )
    .await
    .expect("the room arrives within 5s");

    assert_eq!(rows[0].unread_count, 3);
    assert_eq!(rows[0].highlight_count, 1);
}

/// Alice's account data with the server's default push rules, which highlight a mention of her.
fn default_push_rules() -> serde_json::Value {
    let global = serde_json::to_value(matrix_sdk::ruma::push::Ruleset::server_default(
        matrix_sdk::ruma::user_id!("@alice:localhost"),
    ))
    .expect("the default rules serialize");
    json!({"type": "m.push_rules", "content": {"global": global}})
}

/// Bob's message `event_id` to alice, with a mention of her (a pill: `m.mentions`).
fn mention_of_alice(event_id: &str) -> serde_json::Value {
    json!({
        "type": "m.room.message",
        "event_id": event_id,
        "sender": "@bob:localhost",
        "origin_server_ts": 2000,
        "content": {
            "msgtype": "m.text",
            "body": "hello @alice",
            "m.mentions": {"user_ids": ["@alice:localhost"]},
        },
    })
}

/// The `m.room.member` state event of `user` joining the room, sent at 1000 ms.
fn join_event(event_id: &str, user: &str) -> serde_json::Value {
    json!({
        "type": "m.room.member",
        "event_id": event_id,
        "sender": user,
        "origin_server_ts": 1000,
        "state_key": user,
        "content": {"membership": "join"},
    })
}

/// A mention that the SDK counts client-side must also be the room's red badge: the badge and
/// the Mentions filter read the same count, so a green badge never hides a counted mention.
#[tokio::test]
async fn counted_mention_is_the_badge_highlight() {
    let server = MatrixMockServer::new().await;
    let user = matrix_sdk::ruma::user_id!("@alice:localhost").to_owned();
    let device: matrix_sdk::ruma::OwnedDeviceId = "DEVICEID".into();
    let client = server
        .client_builder()
        .logged_in_with_token("1234".to_owned(), user, device)
        .build()
        .await;
    // The SDK counts unread messages and mentions in its event cache, so it must be subscribed.
    client.event_cache().subscribe().unwrap();
    let state = vec![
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
        join_event("$bob-member", "@bob:localhost"),
        join_event("$alice-member", "@alice:localhost"),
    ];
    let (client, room) = joined_room_of(&server, client, state).await;

    // The push rules come first, in their own sync, so the mention is judged against them.
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s2", "account_data": {"events": [default_push_rules()]}}),
    )
    .await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s3", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": [mention_of_alice("$mention")], "limited": false, "prev_batch": "p1"},
        }}}}),
    )
    .await;

    // The SDK counts the mention in its event cache, which runs behind the sync: wait for it.
    let counted = tokio::time::timeout(Duration::from_secs(5), async {
        while room.num_unread_mentions() == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(counted.is_ok(), "the SDK counts the mention");
    assert_eq!(to_vm(&room).await.highlight_count, 1);
}

/// A plain message from bob, `event_id` at `ts`, for a burst of messages.
fn burst_message(event_id: &str, ts: u64) -> serde_json::Value {
    json!({
        "type": "m.room.message",
        "event_id": event_id,
        "sender": "@bob:localhost",
        "origin_server_ts": ts,
        "content": {"msgtype": "m.text", "body": "burst"},
    })
}

/// Ten messages from bob, each in its own sync, the fifth a pill of alice: the row after the last
/// one must count the ten and the mention, so the badge is the red mention count, not green.
#[tokio::test]
async fn burst_with_a_mention_is_a_red_badge() {
    let server = MatrixMockServer::new().await;
    let user = matrix_sdk::ruma::user_id!("@alice:localhost").to_owned();
    let device: matrix_sdk::ruma::OwnedDeviceId = "DEVICEID".into();
    let client = server
        .client_builder()
        .logged_in_with_token("1234".to_owned(), user, device)
        .build()
        .await;
    client.event_cache().subscribe().unwrap();
    let state = vec![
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
        join_event("$bob-member", "@bob:localhost"),
        join_event("$alice-member", "@alice:localhost"),
    ];
    let (client, room) = joined_room_of(&server, client, state).await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s2", "account_data": {"events": [default_push_rules()]}}),
    )
    .await;
    for index in 0..10u64 {
        let event_id = format!("$burst{index}");
        let event = if index == 4 {
            mention_of_alice(&event_id)
        } else {
            burst_message(&event_id, 2000 + index)
        };
        serve_sync(
            &server,
            &client,
            json!({"next_batch": format!("b{index}"), "rooms": {"join": {ROOM: {
                "state": {"events": []},
                "timeline": {"events": [event], "limited": false, "prev_batch": format!("p{index}")},
            }}}}),
        )
        .await;
    }

    // The SDK counts in its event cache, behind the syncs: wait for the ten and the mention.
    let counted = tokio::time::timeout(Duration::from_secs(5), async {
        while room.num_unread_messages() < 10 || room.num_unread_mentions() == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        counted.is_ok(),
        "the SDK counts the burst: {} messages, {} mentions",
        room.num_unread_messages(),
        room.num_unread_mentions(),
    );
    let row = to_vm(&room).await;
    assert_eq!(row.unread_count, 10);
    assert_eq!(row.highlight_count, 1);
}

/// The state of a room alice and bob joined, for the unread-count tests.
fn alice_and_bob_state() -> Vec<serde_json::Value> {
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
        join_event("$bob-member", "@bob:localhost"),
        join_event("$alice-member", "@alice:localhost"),
    ]
}

/// A client of `server` logged in as alice, with its event cache subscribed (the SDK counts
/// unread messages and mentions there, so it must be subscribed).
async fn event_cache_alice(server: &MatrixMockServer) -> Client {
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

/// On the first sync the timeline is a limited slice of the room (two events here), so the
/// SDK's client-side count only sees those two unread and their one mention, while the server
/// counts five unread and two highlights in all: the badge shows the server counts, not the
/// slice. One live message after that brings both sides up by one, and the badge follows.
#[tokio::test]
async fn loaded_slice_unread_count_shows_the_server_count() {
    let server = MatrixMockServer::new().await;
    let client = event_cache_alice(&server).await;
    let (client, room) = joined_room_of(&server, client, alice_and_bob_state()).await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s2", "account_data": {"events": [default_push_rules()]}}),
    )
    .await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s3", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": [mention_of_alice("$slice-mention"), burst_message("$slice-plain", 2001)], "limited": true, "prev_batch": "p-before-slice"},
            "unread_notifications": {"notification_count": 5, "highlight_count": 2},
        }}}}),
    )
    .await;

    // The event cache runs behind the sync: wait until it counted the two loaded events.
    let counted = tokio::time::timeout(Duration::from_secs(5), async {
        while room.num_unread_messages() < 2 || room.num_unread_mentions() == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        counted.is_ok(),
        "the SDK counts the loaded slice: {} messages, {} mentions",
        room.num_unread_messages(),
        room.num_unread_mentions(),
    );
    assert_eq!(
        room.unread_notification_counts().notification_count,
        5,
        "the server counts landed with the sync",
    );
    let row = to_vm(&room).await;
    assert_eq!(row.unread_count, 5);
    assert_eq!(row.highlight_count, 2);

    // One live message, counted by both sides.
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s4", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": [burst_message("$live", 2002)], "limited": false, "prev_batch": "p-slice"},
            "unread_notifications": {"notification_count": 6, "highlight_count": 2},
        }}}}),
    )
    .await;
    let counted = tokio::time::timeout(Duration::from_secs(5), async {
        while room.num_unread_messages() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        counted.is_ok(),
        "the SDK counts the live message: {} messages",
        room.num_unread_messages(),
    );
    let row = to_vm(&room).await;
    assert_eq!(row.unread_count, 6);
    assert_eq!(row.highlight_count, 2);
}

/// A muted room shows no badge number, however many unread the counts hold: the cached
/// user-defined notification mode zeroes both counts.
#[tokio::test]
async fn muted_room_unread_count_is_zero() {
    let server = MatrixMockServer::new().await;
    let client = event_cache_alice(&server).await;
    let (client, room) = joined_room_of(&server, client, alice_and_bob_state()).await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s2", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": [], "limited": false, "prev_batch": "p"},
            "unread_notifications": {"notification_count": 5, "highlight_count": 2},
        }}}}),
    )
    .await;

    let row = to_vm(&room).await;
    assert_eq!(row.unread_count, 5);
    assert_eq!(row.highlight_count, 2);

    room.update_cached_user_defined_notification_mode(
        matrix_sdk::notification_settings::RoomNotificationMode::Mute,
    );
    let row = to_vm(&room).await;
    assert_eq!(row.unread_count, 0);
    assert_eq!(row.highlight_count, 0);
}

/// An encrypted room's first sync loads one encrypted event while the server counts four
/// unread: the badge shows the server count, as Element does from the same server total, and
/// no highlight, which the server cannot see in encrypted content.
#[tokio::test]
async fn encrypted_room_unread_count_shows_the_server_count() {
    let server = MatrixMockServer::new().await;
    let client = event_cache_alice(&server).await;
    let mut state = alice_and_bob_state();
    state.insert(
        1,
        json!({
            "type": "m.room.encryption", "event_id": "$enc:b.c", "sender": "@bob:localhost",
            "origin_server_ts": 1000, "state_key": "",
            "content": {"algorithm": "m.megolm.v1.aes-sha2"},
        }),
    );
    let (client, room) = joined_room_of(&server, client, state).await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s2", "account_data": {"events": [default_push_rules()]}}),
    )
    .await;
    serve_sync(
        &server,
        &client,
        json!({"next_batch": "s3", "rooms": {"join": {ROOM: {
            "state": {"events": []},
            "timeline": {"events": [{
                "type": "m.room.encrypted", "event_id": "$encrypted-msg", "sender": "@bob:localhost",
                "origin_server_ts": 2000,
                "content": {
                    "algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "AAAA",
                    "device_id": "DEVICEID", "sender_key": "AAAA", "session_id": "",
                },
            }], "limited": true, "prev_batch": "p-before-slice"},
            "unread_notifications": {"notification_count": 4, "highlight_count": 0},
        }}}}),
    )
    .await;

    // The event cache runs behind the sync: wait until it counted the loaded encrypted event.
    let counted = tokio::time::timeout(Duration::from_secs(5), async {
        while room.num_unread_messages() == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(
        counted.is_ok(),
        "the SDK counts the loaded encrypted event: {} messages",
        room.num_unread_messages(),
    );
    let row = to_vm(&room).await;
    assert!(row.is_encrypted);
    assert_eq!(row.unread_count, 4);
    assert_eq!(row.highlight_count, 0);
}

/// `RoomListLoaded` comes from the sync lifecycle's `synced` flag: it fires once
/// the first sync response of the client lands.
#[tokio::test]
async fn room_list_loaded_fires_from_the_synced_flag() {
    const GENERAL: &str = "!general:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let response = sync_response(&[(GENERAL, "General")]);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&response))
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, mut events_rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));

    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;

    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut stream, &mut list, |list| list.len() == 1).await;
        loop {
            let event = events_rx
                .recv()
                .await
                .expect("the event channel stays open");
            if matches!(event, Event::Rooms(RoomsEvt::RoomListLoaded)) {
                break;
            }
        }
    })
    .await
    .expect("the room list loads within 5s");
}

/// A sync reset coalesced with its first response (the watcher observed only the new
/// answered generation, never the false in between) still announces `RoomListLoaded` again.
#[tokio::test]
async fn room_list_loaded_fires_after_a_coalesced_sync_reset() {
    const GENERAL: &str = "!general:b.c";
    let body = classic_body(
        json!({GENERAL: classic_joined(vec![classic_name(GENERAL, "General")], vec![])}),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 1).await;
        list.await_room_list_loaded().await;
    })
    .await
    .expect("the first RoomListLoaded fires within 5s");

    let generation = list.handler.state.synced.borrow().generation;
    list.handler
        .state
        .synced
        .send_replace(crate::rooms::Synced {
            answered: true,
            generation: generation + 1,
        });

    tokio::time::timeout(Duration::from_secs(5), list.await_room_list_loaded())
        .await
        .expect("RoomListLoaded fires again for the new generation");
}

/// The producer waits for a client when subscribed before login, lists its rooms
/// once it is set, and ends when the client goes away (the client-change rule
/// that replaces the old backend-replacement one).
#[tokio::test]
async fn producer_waits_for_the_client_and_ends_when_it_goes() {
    const GENERAL: &str = "!general:b.c";
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let response = sync_response(&[(GENERAL, "General")]);
    Mock::given(method("POST"))
        .and(path(
            "/_matrix/client/unstable/org.matrix.simplified_msc3575/sync",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&response))
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    // No client yet: the producer must wait for one instead of ending.
    let handler = RoomsHandler::default();
    let (sink, mut stream) = list_channel::<RoomSummary>(16);
    handler
        .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
        .await;
    ctx.set_client(Some(client));

    let mut list = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut stream, &mut list, |list| list.len() == 1).await;
    })
    .await
    .expect("the room arrives once the client is set");

    ctx.set_client(None);
    // Diffs already queued may still arrive; the stream must then end.
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        while stream.next().await.is_some() {}
    })
    .await;
    assert!(ended.is_ok(), "the stream ends when the client goes");
}

#[test]
fn membership_maps_all_states() {
    assert_eq!(membership_of(RoomState::Joined), Membership::Joined);
    assert_eq!(membership_of(RoomState::Invited), Membership::Invited);
    assert_eq!(membership_of(RoomState::Knocked), Membership::Knocked);
    assert_eq!(membership_of(RoomState::Left), Membership::Left);
    assert_eq!(membership_of(RoomState::Banned), Membership::Banned);
}

#[test]
fn preview_text_reads_messages_and_poll_questions_only() {
    let text = json!({
        "type": "m.room.message",
        "event_id": "$event:example.org",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "content": {"msgtype": "m.text", "body": "hello"}
    });
    let raw: Raw<AnySyncTimelineEvent> = Raw::new(&text).expect("raw").cast_unchecked();
    assert_eq!(preview_text(&raw), Some("hello".to_owned()));

    let poll = json!({
        "type": "org.matrix.msc3381.poll.start",
        "event_id": "$poll:example.org",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "content": {
            "org.matrix.msc3381.poll.start": {
                "question": {"org.matrix.msc1767.text": "Lunch?"},
                "kind": "org.matrix.msc3381.poll.disclosed",
                "max_selections": 1,
                "answers": [
                    {"id": "0", "org.matrix.msc1767.text": "Pizza"},
                    {"id": "1", "org.matrix.msc1767.text": "Soup"}
                ]
            },
            "org.matrix.msc1767.text": "Lunch?\n1. Pizza\n2. Soup"
        }
    });
    let raw: Raw<AnySyncTimelineEvent> = Raw::new(&poll).expect("raw").cast_unchecked();
    assert_eq!(preview_text(&raw), Some("Lunch?".to_owned()));

    let stable = json!({
        "type": "m.poll.start",
        "event_id": "$stable:example.org",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "content": {
            "m.poll": {
                "question": {"m.text": [{"body": "Dinner?"}]},
                "kind": "m.disclosed",
                "max_selections": 1,
                "answers": [
                    {"m.id": "0", "m.text": [{"body": "Pizza"}]},
                    {"m.id": "1", "m.text": [{"body": "Soup"}]}
                ]
            },
            "m.text": [{"body": "Dinner?\n1. Pizza\n2. Soup"}]
        }
    });
    let raw: Raw<AnySyncTimelineEvent> = Raw::new(&stable).expect("raw").cast_unchecked();
    assert_eq!(preview_text(&raw), Some("Dinner?".to_owned()));

    let state = json!({
        "type": "m.room.topic",
        "event_id": "$event:example.org",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"topic": "not a message"}
    });
    let raw: Raw<AnySyncTimelineEvent> = Raw::new(&state).expect("raw").cast_unchecked();
    assert_eq!(preview_text(&raw), None);
}

/// An edit (from Element Web, say) previews its new text, not the `* ` fallback body.
#[test]
fn preview_text_reads_the_new_content_of_an_edit() {
    let edit = json!({
        "type": "m.room.message",
        "event_id": "$edit:example.org",
        "sender": "@alice:example.org",
        "origin_server_ts": 2,
        "content": {
            "msgtype": "m.text",
            "body": "* hello again",
            "m.new_content": {"msgtype": "m.text", "body": "hello again"},
            "m.relates_to": {"rel_type": "m.replace", "event_id": "$event:example.org"}
        }
    });
    let raw: Raw<AnySyncTimelineEvent> = Raw::new(&edit).expect("raw").cast_unchecked();
    assert_eq!(preview_text(&raw), Some("hello again".to_owned()));
}

// Classic `/sync` backend (lane C5 of `plan/legacy-sync.md`): the same producer
// over a mock server without the simplified sliding sync feature, so sync
// detection picks the classic loop. Bodies are classic sync JSON; the staged
// answers come from `test_util::classic_sync::ClassicSync`.

/// An `m.room.name` state event of `room`, unique per room.
fn classic_name(room: &str, name: &str) -> serde_json::Value {
    let stem = room.trim_start_matches('!').replace([':', '.'], "_");
    json!({
        "type": "m.room.name",
        "event_id": format!("$name_{stem}:b.c"),
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"name": name},
    })
}

/// A state event of `kind` with `content` in `room`, unique per room and kind.
fn classic_state(room: &str, kind: &str, content: serde_json::Value) -> serde_json::Value {
    let stem = room.trim_start_matches('!').replace([':', '.'], "_");
    json!({
        "type": kind,
        "event_id": format!("${kind}_{stem}:b.c"),
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": content,
    })
}

/// A room account data event tagging the room (e.g. `m.favourite`).
fn classic_tag(tag: &str) -> serde_json::Value {
    json!({"type": "m.tag", "content": {"tags": {tag: {"order": 0.5}}}})
}

/// A joined-room fragment of a classic sync response.
fn classic_joined(
    state: Vec<serde_json::Value>,
    account: Vec<serde_json::Value>,
) -> serde_json::Value {
    json!({
        "state": {"events": state},
        "timeline": {"events": [], "limited": false, "prev_batch": "p"},
        "account_data": {"events": account},
        "ephemeral": {"events": []},
    })
}

/// A classic sync body from its join, invite and leave sections and the global
/// account data events.
fn classic_body(
    join: serde_json::Value,
    invite: serde_json::Value,
    leave: serde_json::Value,
    account: Vec<serde_json::Value>,
) -> serde_json::Value {
    json!({
        "rooms": {"join": join, "invite": invite, "leave": leave},
        "account_data": {"events": account},
    })
}

/// A subscribed room list fed by the classic backend through the real sync
/// lifecycle: subscribing starts the handler watcher, detection picks classic
/// (no sliding sync feature on the mock), and the producer reads the feed.
struct ClassicList {
    sync: test_util::classic_sync::ClassicSync,
    handler: RoomsHandler,
    ctx: CoreCtx,
    events_rx: broadcast::Receiver<Event>,
    stream: ListStream<RoomSummary>,
    _dir: tempfile::TempDir,
}

impl ClassicList {
    async fn with_bodies(bodies: Vec<serde_json::Value>) -> Self {
        let sync = test_util::classic_sync::ClassicSync::new(bodies).await;
        let client = sync.client().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, events_rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let handler = RoomsHandler::default();
        let (sink, stream) = list_channel::<RoomSummary>(16);
        handler
            .subscribe_list(ListSubscription::new(ListKey::RoomList, sink), &ctx)
            .await;
        Self {
            sync,
            handler,
            ctx,
            events_rx,
            stream,
            _dir: dir,
        }
    }

    async fn with_body(body: serde_json::Value) -> Self {
        Self::with_bodies(vec![body]).await
    }

    /// Answers the classic syncs from the `stage`-th body on.
    fn advance(&self, stage: usize) {
        self.sync.advance(stage);
    }

    /// Sets the category filter of the list.
    async fn set_filter(&self, filter: RoomListFilter) {
        self.handler
            .handle(
                RoomsCmd::SetRoomListQuery(RoomListQuery {
                    filter,
                    ..Default::default()
                }),
                &self.ctx,
            )
            .await;
    }

    /// Sets the space scope of the list.
    async fn set_scope(&self, scope: SpaceScope) {
        self.handler
            .handle(RoomsCmd::SetSpaceScope { scope }, &self.ctx)
            .await;
    }

    /// Asks for one more page of the list.
    async fn load_more(&self) {
        self.handler
            .handle(RoomsCmd::LoadMoreRooms, &self.ctx)
            .await;
    }

    /// Waits for `RoomListLoaded` on the event channel.
    async fn await_room_list_loaded(&mut self) {
        loop {
            match self.events_rx.recv().await {
                Ok(event) => {
                    if matches!(event, Event::Rooms(RoomsEvt::RoomListLoaded)) {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    panic!("the event channel closed before RoomListLoaded")
                }
            }
        }
    }
}

/// The row of `id` in `rows`.
fn row<'a>(rows: &'a [RoomSummary], id: &str) -> &'a RoomSummary {
    rows.iter()
        .find(|room| room.id == RoomId::from(id))
        .unwrap_or_else(|| panic!("room {id} is listed"))
}

/// Joined rooms of a classic sync response appear in the room list.
#[tokio::test]
async fn classic_joined_rooms_appear_in_room_list() {
    const ALPHA: &str = "!alpha:b.c";
    const BETA: &str = "!beta:b.c";
    let body = classic_body(
        json!({
            ALPHA: classic_joined(vec![classic_name(ALPHA, "Alpha Team")], vec![]),
            BETA: classic_joined(vec![classic_name(BETA, "Beta Team")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
    })
    .await
    .expect("the joined classic rooms arrive within 5s");

    assert_eq!(row(&rows, ALPHA).name, "Alpha Team");
    assert_eq!(row(&rows, ALPHA).membership, Membership::Joined);
    assert_eq!(row(&rows, BETA).name, "Beta Team");
    assert_eq!(row(&rows, BETA).membership, Membership::Joined);
}

/// A pending invite of a classic sync response appears in the room list.
#[tokio::test]
async fn classic_invite_appears_in_room_list() {
    const GROUP: &str = "!group:b.c";
    const INVITE: &str = "!invite:b.c";
    let body = classic_body(
        json!({GROUP: classic_joined(vec![classic_name(GROUP, "Group")], vec![])}),
        json!({INVITE: {"invite_state": {"events": [classic_name(INVITE, "Invited Room")]}}}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
    })
    .await
    .expect("the classic invite arrives within 5s");

    let invite = row(&rows, INVITE);
    assert_eq!(invite.name, "Invited Room");
    assert_eq!(invite.membership, Membership::Invited);
}

/// The People filter of a classic-fed list keeps only the `m.direct` room.
#[tokio::test]
async fn classic_people_filter_keeps_direct_rooms_only() {
    const BOB: &str = "!bob:b.c";
    const GROUP: &str = "!group:b.c";
    let body = classic_body(
        json!({
            BOB: classic_joined(vec![classic_name(BOB, "Bob")], vec![]),
            GROUP: classic_joined(vec![classic_name(GROUP, "Group")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![json!({"type": "m.direct", "content": {"@bob:b.c": [BOB]}})],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        // The DM flag is read from the account data the classic sync delivered.
        fold_until(&mut list.stream, &mut rows, |rows| row(rows, BOB).is_dm).await;
        list.set_filter(RoomListFilter::People).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[BOB])
        })
        .await;
    })
    .await
    .expect("the DM filter applies within 5s");

    assert!(rows[0].is_dm);
}

/// A classic DM without a room avatar falls back to the other member's avatar, as Element
/// does; a group room with the same member does not.
#[tokio::test]
async fn classic_dm_avatar_falls_back_to_the_other_member() {
    const DM: &str = "!dm:b.c";
    const GROUP: &str = "!group:b.c";
    let member = |room: &str, user: &str, name: &str, avatar: Option<&str>| {
        let stem = room.trim_start_matches('!').replace([':', '.'], "_");
        let who = user.trim_start_matches('@').replace([':', '.'], "_");
        json!({
            "type": "m.room.member",
            "event_id": format!("$member_{who}_{stem}:b.c"),
            "sender": user,
            "origin_server_ts": 1,
            "state_key": user,
            "content": {
                "membership": "join",
                "displayname": name,
                "avatar_url": avatar,
            },
        })
    };
    let joined = |hero: &str, state: Vec<serde_json::Value>| {
        json!({
            "state": {"events": state},
            "timeline": {"events": [], "limited": false, "prev_batch": "p"},
            "summary": {
                "m.heroes": [hero],
                "m.joined_member_count": 2,
                "m.invited_member_count": 0,
            },
            "account_data": {"events": []},
            "ephemeral": {"events": []},
        })
    };
    let body = classic_body(
        json!({
            DM: joined("@bob:b.c", vec![
                member(DM, "@bob:b.c", "Bob", Some("mxc://b.c/bob")),
                member(DM, "@alice:localhost", "Alice", None),
            ]),
            GROUP: joined("@bob:b.c", vec![
                classic_name(GROUP, "Group"),
                member(GROUP, "@bob:b.c", "Bob", Some("mxc://b.c/bob")),
                member(GROUP, "@alice:localhost", "Alice", None),
            ]),
        }),
        json!({}),
        json!({}),
        vec![json!({"type": "m.direct", "content": {"@bob:b.c": [DM]}})],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            row(rows, DM).is_dm && row(rows, DM).avatar.is_some()
        })
        .await;
    })
    .await
    .expect("the DM avatar arrives within 5s");

    assert_eq!(row(&rows, DM).avatar, Some(MxcUri::from("mxc://b.c/bob")));
    assert_eq!(row(&rows, GROUP).avatar, None);
}

/// The Favourites filter of a classic-fed list keeps only the `m.favourite` room.
#[tokio::test]
async fn classic_favourites_filter_keeps_favourite_rooms_only() {
    const STAR: &str = "!star:b.c";
    const PLAIN: &str = "!plain:b.c";
    let body = classic_body(
        json!({
            STAR: classic_joined(
                vec![classic_name(STAR, "Star")],
                vec![classic_tag("m.favourite")],
            ),
            PLAIN: classic_joined(vec![classic_name(PLAIN, "Plain")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            row(rows, STAR).is_favourite
        })
        .await;
        list.set_filter(RoomListFilter::Favourites).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[STAR])
        })
        .await;
    })
    .await
    .expect("the favourites filter applies within 5s");

    assert!(rows[0].is_favourite);
}

/// The Low priority filter of a classic-fed list keeps only the `m.lowpriority` room.
#[tokio::test]
async fn classic_low_priority_filter_keeps_low_priority_rooms_only() {
    const QUIET: &str = "!quiet:b.c";
    const PLAIN: &str = "!plain:b.c";
    let body = classic_body(
        json!({
            QUIET: classic_joined(
                vec![classic_name(QUIET, "Quiet")],
                vec![classic_tag("m.lowpriority")],
            ),
            PLAIN: classic_joined(vec![classic_name(PLAIN, "Plain")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            row(rows, QUIET).is_low_priority
        })
        .await;
        list.set_filter(RoomListFilter::LowPriority).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[QUIET])
        })
        .await;
    })
    .await
    .expect("the low priority filter applies within 5s");

    assert!(rows[0].is_low_priority);
}

/// The server unread counts of a classic sync response reach the room summary
/// of a room the account never opened.
#[tokio::test]
async fn classic_server_unread_counts_reach_room_summary() {
    const GENERAL: &str = "!general:b.c";
    let mut general = classic_joined(vec![classic_name(GENERAL, "General")], vec![]);
    general["unread_notifications"] = json!({"notification_count": 3, "highlight_count": 1});
    let body = classic_body(json!({GENERAL: general}), json!({}), json!({}), vec![]);
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| {
            rows.len() == 1 && rows[0].unread_count == 3 && rows[0].highlight_count == 1
        })
        .await;
    })
    .await
    .expect("the classic unread counts arrive within 5s");

    assert_eq!(rows[0].unread_count, 3);
    assert_eq!(rows[0].highlight_count, 1);
}

/// Thread notifications in a classic sync response do not make the room badge:
/// the room's main timeline is read (a `main`-threaded receipt on its latest
/// event), so its unread count is zero even though the server reports unread
/// thread notifications separately.
#[tokio::test]
async fn classic_read_main_timeline_is_no_badge_with_thread_notifications() {
    const GENERAL: &str = "!general:b.c";
    let mut general = classic_joined(vec![classic_name(GENERAL, "General")], vec![]);
    general["timeline"] = json!({
        "events": [{
            "type": "m.room.message",
            "event_id": "$main:b.c",
            "sender": "@bob:b.c",
            "origin_server_ts": 1000,
            "content": {"msgtype": "m.text", "body": "hello"},
        }],
        "limited": false,
        "prev_batch": "p",
    });
    general["ephemeral"] = json!({
        "events": [{
            "type": "m.receipt",
            "content": {
                "$main:b.c": {
                    "m.read": {
                        "@example:localhost": {"ts": 2000, "thread_id": "main"}
                    }
                }
            }
        }],
    });
    general["unread_notifications"] = json!({"notification_count": 0, "highlight_count": 0});
    general["unread_thread_notifications"] = json!({
        "$thread:b.c": {"notification_count": 5, "highlight_count": 2}
    });
    let body = classic_body(json!({GENERAL: general}), json!({}), json!({}), vec![]);
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 1).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            rows[0].unread_count == 0 && rows[0].highlight_count == 0
        })
        .await;
    })
    .await
    .expect("the room arrives within 5s");

    assert_eq!(rows[0].unread_count, 0);
    assert_eq!(rows[0].highlight_count, 0);
}

/// A `m.push_rules` event muting `room`: an enabled override rule matching
/// the room with no notify action, which the SDK maps to `Mute`.
fn classic_push_rules_mute(room: &str) -> serde_json::Value {
    json!({
        "type": "m.push_rules",
        "content": {"global": {
            "override": [{
                "rule_id": room,
                "default": false,
                "enabled": true,
                "conditions": [{"kind": "event_match", "key": "room_id", "pattern": room}],
                "actions": [],
            }],
            "content": [],
            "sender": [],
            "underride": [],
            "room": [],
        }},
    })
}

/// A `m.push_rules` event with no rules at all: the mute of
/// `classic_push_rules_mute` is gone.
fn classic_push_rules_empty() -> serde_json::Value {
    json!({
        "type": "m.push_rules",
        "content": {"global": {
            "override": [],
            "content": [],
            "sender": [],
            "underride": [],
            "room": [],
        }},
    })
}

/// A push rules change in classic mode zeroes the badge of the muted room
/// and unmuting brings the server counts back, even though the room itself
/// is not part of those sync responses.
#[tokio::test]
async fn classic_muted_room_badge_clears_on_push_rules_and_returns_on_unmute() {
    const GENERAL: &str = "!general:b.c";
    let mut general = classic_joined(vec![classic_name(GENERAL, "General")], vec![]);
    general["unread_notifications"] = json!({"notification_count": 3, "highlight_count": 1});
    let joined = classic_body(json!({GENERAL: general}), json!({}), json!({}), vec![]);
    let muted = classic_body(
        json!({}),
        json!({}),
        json!({}),
        vec![classic_push_rules_mute(GENERAL)],
    );
    let unmuted = classic_body(
        json!({}),
        json!({}),
        json!({}),
        vec![classic_push_rules_empty()],
    );
    let mut list = ClassicList::with_bodies(vec![joined, muted, unmuted]).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| {
            rows.len() == 1 && rows[0].unread_count == 3 && rows[0].highlight_count == 1
        })
        .await;
        list.advance(1);
        fold_until(&mut list.stream, &mut rows, |rows| {
            rows.len() == 1 && rows[0].unread_count == 0 && rows[0].highlight_count == 0
        })
        .await;
        list.advance(2);
        fold_until(&mut list.stream, &mut rows, |rows| {
            rows.len() == 1 && rows[0].unread_count == 3 && rows[0].highlight_count == 1
        })
        .await;
    })
    .await
    .expect("the classic muted badge clears and returns within 5s");

    assert_eq!(rows[0].unread_count, 3);
    assert_eq!(rows[0].highlight_count, 1);
}

/// More than one page of classic rooms: only the first page shows until
/// `LoadMoreRooms` asks for the next one.
#[tokio::test]
async fn classic_more_than_50_rooms_pages_with_load_more_rooms() {
    const TOTAL: usize = 55;
    let mut join = serde_json::Map::new();
    for index in 0..TOTAL {
        let id = format!("!room{index:02}:b.c");
        let name = format!("Room {index:02}");
        join.insert(
            id.clone(),
            classic_joined(vec![classic_name(&id, &name)], vec![]),
        );
    }
    let body = classic_body(
        serde_json::Value::Object(join),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 50).await;
    })
    .await
    .expect("the first classic page arrives within 5s");

    // Nothing more arrives on its own: the rest waits for LoadMoreRooms.
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Some(diff) = list.stream.try_next() {
        diff.apply(&mut rows).expect("diff applies to the list");
    }
    assert_eq!(
        rows.len(),
        50,
        "rooms beyond the first page are not shown yet"
    );

    tokio::time::timeout(Duration::from_secs(5), async {
        list.load_more().await;
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == TOTAL).await;
    })
    .await
    .expect("the second classic page arrives within 5s");
}

/// `RoomListLoaded` fires after the first classic sync response.
#[tokio::test]
async fn classic_room_list_loaded_after_first_classic_response() {
    const GENERAL: &str = "!general:b.c";
    let body = classic_body(
        json!({GENERAL: classic_joined(vec![classic_name(GENERAL, "General")], vec![])}),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 1).await;
        list.await_room_list_loaded().await;
    })
    .await
    .expect("RoomListLoaded fires after the first classic response");
}

/// A room that leaves moves to the leave section of the next classic sync and
/// disappears from the room list.
#[tokio::test]
async fn classic_room_leaving_disappears_from_room_list() {
    const STAY: &str = "!stay:b.c";
    const GONE: &str = "!gone:b.c";
    let joined_both = classic_body(
        json!({
            STAY: classic_joined(vec![classic_name(STAY, "Stay")], vec![]),
            GONE: classic_joined(vec![classic_name(GONE, "Gone")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![],
    );
    // The mock client's own user is `@example:localhost` (the SDK test default).
    let own_leave = json!({
        "type": "m.room.member",
        "event_id": "$own-leave:b.c",
        "sender": "@example:localhost",
        "origin_server_ts": 10,
        "state_key": "@example:localhost",
        "content": {"membership": "leave"},
    });
    let gone_left = classic_body(
        json!({STAY: classic_joined(vec![classic_name(STAY, "Stay")], vec![])}),
        json!({}),
        json!({GONE: {
            "state": {"events": [classic_name(GONE, "Gone")]},
            "timeline": {"events": [own_leave], "limited": false, "prev_batch": "p"},
        }}),
        vec![],
    );
    let mut list = ClassicList::with_bodies(vec![joined_both, gone_left]).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        fold_until(&mut list.stream, &mut rows, |rows| rows.len() == 2).await;
        list.advance(1);
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[STAY])
        })
        .await;
    })
    .await
    .expect("the left classic room disappears within 5s");
}

/// Home hides the children of the joined space and a space scope lists only
/// its children, from the `m.space.child` state a classic sync delivers.
#[tokio::test]
async fn classic_space_scope_lists_the_space_children_only() {
    const WORK: &str = "!work:b.c";
    const CHAT: &str = "!chat:b.c";
    const LOOSE: &str = "!loose:b.c";
    let child = json!({
        "type": "m.space.child",
        "event_id": "$child:b.c",
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": CHAT,
        "content": {"via": ["b.c"]},
    });
    let body = classic_body(
        json!({
            WORK: classic_joined(vec![
                classic_state(WORK, "m.room.create", json!({"type": "m.space", "creator": "@alice:b.c"})),
                classic_name(WORK, "Work"),
                child,
            ], vec![]),
            CHAT: classic_joined(vec![classic_name(CHAT, "Chat")], vec![]),
            LOOSE: classic_joined(vec![classic_name(LOOSE, "Loose")], vec![]),
        }),
        json!({}),
        json!({}),
        vec![],
    );
    let mut list = ClassicList::with_body(body).await;
    let mut rows = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        // Home: the space itself and its child are hidden, the loose room is shown.
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[LOOSE])
        })
        .await;
        list.set_scope(SpaceScope::Space(RoomId::from(WORK))).await;
        fold_until(&mut list.stream, &mut rows, |rows| {
            ids(rows) == room_ids(&[CHAT])
        })
        .await;
    })
    .await
    .expect("the classic space scope lists its child within 5s");
}
