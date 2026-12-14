//! 2.2 Room list: the `ListKey::RoomList` producer over the SDK's "all rooms" list.

use std::collections::{BTreeSet, HashSet};
use std::pin::pin;
use std::sync::Arc;

use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEvent, AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, Room, RoomDisplayName, RoomState};
use matrix_sdk_base::latest_event::LatestEventValue;
use matrix_sdk_ui::room_list_service::{
    RoomListDynamicEntriesController, RoomListItem, RoomListLoadingState,
};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{Notify, watch};

use super::RoomsState;
use super::error::RoomsError;
use super::filters::{ScopeFilter, build_filter};
use super::spaces::{scope_filter, space_children, space_children_keeping};
use super::sync::SyncBackend;
use crate::api::rooms::{
    Membership, RoomListFilter, RoomListQuery, RoomSort, RoomSummary, RoomsEvt, SpaceScope,
};
use crate::api::{
    Area, Event, ListDiff, ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState,
};
use crate::ctx::CoreCtx;

/// Rooms shown per page (initial window, then one page per `LoadMoreRooms`).
const PAGE_SIZE: usize = 50;

// The shared room list pipeline (R2a); the producer is wired to it by R2b.
#[allow(dead_code)]
pub(crate) mod feed;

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

/// The room list producer: waits for the sync backend, then pushes the all-rooms list
/// into `sink` until the sink closes, the sync backend is cleared, or the query stream ends.
async fn produce(
    mut sink: ListSink<RoomSummary>,
    mut sync_rx: watch::Receiver<Option<Arc<SyncBackend>>>,
    mut query_rx: watch::Receiver<RoomListQuery>,
    mut scope_rx: watch::Receiver<SpaceScope>,
    more_rooms: Arc<Notify>,
    ctx: CoreCtx,
) {
    // Holding the backend keeps the sync running for as long as the list lives.
    let backend = loop {
        let current = sync_rx.borrow_and_update().clone();
        if let Some(backend) = current {
            break backend;
        }
        if sync_rx.changed().await.is_err() {
            return;
        }
    };

    // TEMPORARY, for R2b: the producer still reads the SDK room list through the
    // backend's accessor (see `SyncBackend::room_list_service`); R2b's `RoomFeed`
    // producer needs no backend at all.
    let Some(room_list_service) = backend.room_list_service() else {
        tracing::error!("room list: the sync backend has no room list service");
        return;
    };
    let room_list = match room_list_service.all_rooms().await {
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
    let client = room_list_service.client().clone();
    let mut notable = client.room_info_notable_update_receiver();
    // Subscribed before reading the space children, so no space update gets lost either.
    let mut room_updates = client.subscribe_to_all_room_updates();
    // A DM flag is global account data, so no room update carries it: it re-reads the filter.
    let direct_changed = Arc::new(Notify::new());
    let _direct_watch = DirectWatch::attach(&client, Arc::clone(&direct_changed));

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
    // The hidden rooms (W10) are read here and on every change, like the scope.
    let mut hidden_rx = ctx.hidden_rooms();
    let mut hidden = hidden_rx.borrow_and_update().clone();
    let mut applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);

    // The SDK order, always: `snapshot` mirrors the SDK list. `sort` is the order the sink holds.
    let mut snapshot: Vec<RoomSummary> = Vec::new();
    // The rooms without a name, read from the same rooms as `snapshot`.
    let mut unnamed: HashSet<RoomId> = HashSet::new();
    // In name order, the rows the sink holds. Only kept while the sort is `Name`.
    let mut sent: Vec<RoomSummary> = Vec::new();
    let mut sort = query_rx.borrow().sort;
    let mut loaded_done = false;
    loop {
        tokio::select! {
            batch = entries.next() => {
                let Some(batch) = batch else { return };
                prime_batch(&batch).await;
                let diffs = batch_to_diffs(
                    batch,
                    |room| {
                        let row = to_vm(&room);
                        if is_unnamed(&room) {
                            unnamed.insert(row.id.clone());
                        } else {
                            unnamed.remove(&row.id);
                        }
                        row
                    },
                    &mut snapshot,
                );
                // The name order is not the SDK order: the diffs are applied to `snapshot`
                // above, and the sink gets the rows that moved or changed in name order.
                let open = match sort {
                    RoomSort::Activity => send_batch(&mut sink, &snapshot, diffs).await,
                    RoomSort::Name => {
                        diffs.is_empty()
                            || send_name_order(&mut sink, &snapshot, &unnamed, &mut sent).await
                    }
                };
                if !open {
                    return;
                }
            }
            changed = query_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                // A sort change does not refilter: the sort is applied at the end of the turn.
                let query = query_rx.borrow();
                if filter_key(&query) != applied {
                    applied = set_filter(&controller, &query, &scope_rule, &hidden);
                }
            }
            changed = scope_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                scope = scope_rx.borrow_and_update().clone();
                scope_rule = scope_filter(&scope, &children);
                applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);
            }
            changed = hidden_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                hidden = hidden_rx.borrow_and_update().clone();
                applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);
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
                        applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);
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
                // Only a text query reads the names, so only then is the filter set again.
                let has_text = !query_rx.borrow().text.trim().is_empty();
                if named && has_text {
                    applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);
                }
            }
            _ = direct_changed.notified() => {
                // Every row is read again, so a room that became or stopped being a DM moves
                // between People and Rooms.
                applied = set_filter(&controller, &query_rx.borrow(), &scope_rule, &hidden);
            }
            _ = more_rooms.notified() => controller.add_one_page(),
            changed = sync_rx.changed() => {
                // Stop+Start can coalesce into one change: only the backend in use keeps
                // this list alive, a new one needs a new producer.
                let same = sync_rx
                    .borrow_and_update()
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &backend));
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
        // A sort change re-sends the list in its new order, as one reset.
        let wanted = query_rx.borrow().sort;
        if wanted != sort {
            sort = wanted;
            if !send_sorted(&mut sink, &snapshot, &unnamed, sort, &mut sent).await {
                return;
            }
        }
    }
}

