//! 2.2 Room list: the `ListKey::RoomList` producer over the SDK's "all rooms" list.

use std::pin::pin;
use std::sync::Arc;

use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, Room, RoomState};
use matrix_sdk_base::latest_event::LatestEventValue;
use matrix_sdk_ui::room_list_service::{RoomListItem, RoomListLoadingState};
use matrix_sdk_ui::sync_service::SyncService;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{Notify, watch};

use super::RoomsState;
use super::error::RoomsError;
use super::filters::build_filter;
use super::spaces::{scope_filter, space_children, space_children_keeping};
use crate::api::rooms::{Membership, RoomListQuery, RoomSummary, RoomsEvt, SpaceScope};
use crate::api::{
    Area, Event, ListDiff, ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState,
};
use crate::ctx::CoreCtx;

/// Rooms shown per page (initial window, then one page per `LoadMoreRooms`).
const PAGE_SIZE: usize = 50;

/// Serves `ListKey::RoomList`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(sub: ListSubscription, state: &RoomsState, ctx: &CoreCtx) {
    let sink = match sub.into_sink::<RoomSummary>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::error!(key = ?sub.key, "room list subscribed with a sink of another type");
            return;
        }
    };
    let producer = produce(
        sink,
        state.sync.subscribe(),
        state.query.subscribe(),
        state.scope.subscribe(),
        Arc::clone(&state.more_rooms),
        ctx.clone(),
    );
    ctx.lists().spawn(ListKey::RoomList, producer);
}

/// The room list producer: waits for the sync service, then pushes the all-rooms list
/// into `sink` until the sink closes, the sync service is cleared, or the query stream ends.
async fn produce(
    mut sink: ListSink<RoomSummary>,
    mut sync_rx: watch::Receiver<Option<Arc<SyncService>>>,
    mut query_rx: watch::Receiver<RoomListQuery>,
    mut scope_rx: watch::Receiver<SpaceScope>,
    more_rooms: Arc<Notify>,
    ctx: CoreCtx,
) {
    // Holding the service keeps the sync running for as long as the list lives.
    let service = loop {
        let current = sync_rx.borrow_and_update().clone();
        if let Some(service) = current {
            break service;
        }
        if sync_rx.changed().await.is_err() {
            return;
        }
    };

    let room_list = match service.room_list_service().all_rooms().await {
        Ok(room_list) => room_list,
        Err(err) => {
            tracing::error!(%err, "room list: all_rooms failed");
            ctx.error(Area::Rooms, None, RoomsError::Sdk(err.to_string()).kind());
            return;
        }
    };

    let mut loading = room_list.loading_state();
    let (entries, controller) = room_list.entries_with_dynamic_adapters(PAGE_SIZE);
    let mut entries = pin!(entries);

    // Subscribed before priming, so no update of a room gets lost in between.
    let client = service.room_list_service().client().clone();
    let mut notable = client.room_info_notable_update_receiver();
    // Subscribed before reading the space children, so no space update gets lost either.
    let mut room_updates = client.subscribe_to_all_room_updates();

    // Empty initial list until the first real reset.
    if sink.reset(Vec::new()).await == SinkState::Closed {
        return;
    }
    // The text filter drops rooms without a cached name, and the SDK does not re-run the
    // filter when a name gets cached later. So every room gets its name before the filter
    // is set: rooms the filter rejects never reach a batch, so batches alone cannot prime them.
    prime_all(&client).await;
    // The scope reads the children of the joined spaces, which change with room updates.
    let mut children = space_children(&client).await;
    let mut scope = scope_rx.borrow_and_update().clone();
    let mut scope_rule = scope_filter(&scope, &children);
    controller.set_filter(build_filter(&query_rx.borrow_and_update(), &scope_rule));

    let mut snapshot: Vec<RoomSummary> = Vec::new();
    let mut loaded_done = false;
    loop {
        tokio::select! {
            batch = entries.next() => {
                let Some(batch) = batch else { return };
                prime_batch(&batch).await;
                let diffs = batch_to_diffs(batch, |room| to_vm(&room), &mut snapshot);
                if !send_batch(&mut sink, &snapshot, diffs).await {
                    return;
                }
            }
            changed = query_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                controller.set_filter(build_filter(&query_rx.borrow_and_update(), &scope_rule));
            }
            changed = scope_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                scope = scope_rx.borrow_and_update().clone();
                scope_rule = scope_filter(&scope, &children);
                // Marks a pending query change as seen, so the query arm does not refilter it.
                controller.set_filter(build_filter(&query_rx.borrow_and_update(), &scope_rule));
            }
            update = room_updates.recv() => {
                // The children of a joined space come from its state, so a room update that
                // touches a space (or a room we knew as one) re-reads them. The filter is set
                // again only when they changed.
                let touched = match update {
                    Ok(updates) => updates.iter_all_room_ids().any(|id| {
                        children.contains_key(id)
                            || client.get_room(id).is_some_and(|room| room.is_space())
                    }),
                    Err(RecvError::Lagged(_)) => true,
                    Err(RecvError::Closed) => return,
                };
                if touched {
                    let next = space_children_keeping(&client, &children).await;
                    if next != children {
                        children = next;
                        scope_rule = scope_filter(&scope, &children);
                        // Marks a pending query change as seen, so the query arm does not refilter it.
                        controller.set_filter(build_filter(&query_rx.borrow_and_update(), &scope_rule));
                    }
                }
            }
            update = notable.recv() => {
                // The text filter hides a room whose name is not cached. The SDK caches names
                // during sync, so this is a fallback for a room that reaches the list without
                // one: name it, then filter again so it shows up. Without a text query the
                // filter does not read names, so there is no refilter (a refilter is a full reset).
                let mut named = match update {
                    Ok(update) => prime_missing(&client, &update.room_id).await,
                    Err(RecvError::Lagged(_)) => prime_all(&client).await,
                    // Unreachable while `client` is held here, since it keeps the sender alive.
                    // Ending the producer is the safe fallback.
                    Err(RecvError::Closed) => return,
                };
                // Name the updates that queued up meanwhile, so one refilter covers them all.
                loop {
                    match notable.try_recv() {
                        Ok(update) => named |= prime_missing(&client, &update.room_id).await,
                        Err(TryRecvError::Lagged(_)) => named |= prime_all(&client).await,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Closed) => return,
                    }
                }
                // Only a text query reads the names. The query change is marked seen here, so
                // the query arm does not refilter a second time. Without text, the query arm
                // applies the change when it fires.
                let has_text = !query_rx.borrow().text.trim().is_empty();
                if named && has_text {
                    controller.set_filter(build_filter(&query_rx.borrow_and_update(), &scope_rule));
                }
            }
            _ = more_rooms.notified() => controller.add_one_page(),
            changed = sync_rx.changed() => {
                // Stop+Start can coalesce into one change: only the service in use keeps
                // this list alive, a new one needs a new producer.
                let same = sync_rx
                    .borrow_and_update()
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &service));
                if changed.is_err() || !same {
                    return;
                }
            }
            state = loading.next(), if !loaded_done => {
                // A stream end counts as loaded too, so the UI is never left waiting.
                if !matches!(state, Some(RoomListLoadingState::NotLoaded)) {
                    loaded_done = true;
                    ctx.emit(Event::Rooms(RoomsEvt::RoomListLoaded));
                }
            }
            () = sink.closed() => return,
        }
    }
}

