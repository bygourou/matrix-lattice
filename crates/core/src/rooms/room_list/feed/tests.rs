use std::collections::HashSet;
use std::pin::Pin;
use std::time::Duration;

use eyeball_im::{Vector, VectorDiff};
use futures_util::{Stream, StreamExt};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::{Client, RoomState};
use matrix_sdk_ui::room_list_service::RoomListItem;
use matrix_sdk_ui::room_list_service::filters::{
    BoxedFilterFn, new_filter_invite, new_filter_joined, new_filter_non_left,
};
use serde_json::{Value, json};

use super::{PAGE_SIZE, RoomFeed};
use crate::calls::test_support::serve_sync;

type FeedStream = Pin<Box<dyn Stream<Item = Vec<VectorDiff<RoomListItem>>> + Send>>;

/// A filter that keeps every room (the SDK's `new_filter_none` keeps none).
fn pass_all() -> BoxedFilterFn {
    Box::new(|_: &RoomListItem| true)
}

/// An `m.room.name` state event for `room`: the only place the SDK reads a name from.
fn name_event(room: &str, name: &str) -> Value {
    let suffix: String = room.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    json!({
        "type": "m.room.name",
        "event_id": format!("$name{suffix}"),
        "sender": "@alice:b.c",
        "origin_server_ts": 1,
        "state_key": "",
        "content": {"name": name},
    })
}

/// A plain `m.room.message` timeline event at `ts`.
fn message(event_id: &str, ts: u64) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": event_id,
        "sender": "@bob:b.c",
        "origin_server_ts": ts,
        "content": {"msgtype": "m.text", "body": "hello"},
    })
}

/// A joined room of a classic sync body: a name (when given) and `timeline` events.
fn joined(room: &str, name: Option<&str>, timeline: Vec<Value>) -> Value {
    let state = match name {
        Some(name) => vec![name_event(room, name)],
        None => Vec::new(),
    };
    json!({
        "state": {"events": state},
        "timeline": {"events": timeline, "limited": false, "prev_batch": "p"},
        "account_data": {"events": []},
        "ephemeral": {"events": []},
    })
}

/// A sync body with the three membership sections used by the fixtures.
fn sync_body(next_batch: &str, join: Value, invite: Value, leave: Value) -> Value {
    json!({
        "next_batch": next_batch,
        "rooms": {"join": join, "invite": invite, "leave": leave},
    })
}

/// A feed over a mock client, with the batches applied to `list` as they arrive.
struct Feed {
    server: MatrixMockServer,
    client: Client,
    controller: RoomFeed,
    stream: FeedStream,
    list: Vector<RoomListItem>,
}

impl Feed {
    async fn new() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        // The event cache is what feeds the rooms' latest events during a sync,
        // as the app's neutral setup subscribes it before any backend starts.
        client.event_cache().subscribe().unwrap();
        let (controller, stream) = RoomFeed::new(&client);
        Self {
            server,
            client,
            controller,
            stream: Box::pin(stream),
            list: Vector::new(),
        }
    }

    /// Runs one sync of `body`, then the rows it adds are read from the stream.
    async fn sync(&self, body: Value) {
        serve_sync(&self.server, &self.client, body).await;
    }

    /// The next batch of the stream, applied to the list.
    async fn next_batch(&mut self) -> Vec<VectorDiff<RoomListItem>> {
        let batch = tokio::time::timeout(Duration::from_secs(5), self.stream.next())
            .await
            .expect("a batch arrives within 5s")
            .expect("the feed stream ended early");
        for diff in &batch {
            diff.clone().apply(&mut self.list);
        }
        batch
    }

    /// Applies batches until `done` holds for the list, returning them in order.
    async fn until_recording(
        &mut self,
        done: impl Fn(&Vector<RoomListItem>) -> bool,
    ) -> Vec<Vec<VectorDiff<RoomListItem>>> {
        let mut batches = Vec::new();
        while !done(&self.list) {
            batches.push(self.next_batch().await);
        }
        batches
    }

    /// Applies batches until `done` holds for the list.
    async fn until(&mut self, done: impl Fn(&Vector<RoomListItem>) -> bool) {
        self.until_recording(done).await;
    }

    /// The room IDs of the list, in order.
    fn ids(&self) -> Vec<String> {
        self.list
            .iter()
            .map(|room| room.room_id().to_string())
            .collect()
    }
}

/// The room IDs of `ids`, as strings.
fn room_ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

