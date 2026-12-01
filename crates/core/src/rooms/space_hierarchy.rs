//! 2.14b Spaces: hierarchy browse, the `SpaceChildren` list of one space.
//!
//! The producer owns one `SpaceRoomList` (the SDK's paginated `/hierarchy` walk of the
//! space). It fetches the first page before its first reset, then one page per
//! `load_more`. `load_more` is a command keyed by space, not by list, so it reaches the
//! producer through the [`PAGERS`] registry.
//!
//! The hierarchy is a server-side walk, so a child added or removed later is not in it. While
//! the list is open, the producer watches the `m.space.child` state events of the space in the
//! sync updates, and after a quiet moment ([`Debounce`]) rebuilds the walk to the depth already
//! loaded and resets the list when the rows changed.
//!
//! After each page request the producer reports where the pagination stands as a
//! `RoomsEvt::SpaceChildrenPage` event (loading, idle, end or failed), so the UI never has
//! to guess it from the list.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::sync::{RoomUpdate, State};
use matrix_sdk::{Client, RoomState};
use matrix_sdk_ui::spaces::room_list::SpaceRoomListPaginationState;
use matrix_sdk_ui::spaces::{SpaceRoom, SpaceRoomList};
use tokio::sync::Notify;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::time::{Instant, sleep_until};

use super::RoomsError;
use crate::api::rooms::{HierarchyPage, Membership, RoomsEvt, SpaceChild};
use crate::api::{Event, ListDiff, ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState};
use crate::ctx::CoreCtx;

/// A change of the children of the space is followed by a refresh once no other one came for
/// this long: adding many rooms sends several events, and they make one refresh.
const REFRESH_QUIET: Duration = Duration::from_millis(500);
/// A refresh waits at most this long after the first change of a burst, however many follow.
const REFRESH_MAX: Duration = Duration::from_secs(3);

/// When the pending refresh is due: [`REFRESH_QUIET`] after the last change, but no later than
/// [`REFRESH_MAX`] after the first one of the burst.
#[derive(Default)]
struct Debounce {
    /// The first and the last change since the last refresh.
    pending: Option<(Instant, Instant)>,
}

impl Debounce {
    /// A change happened at `now`.
    fn touch(&mut self, now: Instant) {
        let first = self.pending.map_or(now, |(first, _)| first);
        self.pending = Some((first, now));
    }

    /// When the refresh is due, if a change is waiting.
    fn due(&self) -> Option<Instant> {
        self.pending
            .map(|(first, last)| (last + REFRESH_QUIET).min(first + REFRESH_MAX))
    }

    /// The refresh runs: nothing waits any more.
    fn clear(&mut self) {
        self.pending = None;
    }
}

/// What `load_more` and the producer of one space share.
#[derive(Default)]
struct Pager {
    /// Wakes the producer for one more page. Requests that arrive while the producer is
    /// busy merge into one permit, so they load one page. Whether a page is requested is
    /// decided by the producer, from the pagination state of the list.
    more: Notify,
}

/// Identifies one producer: the context it runs in, and its space. The context is
/// identified by the address of its list registry, which lives as long as the context and
/// the producer holds a clone of it.
type PagerKey = (usize, RoomId);

/// The live producers. An entry exists while its producer runs.
static PAGERS: OnceLock<Mutex<HashMap<PagerKey, Arc<Pager>>>> = OnceLock::new();

fn pagers() -> MutexGuard<'static, HashMap<PagerKey, Arc<Pager>>> {
    PAGERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn pager_key(ctx: &CoreCtx, space: &RoomId) -> PagerKey {
    (std::ptr::from_ref(ctx.lists()) as usize, space.clone())
}

/// Removes the registry entry of a producer when the producer ends, unless a newer
/// producer of the same space has replaced it since.
struct Registration {
    key: PagerKey,
    pager: Arc<Pager>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut pagers = pagers();
        if pagers
            .get(&self.key)
            .is_some_and(|current| Arc::ptr_eq(current, &self.pager))
        {
            pagers.remove(&self.key);
        }
    }
}

/// Loads the next page of a space hierarchy.
pub(super) async fn load_more(space: RoomId, ctx: &CoreCtx) {
    let pager = pagers().get(&pager_key(ctx, &space)).cloned();
    match pager {
        Some(pager) => pager.more.notify_one(),
        None => tracing::debug!(?space, "space hierarchy: no list to load more into"),
    }
}