/// Computes and caches the display name of `room`, so `to_vm` reads a real name.
async fn prime_name(room: &Room) {
    if let Err(err) = room.display_name().await {
        tracing::warn!(%err, "room list: display name failed");
    }
}

/// Primes the name of `room_id` if it has none yet. Returns `true` when it primed one.
async fn prime_missing(client: &Client, room_id: &matrix_sdk::ruma::RoomId) -> bool {
    let Some(room) = client.get_room(room_id) else {
        return false;
    };
    if room.cached_display_name().is_some() {
        return false;
    }
    prime_name(&room).await;
    true
}

/// Primes the names of every room the client knows. Returns `true` when it primed one.
async fn prime_all(client: &Client) -> bool {
    let mut primed = false;
    for room in client.rooms() {
        if room.cached_display_name().is_none() {
            prime_name(&room).await;
            primed = true;
        }
    }
    primed
}

/// Primes the names of every room a batch carries, before the batch is mapped.
async fn prime_batch(batch: &[VectorDiff<RoomListItem>]) {
    for diff in batch {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                for room in values.iter() {
                    prime_name(room).await;
                }
            }
            VectorDiff::PushFront { value }
            | VectorDiff::PushBack { value }
            | VectorDiff::Insert { value, .. }
            | VectorDiff::Set { value, .. } => prime_name(value).await,
            VectorDiff::Clear
            | VectorDiff::PopFront
            | VectorDiff::PopBack
            | VectorDiff::Remove { .. }
            | VectorDiff::Truncate { .. } => {}
        }
    }
}

/// Sends one batch of diffs to `sink`. When the channel is full, resets the sink to
/// `snapshot`, which already holds the whole batch, and drops the rest of the batch.
/// Returns `false` once the stream is dropped.
async fn send_batch(
    sink: &mut ListSink<RoomSummary>,
    snapshot: &[RoomSummary],
    diffs: Vec<ListDiff<RoomSummary>>,
) -> bool {
    for diff in diffs {
        match sink.send(diff) {
            SinkState::Sent => {}
            SinkState::NeedsReset => {
                return sink.reset(snapshot.to_vec()).await != SinkState::Closed;
            }
            SinkState::Closed => return false,
        }
    }
    true
}