/// Rooms arriving via a sync appear in the list under the filter set before them.
#[tokio::test]
async fn rooms_arriving_via_sync_appear_in_the_list() {
    let mut feed = Feed::new().await;
    assert!(feed.controller.set_filter(pass_all()));
    // The first batch is the reset of the (still empty) list.
    let first = feed.next_batch().await;
    assert!(matches!(first.as_slice(), [VectorDiff::Reset { values }] if values.is_empty()));

    feed.sync(sync_body(
        "s1",
        json!({
            "!a:b.c": joined("!a:b.c", Some("Alpha"), vec![message("$a1", 100)]),
            "!b:b.c": joined("!b:b.c", Some("Bravo"), vec![message("$b1", 200)]),
        }),
        json!({}),
        json!({}),
    ))
    .await;
    feed.until(|list| list.len() == 2).await;

    let mut ids = feed.ids();
    ids.sort();
    assert_eq!(ids, room_ids(&["!a:b.c", "!b:b.c"]));
}

/// A filter change resets the list with the rooms of the new filter.
#[tokio::test]
async fn filter_change_resets_the_list_with_the_new_filter() {
    let mut feed = Feed::new().await;
    feed.sync(sync_body(
        "s1",
        json!({
            "!a:b.c": joined("!a:b.c", Some("Alpha"), vec![]),
            "!b:b.c": joined("!b:b.c", Some("Bravo"), vec![]),
        }),
        json!({}),
        json!({}),
    ))
    .await;
    assert!(feed.controller.set_filter(pass_all()));
    feed.until(|list| list.len() == 2).await;

    assert!(feed.controller.set_filter(Box::new(new_filter_invite())));
    let batch = feed.next_batch().await;
    assert!(matches!(batch.as_slice(), [VectorDiff::Reset { values }] if values.is_empty()));
    assert!(feed.list.is_empty());

    assert!(feed.controller.set_filter(Box::new(new_filter_joined())));
    let batch = feed.next_batch().await;
    assert!(matches!(batch.as_slice(), [VectorDiff::Reset { .. }]));
    assert_eq!(feed.list.len(), 2);
}

/// The order is the SDK's: newest latest event first, then by name, and the
/// rooms without a latest event last.
#[tokio::test]
async fn sort_orders_by_latest_event_then_name() {
    let mut feed = Feed::new().await;
    feed.sync(sync_body(
        "s1",
        json!({
            "!c:b.c": joined("!c:b.c", Some("charlie"), vec![message("$c1", 100)]),
            "!a:b.c": joined("!a:b.c", Some("zulu"), vec![message("$a1", 300)]),
            "!b:b.c": joined("!b:b.c", Some("alpha"), vec![message("$b1", 300)]),
            "!d:b.c": joined("!d:b.c", Some("delta"), vec![]),
        }),
        json!({}),
        json!({}),
    ))
    .await;
    assert!(feed.controller.set_filter(pass_all()));
    feed.until(|list| list.len() == 4).await;

    // `!b` and `!a` share the newest event: the name breaks the tie. `!d` has
    // no latest event and comes last, whatever its name.
    assert_eq!(
        feed.ids(),
        room_ids(&["!b:b.c", "!a:b.c", "!c:b.c", "!d:b.c"])
    );
}

/// A notable update (a new message in a room) moves that room to the front.
#[tokio::test]
async fn notable_update_moves_the_updated_room_first() {
    let mut feed = Feed::new().await;
    feed.sync(sync_body(
        "s1",
        json!({
            "!a:b.c": joined("!a:b.c", Some("Alpha"), vec![message("$a1", 100)]),
            "!b:b.c": joined("!b:b.c", Some("Bravo"), vec![message("$b1", 200)]),
        }),
        json!({}),
        json!({}),
    ))
    .await;
    assert!(feed.controller.set_filter(pass_all()));
    feed.until(|list| list.len() == 2).await;
    assert_eq!(feed.ids(), room_ids(&["!b:b.c", "!a:b.c"]));

    // A newer message lands in `!a` only.
    feed.sync(sync_body(
        "s2",
        json!({
            "!a:b.c": joined("!a:b.c", None, vec![message("$a2", 300)]),
        }),
        json!({}),
        json!({}),
    ))
    .await;
    feed.until(|list| {
        list.iter()
            .map(|room| room.room_id().as_str())
            .collect::<Vec<_>>()
            == ["!a:b.c", "!b:b.c"]
    })
    .await;
    assert_eq!(feed.ids(), room_ids(&["!a:b.c", "!b:b.c"]));
}

