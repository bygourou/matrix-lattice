//! 2.2 Room list: the `ListKey::RoomList` producer over the shared [`feed::RoomFeed`]
//! pipeline, which both sync backends feed (see `plan/legacy-sync.md`).

use std::collections::{BTreeSet, HashSet};
use std::pin::pin;
use std::sync::Arc;

use eyeball_im::{Vector, VectorDiff};
use futures_util::StreamExt;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEvent, AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::{Client, Room, RoomDisplayName, RoomMemberships, RoomState};
use matrix_sdk_base::latest_event::LatestEventValue;
use matrix_sdk_ui::room_list_service::RoomListItem;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{Notify, watch};

use super::RoomsState;
use super::filters::{ScopeFilter, build_filter};
use super::folders::{FolderRooms, Folders, Live};
use super::spaces::{SpaceChildren, scope_filter, space_children, space_children_keeping};
use super::state::ThreadUnread;
use crate::api::extras::FolderId;
use crate::api::rooms::{
    Membership, RoomListFilter, RoomListQuery, RoomSort, RoomSummary, RoomsEvt, SpaceScope,
};
use crate::api::{Event, ListDiff, ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState};
use crate::ctx::CoreCtx;
use feed::RoomFeed;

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
        ctx.client_changes(),
        state.synced.subscribe(),
        FilterWatches {
            query: state.query.subscribe(),
            scope: state.scope.subscribe(),
            thread_unread: state.thread_unread.subscribe(),
        },
        Arc::clone(&state.more_rooms),
        ctx.clone(),
    );
    ctx.lists().spawn(ListKey::RoomList, producer);
}

/// The watches the room list producer reads to rebuild its filter.
struct FilterWatches {
    /// The room list query.
    query: watch::Receiver<RoomListQuery>,
    /// The space scope.
    scope: watch::Receiver<SpaceScope>,
    /// The rooms with unread threads.
    thread_unread: watch::Receiver<Arc<ThreadUnread>>,
}