/// Maps one batch of SDK diffs to list diffs, applying each to `snapshot` in order so the
/// snapshot always equals the list the UI holds. Returns the diffs in the same order.
fn batch_to_diffs<T: Clone, U: Clone>(
    batch: Vec<VectorDiff<T>>,
    mut to_item: impl FnMut(T) -> U,
    snapshot: &mut Vec<U>,
) -> Vec<ListDiff<U>> {
    batch
        .into_iter()
        .map(|diff| {
            let diff = map_diff(diff, &mut to_item);
            if let Err(err) = diff.clone().apply(snapshot) {
                tracing::warn!(%err, "room list: diff does not apply to the snapshot");
            }
            diff
        })
        .collect()
}

/// Maps one SDK diff to a list diff, variant for variant.
fn map_diff<T: Clone, U>(diff: VectorDiff<T>, mut to_item: impl FnMut(T) -> U) -> ListDiff<U> {
    match diff {
        VectorDiff::Append { values } => {
            ListDiff::Append(values.into_iter().map(&mut to_item).collect())
        }
        VectorDiff::Clear => ListDiff::Clear,
        VectorDiff::PushFront { value } => ListDiff::PushFront(to_item(value)),
        VectorDiff::PushBack { value } => ListDiff::PushBack(to_item(value)),
        VectorDiff::PopFront => ListDiff::PopFront,
        VectorDiff::PopBack => ListDiff::PopBack,
        VectorDiff::Insert { index, value } => ListDiff::Insert {
            index,
            value: to_item(value),
        },
        VectorDiff::Set { index, value } => ListDiff::Set {
            index,
            value: to_item(value),
        },
        VectorDiff::Remove { index } => ListDiff::Remove { index },
        VectorDiff::Truncate { length } => ListDiff::Truncate { length },
        VectorDiff::Reset { values } => {
            ListDiff::Reset(values.into_iter().map(&mut to_item).collect())
        }
    }
}

/// Converts one room of the list into its row.
fn to_vm(room: &Room) -> RoomSummary {
    let name = room
        .cached_display_name()
        .map(|name| name.to_string())
        .unwrap_or_else(|| room.room_id().to_string());
    RoomSummary {
        id: RoomId::from(room.room_id().as_str()),
        name,
        avatar: room.avatar_url().map(|uri| MxcUri::from(uri.as_str())),
        last_message: last_message(&room.latest_event()),
        timestamp_ms: room.latest_event_timestamp().map(|ts| u64::from(ts.0)),
        unread_count: room.num_unread_messages(),
        highlight_count: room.unread_notification_counts().highlight_count,
        marked_unread: room.is_marked_unread(),
        is_dm: room.is_dm(),
        is_encrypted: room.encryption_state().is_encrypted(),
        is_favourite: room.is_favourite(),
        is_low_priority: room.is_low_priority(),
        is_space: room.is_space(),
        membership: membership_of(room.state()),
        topic: room.topic().filter(|topic| !topic.is_empty()),
    }
}

/// Preview of the last event: the plain body of a remote message or the question of a
/// poll, else `None`.
fn last_message(latest: &LatestEventValue) -> Option<String> {
    match latest {
        LatestEventValue::Remote(event) => preview_text(event.raw()),
        _ => None,
    }
}

/// The text a room list shows for `raw`: the plain body of an original `m.room.message`,
/// the question of an original poll start, and `None` for any other event.
fn preview_text(raw: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(event),
        )) => Some(event.content.body().to_owned()),
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::UnstablePollStart(
            SyncMessageLikeEvent::Original(event),
        )) => Some(event.content.poll_start().question.text.clone()),
        _ => None,
    }
}

/// Maps the SDK room state to the contract's membership.
fn membership_of(state: RoomState) -> Membership {
    match state {
        RoomState::Joined => Membership::Joined,
        RoomState::Invited => Membership::Invited,
        RoomState::Knocked => Membership::Knocked,
        RoomState::Left => Membership::Left,
        RoomState::Banned => Membership::Banned,
    }
}

#[cfg(test)]
mod tests {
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

        let has =
            |list: &[RoomSummary], id: &str| list.iter().any(|room| room.id == RoomId::from(id));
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

        let ids =
            |list: &[RoomSummary]| list.iter().map(|room| room.id.clone()).collect::<Vec<_>>();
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

        let ids =
            |list: &[RoomSummary]| list.iter().map(|room| room.id.clone()).collect::<Vec<_>>();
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
}