/// Paging past one page shows the next rooms, counted on the local rooms, and
/// resetting the pages truncates the list back to the first page.
#[tokio::test]
async fn paging_past_one_page_then_reset_shows_the_first_page() {
    let mut feed = Feed::new().await;
    let total = PAGE_SIZE + 10;
    let mut join = serde_json::Map::new();
    let mut all = Vec::new();
    for index in 0..total {
        let id = format!("!r{index:02}:b.c");
        join.insert(
            id.clone(),
            joined(&id, Some(&format!("Room {index:02}")), vec![]),
        );
        all.push(id);
    }
    feed.sync(sync_body("s1", Value::Object(join), json!({}), json!({})))
        .await;
    assert!(feed.controller.set_filter(pass_all()));
    feed.until(|list| list.len() == PAGE_SIZE).await;
    let first_page = feed.ids();
    assert_eq!(first_page.len(), PAGE_SIZE);

    feed.controller.add_one_page();
    feed.until(|list| list.len() == total).await;
    let mut ids = feed.ids();
    assert_eq!(ids.len(), total);
    // The first page is a prefix of the grown list.
    assert_eq!(&ids[..PAGE_SIZE], first_page.as_slice());
    ids.sort();
    let mut expected = all;
    expected.sort();
    assert_eq!(ids, expected);

    feed.controller.reset_to_one_page();
    let batches = feed.until_recording(|list| list.len() == PAGE_SIZE).await;
    assert!(
        batches
            .iter()
            .flatten()
            .any(|diff| matches!(diff, VectorDiff::Truncate { length } if *length == PAGE_SIZE)),
        "resetting the pages truncates the list"
    );
    assert_eq!(feed.ids(), first_page);
}

/// A page asked for between `set_filter` and the restarted pipeline reporting its
/// count must grow the limit, not be judged against the previous filter's count
/// (here exactly one page) and lost.
#[tokio::test]
async fn page_asked_for_during_a_filter_restart_is_not_lost() {
    let mut feed = Feed::new().await;
    let total = PAGE_SIZE + 10;
    let mut join = serde_json::Map::new();
    let mut all = Vec::new();
    for index in 0..total {
        let id = format!("!r{index:02}:b.c");
        join.insert(
            id.clone(),
            joined(&id, Some(&format!("Room {index:02}")), vec![]),
        );
        all.push(id);
    }
    feed.sync(sync_body("s1", Value::Object(join), json!({}), json!({})))
        .await;
    // The first filter keeps exactly one page of rooms.
    let first_page: HashSet<String> = all[..PAGE_SIZE].iter().cloned().collect();
    let first_filter: BoxedFilterFn =
        Box::new(move |room: &RoomListItem| first_page.contains(room.room_id().as_str()));
    assert!(feed.controller.set_filter(first_filter));
    feed.until(|list| list.len() == PAGE_SIZE).await;

    assert!(feed.controller.set_filter(pass_all()));
    // No await since `set_filter`: the restarted pipeline has not reported yet.
    feed.controller.add_one_page();
    feed.until(|list| list.len() == total).await;
}

/// Invites and left rooms are in the list like in `RoomListService`'s: the
/// filter decides, `new_filter_non_left` hides the left room and keeps the invite.
#[tokio::test]
async fn invites_and_left_rooms_follow_the_filter() {
    let mut feed = Feed::new().await;
    feed.sync(sync_body(
        "s1",
        json!({
            "!a:b.c": joined("!a:b.c", Some("Alpha"), vec![]),
        }),
        json!({
            "!i:b.c": {"invite_state": {"events": [name_event("!i:b.c", "Invited")]}},
        }),
        json!({
            "!l:b.c": {
                "state": {"events": [name_event("!l:b.c", "Left")]},
                "timeline": {"events": [], "limited": false, "prev_batch": "p"},
            },
        }),
    ))
    .await;
    assert!(feed.controller.set_filter(pass_all()));
    feed.until(|list| list.len() == 3).await;
    let state_of = |id: &str| {
        feed.list
            .iter()
            .find(|room| room.room_id().as_str() == id)
            .map(|room| room.state())
    };
    assert_eq!(state_of("!a:b.c"), Some(RoomState::Joined));
    assert_eq!(state_of("!i:b.c"), Some(RoomState::Invited));
    assert_eq!(state_of("!l:b.c"), Some(RoomState::Left));

    assert!(feed.controller.set_filter(Box::new(new_filter_non_left())));
    let batch = feed.next_batch().await;
    assert!(matches!(batch.as_slice(), [VectorDiff::Reset { .. }]));
    let mut ids = feed.ids();
    ids.sort();
    assert_eq!(ids, room_ids(&["!a:b.c", "!i:b.c"]));

    assert!(feed.controller.set_filter(Box::new(new_filter_invite())));
    feed.next_batch().await;
    assert_eq!(feed.ids(), room_ids(&["!i:b.c"]));
}

/// Once the stream is dropped, `set_filter` reports it has no effect.
#[tokio::test]
async fn set_filter_returns_false_after_the_stream_is_dropped() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let (controller, stream) = RoomFeed::new(&client);
    drop(stream);

    let failed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if !controller.set_filter(pass_all()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        failed.is_ok(),
        "set_filter eventually reports the dropped stream"
    );
}