/// The room list producer: waits for a logged-in client, then pushes the room list
/// built by [`RoomFeed`] over that client into `sink`, until the sink closes, the
/// client changes (logout, login, restore: the UI re-subscribes the slot for its new
/// session generation and a new producer starts) or a query stream ends. Which sync
/// backend feeds the client, and when its first response lands (`synced`, source of
/// `RoomListLoaded`), is the lifecycle's business, not the producer's.
async fn produce(
    mut sink: ListSink<RoomSummary>,
    mut clients_rx: watch::Receiver<Option<Client>>,
    mut synced_rx: watch::Receiver<super::Synced>,
    watches: FilterWatches,
    more_rooms: Arc<Notify>,
    ctx: CoreCtx,
) {
    let FilterWatches {
        query: mut query_rx,
        scope: mut scope_rx,
        thread_unread: mut thread_rx,
    } = watches;
    // Holding the client keeps its room-info update sender alive for as long as the
    // list lives.
    let client = loop {
        let current = clients_rx.borrow_and_update().clone();
        if let Some(client) = current {
            break client;
        }
        if clients_rx.changed().await.is_err() {
            return;
        }
    };

    let (controller, entries) = RoomFeed::new(&client);
    let mut entries = pin!(entries);

    // Subscribed before priming, so no update of a room gets lost in between.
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
    // The hidden rooms (W10), the folders and the rooms on screen are read here and on every
    // change, like the scope.
    let mut hidden_rx = ctx.hidden_rooms();
    let mut folders_rx = ctx.folders();
    let mut folders = folders_rx.borrow_and_update().clone();
    let mut open_rx = ctx.timeline_rooms();
    // The rooms with unread threads (the thread scanner's shared state): the Unread filter
    // reads it, and the list refilters when that room set changes.
    let mut thread_unread = thread_rx.borrow_and_update().clone();
    let mut inputs = FilterInputs {
        scope: scope_filter(&scope, &children),
        hidden: hidden_rx.borrow_and_update().clone(),
        folder: shown_folder(&query_rx.borrow(), &folders, &client, &children),
        live: Arc::default(),
        thread_unread: Arc::clone(&thread_unread),
    };
    inputs.live.set_threads(&thread_unread);
    inputs.live.set_open(&open_rx.borrow_and_update().clone());
    let mut applied = set_filter(&controller, &query_rx.borrow(), &inputs);

    // The SDK order, always: `snapshot` mirrors the SDK list. `sort` is the order the sink holds.
    let mut snapshot: Vec<RoomSummary> = Vec::new();
    // The rooms without a name, read from the same rooms as `snapshot`.
    let mut unnamed: HashSet<RoomId> = HashSet::new();
    // In name order, the rows the sink holds. Only kept while the sort is `Name`.
    let mut sent: Vec<RoomSummary> = Vec::new();
    let mut sort = query_rx.borrow().sort;
    // Already answered by the time priming finished: loaded without waiting for a
    // change that may never come. The generation tells a later reset from this one even
    // when the flag went false and true again between two polls.
    let mut synced = *synced_rx.borrow_and_update();
    let mut loaded_generation = synced.answered.then_some(synced.generation);
    if synced.answered {
        ctx.emit(Event::Rooms(RoomsEvt::RoomListLoaded));
    }
    loop {
        tokio::select! {
            batch = entries.next() => {
                let Some(batch) = batch else { return };
                prime_batch(&batch).await;
                let mut mapped = Vec::with_capacity(batch.len());
                for diff in batch {
                    mapped.push(summary_diff(diff, &mut unnamed).await);
                }
                let diffs = batch_to_diffs(mapped, |row| row, &mut snapshot);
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
                    inputs.folder = shown_folder(&query, &folders, &client, &children);
                    applied = set_filter(&controller, &query, &inputs);
                }
            }
            changed = scope_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                scope = scope_rx.borrow_and_update().clone();
                inputs.scope = scope_filter(&scope, &children);
                // A folder takes the place of the scope.
                if inputs.folder.is_none() {
                    applied = set_filter(&controller, &query_rx.borrow(), &inputs);
                }
            }
            changed = hidden_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                inputs.hidden = hidden_rx.borrow_and_update().clone();
                applied = set_filter(&controller, &query_rx.borrow(), &inputs);
            }
            changed = folders_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                folders = folders_rx.borrow_and_update().clone();
                // Only a change of the folder shown sends the list again.
                let query = query_rx.borrow();
                let folder = shown_folder(&query, &folders, &client, &children);
                if folder != inputs.folder {
                    inputs.folder = folder;
                    applied = set_filter(&controller, &query, &inputs);
                }
            }
            changed = open_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                // A folder of unread rooms keeps the room being read. The room left goes, if it
                // was read, and no other row is touched.
                let moved = inputs.live.set_open(&open_rx.borrow_and_update().clone());
                if inputs.reads_live() {
                    controller.check_again(moved);
                }
            }
            changed = thread_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                let next = thread_rx.borrow_and_update().clone();
                let rooms_changed = next.rooms != thread_unread.rooms;
                thread_unread = next;
                inputs.thread_unread = Arc::clone(&thread_unread);
                let moved = inputs.live.set_threads(&thread_unread);
                // Only the Unread filter reads the thread set; a full reset is costly.
                let query = query_rx.borrow();
                if rooms_changed && query.filter == RoomListFilter::Unread {
                    applied = set_filter(&controller, &query, &inputs);
                } else if inputs.reads_live() {
                    controller.check_again(moved);
                }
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
                        inputs.scope = scope_filter(&scope, &children);
                        let query = query_rx.borrow();
                        let folder = shown_folder(&query, &folders, &client, &children);
                        if folder.is_none() || folder != inputs.folder {
                            inputs.folder = folder;
                            applied = set_filter(&controller, &query, &inputs);
                        }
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
                    applied = set_filter(&controller, &query_rx.borrow(), &inputs);
                }
            }
            _ = direct_changed.notified() => {
                // Every row is read again, so a room that became or stopped being a DM moves
                // between People and Rooms.
                applied = set_filter(&controller, &query_rx.borrow(), &inputs);
            }
            _ = more_rooms.notified() => controller.add_one_page(),
            // Any client change ends this producer: it is bound to the client it
            // started with (logout clears it, login or restore replaces it, and a
            // same-client re-set replaces the backend too), and the subscription the
            // UI makes for the new client spawns a fresh producer.
            _ = clients_rx.changed() => return,
            changed = synced_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                synced = *synced_rx.borrow_and_update();
                if !synced.answered {
                    loaded_generation = None;
                } else if loaded_generation != Some(synced.generation) {
                    loaded_generation = Some(synced.generation);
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
pub(super) struct DirectWatch {
    client: Client,
    handle: Option<EventHandlerHandle>,
}

impl DirectWatch {
    pub(super) fn attach(client: &Client, changed: Arc<Notify>) -> Self {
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

/// What the SDK filter reads from the query: the category, the trimmed text and the folder. The
/// sort is not part of it, so a sort change never refilters.
type FilterKey = (RoomListFilter, String, Option<FolderId>);

/// The filter key of `query`.
fn filter_key(query: &RoomListQuery) -> FilterKey {
    (query.filter, query.text.trim().to_owned(), query.folder)
}

/// What the SDK filter reads besides the query.
struct FilterInputs {
    scope: ScopeFilter,
    hidden: Arc<BTreeSet<RoomId>>,
    /// The folder shown, `None` when the scope applies.
    folder: Option<Arc<FolderRooms>>,
    /// What a folder of unread rooms reads at each check.
    live: Arc<Live>,
    thread_unread: Arc<ThreadUnread>,
}

impl FilterInputs {
    /// Whether the filter reads `live`.
    fn reads_live(&self) -> bool {
        self.folder
            .as_ref()
            .is_some_and(|folder| folder.rule.unread_only)
    }
}

/// The folder `query` asks for. `None` when there is none, or when it is gone: the list then shows
/// the scope.
fn shown_folder(
    query: &RoomListQuery,
    folders: &Folders,
    client: &Client,
    children: &SpaceChildren,
) -> Option<Arc<FolderRooms>> {
    let id = query.folder?;
    let rule = folders.of(client).iter().find(|rule| rule.id == id)?;
    Some(Arc::new(FolderRooms::new(rule, children)))
}

/// Sets the SDK filter from the query and the inputs. Returns the filter key it applied.
fn set_filter(controller: &RoomFeed, query: &RoomListQuery, inputs: &FilterInputs) -> FilterKey {
    controller.set_filter(build_filter(
        query,
        &inputs.scope,
        Arc::clone(&inputs.hidden),
        Arc::clone(&inputs.thread_unread),
        inputs
            .folder
            .as_ref()
            .map(|folder| (Arc::clone(folder), Arc::clone(&inputs.live))),
    ));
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

/// Converts one batch of SDK room diffs to row diffs, resolving each row's avatar once.
async fn summary_diff(
    diff: VectorDiff<RoomListItem>,
    unnamed: &mut HashSet<RoomId>,
) -> VectorDiff<RoomSummary> {
    async fn summary_of(room: &Room, unnamed: &mut HashSet<RoomId>) -> RoomSummary {
        let row = to_vm(room).await;
        if is_unnamed(room) {
            unnamed.insert(row.id.clone());
        } else {
            unnamed.remove(&row.id);
        }
        row
    }
    match diff {
        VectorDiff::Append { values } => {
            let mut out = Vec::with_capacity(values.len());
            for room in values {
                out.push(summary_of(&room, unnamed).await);
            }
            VectorDiff::Append {
                values: Vector::from(out),
            }
        }
        VectorDiff::Clear => VectorDiff::Clear,
        VectorDiff::PushFront { value } => VectorDiff::PushFront {
            value: summary_of(&value, unnamed).await,
        },
        VectorDiff::PushBack { value } => VectorDiff::PushBack {
            value: summary_of(&value, unnamed).await,
        },
        VectorDiff::PopFront => VectorDiff::PopFront,
        VectorDiff::PopBack => VectorDiff::PopBack,
        VectorDiff::Insert { index, value } => VectorDiff::Insert {
            index,
            value: summary_of(&value, unnamed).await,
        },
        VectorDiff::Set { index, value } => VectorDiff::Set {
            index,
            value: summary_of(&value, unnamed).await,
        },
        VectorDiff::Remove { index } => VectorDiff::Remove { index },
        VectorDiff::Truncate { length } => VectorDiff::Truncate { length },
        VectorDiff::Reset { values } => {
            let mut out = Vec::with_capacity(values.len());
            for room in values {
                out.push(summary_of(&room, unnamed).await);
            }
            VectorDiff::Reset {
                values: Vector::from(out),
            }
        }
    }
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

/// The avatar of `room` as Element draws it: its own `m.room.avatar` when it has one, else the
/// picture of the other member for a direct message (the SDK keeps the room heroes for that).
pub(crate) async fn room_avatar(room: &Room) -> Option<MxcUri> {
    if let Some(uri) = room.avatar_url() {
        return Some(MxcUri::from(uri.as_str()));
    }
    if room.is_space() || !room.is_dm() || room.active_members_count() > 2 {
        return None;
    }
    let own = room.own_user_id();
    for hero in room.heroes().await {
        if hero.user_id.as_str() == own.as_str() {
            continue;
        }
        if let Some(uri) = hero.avatar_url {
            return Some(MxcUri::from(uri.as_str()));
        }
        let member = match room.get_member_no_sync(&hero.user_id).await {
            Ok(Some(member)) => Some(member),
            Ok(None) if !room.are_members_synced() => {
                room.get_member(&hero.user_id).await.ok().flatten()
            }
            _ => None,
        };
        if let Some(uri) = member.and_then(|member| member.avatar_url().map(ToOwned::to_owned)) {
            return Some(MxcUri::from(uri.as_str()));
        }
    }
    // A DM whose summary lost its heroes: the other active member, when there is one.
    let members = room
        .members_no_sync(RoomMemberships::JOIN | RoomMemberships::INVITE)
        .await
        .ok()?;
    let mut others = members.iter().filter(|member| member.user_id() != own);
    let other = others.next()?;
    if others.next().is_some() {
        return None;
    }
    other.avatar_url().map(|uri| MxcUri::from(uri.as_str()))
}

/// Converts one room of the list into its row.
pub(super) async fn to_vm(room: &Room) -> RoomSummary {
    let name = super::name::summary_name(
        room.cached_display_name().as_ref(),
        room.name(),
        room.canonical_alias().map(|alias| alias.to_string()),
        room.room_id().as_str(),
    );
    RoomSummary {
        id: RoomId::from(room.room_id().as_str()),
        name,
        avatar: room_avatar(room).await,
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

/// Whether `room` is muted by a user-defined push rule. Both sync backends cache that mode on
/// the room from the push rules, and a notification-mode change made in Lattice refreshes the
/// cache (and the room list) at once; see `rooms::notification_mode`.
fn is_muted(room: &Room) -> bool {
    room.cached_user_defined_notification_mode() == Some(RoomNotificationMode::Mute)
}

/// Unread messages of `room`, for the badge and the Unread filter: the larger of the SDK's
/// client-side count and the server's notification count. The client-side count only covers
/// the events the event cache has loaded, so on the first sync, whose timeline is a limited
/// slice (one event in sliding sync, a page in classic `/sync`), it misses the unread
/// messages before the slice, where the server count knows the read receipt. The other way
/// round the server count can be the smaller one (a room that does not notify for every
/// message), so neither source wins outright and the larger one is never below either. A
/// muted room shows no count, as Element's badge does. Once Lattice marked the room read up
/// to its latest message, the server count is stale until a newer message arrives and only
/// the client-side count is used (see `read_to_latest`).
pub(crate) fn unread_messages(room: &Room) -> u64 {
    if is_muted(room) {
        return 0;
    }
    if super::read_state::read_to_latest(room) {
        return room.num_unread_messages();
    }
    room.num_unread_messages()
        .max(room.unread_notification_counts().notification_count)
}

/// Unread mentions of `room`, for the red badge and the Mentions filter, so both agree: the
/// larger of the SDK's client-side count and the server's highlight count, as
/// `unread_messages` does for messages. In an encrypted room the server cannot see the
/// mentions, so its highlight count stays at zero and the client-side count, computed on the
/// decrypted events, wins there; on the first sync it is the server count that knows the
/// mentions before the loaded slice.
pub(crate) fn unread_mentions(room: &Room) -> u64 {
    if is_muted(room) {
        return 0;
    }
    if super::read_state::read_to_latest(room) {
        return room.num_unread_mentions();
    }
    room.num_unread_mentions()
        .max(room.unread_notification_counts().highlight_count)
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
