//! 2.2 Room list: the `ListKey::RoomList` producer over the SDK's "all rooms" list.

use std::pin::pin;
use std::sync::Arc;

use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Room, RoomState};
use matrix_sdk_base::latest_event::LatestEventValue;
use matrix_sdk_ui::room_list_service::{RoomListItem, RoomListLoadingState};
use matrix_sdk_ui::sync_service::SyncService;
use tokio::sync::{Notify, watch};

use super::RoomsState;
use super::error::RoomsError;
use super::filters::build_filter;
use crate::api::rooms::{Membership, RoomListQuery, RoomSummary, RoomsEvt};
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

    // Empty initial list until the first real reset.
    if sink.reset(Vec::new()).await == SinkState::Closed {
        return;
    }
    // The text filter drops rooms without a cached name, and the SDK does not re-run the
    // filter when a name gets cached later. So every room gets its name before the filter
    // is set: rooms the filter rejects never reach a batch, so batches alone cannot prime them.
    for room in service.room_list_service().client().rooms() {
        prime_name(&room).await;
    }
    controller.set_filter(build_filter(&query_rx.borrow_and_update()));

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
                controller.set_filter(build_filter(&query_rx.borrow_and_update()));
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
    }
}

/// Preview of the last event: the plain body when it is a remote message, else `None`.
fn last_message(latest: &LatestEventValue) -> Option<String> {
    match latest {
        LatestEventValue::Remote(event) => message_body(event.raw()),
        _ => None,
    }
}

/// The plain body of an original `m.room.message`; `None` for any other event.
fn message_body(raw: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(event),
        )) => Some(event.content.body().to_owned()),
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
    use eyeball_im::Vector;
    use serde_json::json;

    use super::*;
    use crate::api::list_channel;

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

    #[test]
    fn membership_maps_all_states() {
        assert_eq!(membership_of(RoomState::Joined), Membership::Joined);
        assert_eq!(membership_of(RoomState::Invited), Membership::Invited);
        assert_eq!(membership_of(RoomState::Knocked), Membership::Knocked);
        assert_eq!(membership_of(RoomState::Left), Membership::Left);
        assert_eq!(membership_of(RoomState::Banned), Membership::Banned);
    }

    #[test]
    fn message_body_reads_plain_text_messages_only() {
        let text = json!({
            "type": "m.room.message",
            "event_id": "$event:example.org",
            "sender": "@alice:example.org",
            "origin_server_ts": 1,
            "content": {"msgtype": "m.text", "body": "hello"}
        });
        let raw: Raw<AnySyncTimelineEvent> = Raw::new(&text).expect("raw").cast_unchecked();
        assert_eq!(message_body(&raw), Some("hello".to_owned()));

        let state = json!({
            "type": "m.room.topic",
            "event_id": "$event:example.org",
            "sender": "@alice:example.org",
            "origin_server_ts": 1,
            "state_key": "",
            "content": {"topic": "not a message"}
        });
        let raw: Raw<AnySyncTimelineEvent> = Raw::new(&state).expect("raw").cast_unchecked();
        assert_eq!(message_body(&raw), None);
    }
}