/// The `m.direct` handler of the room list: it wakes the producer when the DM rooms change in
/// sync. Dropping it removes the handler.
struct DirectWatch {
    client: Client,
    handle: Option<EventHandlerHandle>,
}

impl DirectWatch {
    fn attach(client: &Client, changed: Arc<Notify>) -> Self {
        let handle = client.add_event_handler(move |raw: Raw<AnyGlobalAccountDataEvent>| {
            let changed = Arc::clone(&changed);
            async move {
                let kind = raw.get_field::<String>("type").ok().flatten();
                if kind.as_deref() == Some("m.direct") {
                    changed.notify_one();
                }
            }
        });
        Self {
            client: client.clone(),
            handle: Some(handle),
        }
    }
}

impl Drop for DirectWatch {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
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

/// What the SDK filter reads from the query: the category and the trimmed text. The sort is
/// not part of it, so a sort change never refilters.
type FilterKey = (RoomListFilter, String);

/// The filter key of `query`.
fn filter_key(query: &RoomListQuery) -> FilterKey {
    (query.filter, query.text.trim().to_owned())
}

/// Sets the SDK filter from the query, the scope and the hidden rooms. Returns the filter key
/// it applied.
fn set_filter(
    controller: &RoomListDynamicEntriesController,
    query: &RoomListQuery,
    scope_rule: &ScopeFilter,
    hidden: &Arc<BTreeSet<RoomId>>,
) -> FilterKey {
    controller.set_filter(build_filter(query, scope_rule, Arc::clone(hidden)));
    filter_key(query)
}

/// Sends the whole list in `sort` order, as one reset. `sent` takes the rows when the sort is
/// `Name`, so the following batches can send only what changed. Returns `false` once the
/// stream is dropped.
async fn send_sorted(
    sink: &mut ListSink<RoomSummary>,
    snapshot: &[RoomSummary],
    unnamed: &HashSet<RoomId>,
    sort: RoomSort,
    sent: &mut Vec<RoomSummary>,
) -> bool {
    match sort {
        RoomSort::Activity => {
            sent.clear();
            sink.reset(snapshot.to_vec()).await != SinkState::Closed
        }
        RoomSort::Name => {
            let order = name_order(snapshot, unnamed);
            reset_order(sink, snapshot, &order, sent).await
        }
    }
}

/// Brings the sink to the name order of `snapshot`, sending as little as it can: a `Set` for
/// each row whose summary changed while the order stays the same, one reset when the order
/// moved. `sent` is the name order the sink holds. Returns `false` once the stream is dropped.
async fn send_name_order(
    sink: &mut ListSink<RoomSummary>,
    snapshot: &[RoomSummary],
    unnamed: &HashSet<RoomId>,
    sent: &mut Vec<RoomSummary>,
) -> bool {
    let order = name_order(snapshot, unnamed);
    let same_order = order.len() == sent.len()
        && order
            .iter()
            .zip(sent.iter())
            .all(|(&index, row)| snapshot[index].id == row.id);
    if !same_order {
        return reset_order(sink, snapshot, &order, sent).await;
    }
    let mut changed = Vec::new();
    for (position, (&index, row)) in order.iter().zip(sent.iter()).enumerate() {
        if snapshot[index] != *row {
            changed.push(position);
        }
    }
    for position in changed {
        let value = snapshot[order[position]].clone();
        sent[position] = value.clone();
        match sink.send(ListDiff::Set {
            index: position,
            value,
        }) {
            SinkState::Sent => {}
            SinkState::NeedsReset => return reset_order(sink, snapshot, &order, sent).await,
            SinkState::Closed => return false,
        }
    }
    true
}

/// Sends the rows at `order` (indices into `snapshot`) as one reset, and keeps them as `sent`.
/// Returns `false` once the stream is dropped.
async fn reset_order(
    sink: &mut ListSink<RoomSummary>,
    snapshot: &[RoomSummary],
    order: &[usize],
    sent: &mut Vec<RoomSummary>,
) -> bool {
    let rows: Vec<RoomSummary> = order.iter().map(|&index| snapshot[index].clone()).collect();
    sent.clone_from(&rows);
    sink.reset(rows).await != SinkState::Closed
}

/// The indices of `snapshot` in A to Z order: named rooms first, then by lowercase name, then
/// by ID. Only the keys are built here; the rows are cloned by the callers that send them.
fn name_order(snapshot: &[RoomSummary], unnamed: &HashSet<RoomId>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..snapshot.len()).collect();
    order.sort_by_cached_key(|&index| {
        let row = &snapshot[index];
        name_key(row, unnamed.contains(&row.id))
    });
    order
}