/// Serves `ListKey::SpaceChildren(space)`: spawns the producer through `ctx.lists().spawn`.
pub(super) fn subscribe(sub: ListSubscription, space: RoomId, ctx: &CoreCtx) {
    let sink = match sub.into_sink::<SpaceChild>() {
        Ok(sink) => sink,
        Err(sub) => {
            tracing::error!(key = ?sub.key, "space hierarchy subscribed with a sink of another type");
            return;
        }
    };
    let pager = Arc::new(Pager::default());
    // Registered before the producer runs, so a `load_more` sent right after the
    // subscription finds it. A replaced producer keeps its own entry out of the way.
    let key = pager_key(ctx, &space);
    pagers().insert(key.clone(), Arc::clone(&pager));
    let registration = Registration {
        key,
        pager: Arc::clone(&pager),
    };
    let producer = produce(sink, space.clone(), pager, registration, ctx.clone());
    ctx.lists().spawn(ListKey::SpaceChildren(space), producer);
}

/// The space hierarchy producer: loads the first page, then pushes the children of the
/// space into `sink` until the sink closes or the space list ends. Where the pagination
/// stands is reported as `SpaceChildrenPage` events, before the first reset; a first page
/// that cannot be loaded leaves the sink empty and is reported as `Failed`. A producer
/// aborted mid-request (logout) sends no final state: the UI drops its page state with it.
async fn produce(
    mut sink: ListSink<SpaceChild>,
    space: RoomId,
    pager: Arc<Pager>,
    _registration: Registration,
    ctx: CoreCtx,
) {
    let Some(client) = ctx.client() else {
        emit_page(
            &ctx,
            &space,
            HierarchyPage::Failed(RoomsError::NotLoggedIn.kind()),
        );
        sink.reset(Vec::new()).await;
        return;
    };
    let Ok(space_id) = OwnedRoomId::try_from(space.as_str()) else {
        emit_page(
            &ctx,
            &space,
            HierarchyPage::Failed(RoomsError::RoomNotFound.kind()),
        );
        sink.reset(Vec::new()).await;
        return;
    };

    // Subscribed before the first page, so a change made meanwhile is not lost. A space the
    // account has not joined has no state in the store and no updates: its list stays as loaded.
    let mut room_updates = client
        .get_room(&space_id)
        .map(|room| room.subscribe_to_updates());
    let mut debounce = Debounce::default();

    // Holding the list keeps its hierarchy walk alive for as long as the producer runs.
    let mut room_list = SpaceRoomList::new(client.clone(), space_id.clone()).await;
    // The first page is part of the first reset. A failure is reported; the list stays
    // empty until a `load_more` retries.
    let mut pages = usize::from(load_page(&room_list, &space, &ctx).await);

    // Subscribed after the first page, so the snapshot and the batches that follow it
    // have no gap between them.
    let (initial, batches) = room_list.subscribe_to_room_updates().await;
    let mut updates = Box::pin(batches);
    // `full` mirrors the hierarchy of the SDK. `visible` is what the sink holds: the rows the
    // user has not hidden (W10). The hidden set is read before the first reset, so it is
    // never missed.
    let mut hidden_rx = ctx.hidden_rooms();
    let mut hidden = hidden_rx.borrow_and_update().clone();
    let mut full: Vec<SpaceChild> = initial.into_iter().map(to_vm).collect();
    let mut visible = shown(&full, &hidden);
    if sink.reset(visible.clone()).await == SinkState::Closed {
        return;
    }

    loop {
        let due = debounce.due();
        tokio::select! {
            batch = updates.next() => {
                let Some(batch) = batch else { return };
                let mut diffs = Vec::new();
                for diff in batch {
                    let diff = map_diff(diff, to_vm);
                    diffs.extend(apply_visible(diff, &mut full, &mut visible, &hidden));
                }
                if !send_batch(&mut sink, &visible, diffs).await {
                    return;
                }
            }
            _ = pager.more.notified() => {
                pages += usize::from(load_page(&room_list, &space, &ctx).await);
            }
            update = next_room_update(&mut room_updates) => match update {
                Ok(update) => {
                    if touches_children(&update) {
                        debounce.touch(Instant::now());
                    }
                }
                // Some updates were dropped: a child may have changed among them.
                Err(RecvError::Lagged(_)) => debounce.touch(Instant::now()),
                Err(RecvError::Closed) => room_updates = None,
            },
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                debounce.clear();
                // A failed refresh keeps the rows shown; the next change tries again.
                let Some((fresh, loaded)) = reload(&client, &space_id, pages).await else {
                    continue;
                };
                let (initial, batches) = fresh.subscribe_to_room_updates().await;
                room_list = fresh;
                pages = loaded;
                updates = Box::pin(batches);
                full = initial.into_iter().map(to_vm).collect();
                let rows = shown(&full, &hidden);
                emit_page(&ctx, &space, if is_end(&room_list) {
                    HierarchyPage::End
                } else {
                    HierarchyPage::Idle
                });
                if rows != visible {
                    visible = rows.clone();
                    if sink.reset(rows).await == SinkState::Closed {
                        return;
                    }
                }
            }
            changed = hidden_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                hidden = hidden_rx.borrow_and_update().clone();
                let rows = shown(&full, &hidden);
                if rows != visible {
                    visible = rows.clone();
                    if sink.reset(rows).await == SinkState::Closed {
                        return;
                    }
                }
            }
            () = sink.closed() => return,
        }
    }
}

/// The next sync update of the space room; never resolves when there is no room to follow.
async fn next_room_update(
    updates: &mut Option<broadcast::Receiver<RoomUpdate>>,
) -> Result<RoomUpdate, RecvError> {
    match updates {
        Some(updates) => updates.recv().await,
        None => std::future::pending().await,
    }
}

/// Whether a sync update of the space carries an `m.space.child` event: a child added,
/// changed (order, suggested) or removed (its content emptied).
fn touches_children(update: &RoomUpdate) -> bool {
    match update {
        RoomUpdate::Joined { updates, .. } => {
            let events = match &updates.state {
                State::Before(events) | State::After(events) => events,
            };
            events.iter().any(is_child_event)
                || updates
                    .timeline
                    .events
                    .iter()
                    .any(|event| is_child_event(event.raw()))
        }
        _ => false,
    }
}

/// Whether a raw event is an `m.space.child` state event.
fn is_child_event<T>(event: &Raw<T>) -> bool {
    matches!(event.get_field::<String>("type"), Ok(Some(kind)) if kind == "m.space.child")
}

/// Builds the hierarchy walk of the space again from the first page, and loads as many pages as
/// the list being replaced had (at least one), stopping at the end. The new walk replaces the
/// old one only when all of it loaded, so a failure never leaves a half list.
async fn reload(
    client: &Client,
    space_id: &OwnedRoomId,
    pages: usize,
) -> Option<(SpaceRoomList, usize)> {
    let fresh = SpaceRoomList::new(client.clone(), space_id.clone()).await;
    let mut loaded = 0;
    while loaded < pages.max(1) && !is_end(&fresh) {
        if let Err(err) = fresh.paginate().await {
            tracing::warn!(%err, "space hierarchy: refresh failed");
            return None;
        }
        loaded += 1;
    }
    Some((fresh, loaded))
}

/// Requests the next page and reports where the pagination of `space` stands: `Loading`
/// while the request is in flight, then `Idle`, or `End` when no page is left. Once the end
/// is reached no request is sent. A failed request is reported as `Failed`, and the SDK goes
/// back to idle, so the next `load_more` asks again. Returns whether a page was loaded.
async fn load_page(room_list: &SpaceRoomList, space: &RoomId, ctx: &CoreCtx) -> bool {
    if is_end(room_list) {
        emit_page(ctx, space, HierarchyPage::End);
        return false;
    }
    emit_page(ctx, space, HierarchyPage::Loading);
    let (page, loaded) = match room_list.paginate().await {
        Ok(()) if is_end(room_list) => (HierarchyPage::End, true),
        Ok(()) => (HierarchyPage::Idle, true),
        Err(err) => {
            tracing::warn!(%err, "space hierarchy: page request failed");
            (
                HierarchyPage::Failed(RoomsError::from_sdk(err).kind()),
                false,
            )
        }
    };
    emit_page(ctx, space, page);
    loaded
}

/// Whether the hierarchy of the list has no page left to load.
fn is_end(room_list: &SpaceRoomList) -> bool {
    matches!(
        room_list.pagination_state(),
        SpaceRoomListPaginationState::Idle { end_reached: true }
    )
}

/// Tells the UI where the pagination of `space` stands.
fn emit_page(ctx: &CoreCtx, space: &RoomId, page: HierarchyPage) {
    ctx.emit(Event::Rooms(RoomsEvt::SpaceChildrenPage {
        space: space.clone(),
        page,
    }));
}