/// The A to Z key of a row: unnamed rooms last, then by lowercase name (Unicode), then by ID.
fn name_key(row: &RoomSummary, unnamed: bool) -> (bool, String, String) {
    (unnamed, row.name.to_lowercase(), row.id.as_str().to_owned())
}

/// Whether the room has no name of its own: none cached, or the placeholder the SDK shows for
/// an empty room. Any other name counts as a name, the ones derived from the members included.
fn is_unnamed(room: &Room) -> bool {
    matches!(
        room.cached_display_name(),
        None | Some(RoomDisplayName::Empty)
    )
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
pub(super) fn to_vm(room: &Room) -> RoomSummary {
    let name = super::name::summary_name(
        room.cached_display_name().as_ref(),
        room.name(),
        room.canonical_alias().map(|alias| alias.to_string()),
        room.room_id().as_str(),
    );
    RoomSummary {
        id: RoomId::from(room.room_id().as_str()),
        name,
        avatar: room.avatar_url().map(|uri| MxcUri::from(uri.as_str())),
        last_message: last_message(&room.latest_event()),
        timestamp_ms: room.latest_event_timestamp().map(|ts| u64::from(ts.0)),
        unread_count: unread_messages(room),
        highlight_count: unread_mentions(room),
        marked_unread: room.is_marked_unread(),
        is_dm: room.is_dm(),
        is_encrypted: room.encryption_state().is_encrypted(),
        is_favourite: room.is_favourite(),
        is_low_priority: room.is_low_priority(),
        is_space: room.is_space(),
        membership: membership_of(room.state()),
        member_count: room.joined_members_count(),
        topic: room.topic().filter(|topic| !topic.is_empty()),
    }
}

/// Unread messages of `room`, for the badge and the Unread filter. The client-side count is
/// zero until the SDK has cached the events of the room, so a room never opened would show no
/// unread; the server's notification count stands in then, as Element's badge does.
pub(crate) fn unread_messages(room: &Room) -> u64 {
    match room.num_unread_messages() {
        0 => room.unread_notification_counts().notification_count,
        counted => counted,
    }
}

/// Unread mentions of `room`, for the red badge and the Mentions filter, so both agree: the
/// client-side count, else the server's highlight count (the mentions Element's badge counts), as
/// `unread_messages` does for messages. The server's count may be wrong for an encrypted room (see
/// plan/sdk-notes/notifications.md), so the client count comes first.
pub(super) fn unread_mentions(room: &Room) -> u64 {
    match room.num_unread_mentions() {
        0 => room.unread_notification_counts().highlight_count,
        counted => counted,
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

/// The text a room list shows for `raw`: the plain body of an original `m.room.message` (for an
/// `m.replace` edit, the body of its `m.new_content`, not the `* ` fallback, as Element's preview
/// does), the question of an original poll start (stable or unstable), and `None` for any other
/// event.
fn preview_text(raw: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(event),
        )) => Some(match &event.content.relates_to {
            Some(Relation::Replacement(replacement)) => {
                replacement.new_content.msgtype.body().to_owned()
            }
            _ => event.content.body().to_owned(),
        }),
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::PollStart(
            SyncMessageLikeEvent::Original(event),
        )) => Some(poll_question(&event.content.poll.question.text)),
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::UnstablePollStart(
            SyncMessageLikeEvent::Original(event),
        )) => Some(event.content.poll_start().question.text.clone()),
        _ => None,
    }
}

/// The question of a stable poll: its plain text, else its first text representation.
fn poll_question(block: &matrix_sdk::ruma::events::message::TextContentBlock) -> String {
    block
        .find_plain()
        .or_else(|| block.first().map(|text| text.body.as_str()))
        .unwrap_or_default()
        .to_owned()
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
mod tests;