/// Sends one batch of diffs to `sink`. When the channel is full, resets the sink to
/// `snapshot`, which already holds the whole batch, and drops the rest of the batch.
/// Returns `false` once the stream is dropped.
async fn send_batch(
    sink: &mut ListSink<SpaceChild>,
    snapshot: &[SpaceChild],
    diffs: Vec<ListDiff<SpaceChild>>,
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

/// Whether the user sees `row`: a hidden room is left out unless it is an invite or a knock,
/// which always show (as in the room list).
fn is_shown(row: &SpaceChild, hidden: &BTreeSet<RoomId>) -> bool {
    let hideable = !matches!(
        row.membership,
        Some(Membership::Invited | Membership::Knocked)
    );
    !(hideable && hidden.contains(&row.room))
}

/// The rows of `rows` the user sees, in order.
fn shown(rows: &[SpaceChild], hidden: &BTreeSet<RoomId>) -> Vec<SpaceChild> {
    rows.iter()
        .filter(|row| is_shown(row, hidden))
        .cloned()
        .collect()
}

/// The number of rows the user sees among the first `index` rows of `full`.
fn visible_before(full: &[SpaceChild], index: usize, hidden: &BTreeSet<RoomId>) -> usize {
    full.iter()
        .take(index)
        .filter(|row| is_shown(row, hidden))
        .count()
}

/// Applies one diff of the whole hierarchy to `full`, and returns the diff of the rows the user
/// sees, which it also applies to `visible`. A change of hidden rows gives no diff, and the
/// indices of a diff become indices among the visible rows. Returns `None` when the user sees
/// nothing change.
fn apply_visible(
    diff: ListDiff<SpaceChild>,
    full: &mut Vec<SpaceChild>,
    visible: &mut Vec<SpaceChild>,
    hidden: &BTreeSet<RoomId>,
) -> Option<ListDiff<SpaceChild>> {
    let mapped = match diff.clone() {
        ListDiff::Append(rows) => {
            let rows: Vec<SpaceChild> = rows
                .into_iter()
                .filter(|row| is_shown(row, hidden))
                .collect();
            (!rows.is_empty()).then_some(ListDiff::Append(rows))
        }
        ListDiff::Clear => Some(ListDiff::Clear),
        ListDiff::PushFront(row) => is_shown(&row, hidden).then_some(ListDiff::PushFront(row)),
        ListDiff::PushBack(row) => is_shown(&row, hidden).then_some(ListDiff::PushBack(row)),
        ListDiff::PopFront => full
            .first()
            .is_some_and(|row| is_shown(row, hidden))
            .then_some(ListDiff::PopFront),
        ListDiff::PopBack => full
            .last()
            .is_some_and(|row| is_shown(row, hidden))
            .then_some(ListDiff::PopBack),
        ListDiff::Insert { index, value } => {
            if is_shown(&value, hidden) {
                let at = visible_before(full, index, hidden);
                Some(ListDiff::Insert { index: at, value })
            } else {
                None
            }
        }
        ListDiff::Set { index, value } => full.get(index).and_then(|old| {
            let at = visible_before(full, index, hidden);
            match (is_shown(old, hidden), is_shown(&value, hidden)) {
                (true, true) => Some(ListDiff::Set { index: at, value }),
                (true, false) => Some(ListDiff::Remove { index: at }),
                (false, true) => Some(ListDiff::Insert { index: at, value }),
                (false, false) => None,
            }
        }),
        ListDiff::Remove { index } => match full.get(index) {
            Some(old) if is_shown(old, hidden) => Some(ListDiff::Remove {
                index: visible_before(full, index, hidden),
            }),
            _ => None,
        },
        ListDiff::Truncate { length } => Some(ListDiff::Truncate {
            length: visible_before(full, length, hidden),
        }),
        ListDiff::Reset(rows) => Some(ListDiff::Reset(shown(&rows, hidden))),
    };
    if let Some(Err(err)) = mapped.clone().map(|diff| diff.apply(visible)) {
        tracing::warn!(%err, "space hierarchy: diff does not apply to the visible rows");
    }
    if let Err(err) = diff.apply(full) {
        tracing::warn!(%err, "space hierarchy: diff does not apply to the snapshot");
    }
    mapped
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

/// Converts one row of the hierarchy into its list item.
fn to_vm(room: SpaceRoom) -> SpaceChild {
    SpaceChild {
        room: RoomId::from(room.room_id.as_str()),
        name: room.name.filter(|name| !name.is_empty()),
        topic: room.topic.filter(|topic| !topic.is_empty()),
        alias: room.canonical_alias.map(|alias| alias.to_string()),
        avatar: room.avatar_url.map(|uri| MxcUri::from(uri.as_str())),
        is_space: matches!(room.room_type, Some(RoomType::Space)),
        member_count: room.num_joined_members,
        membership: room.state.map(membership_of),
        suggested: room.suggested,
        children_count: room.children_count,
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
mod tests;
