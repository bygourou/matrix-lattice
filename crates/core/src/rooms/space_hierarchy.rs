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
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomAliasId, OwnedRoomId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::rooms::RoomsCmd;
    use crate::api::{Event, ListStream, list_channel};
    use crate::ctx::AreaHandler;
    use crate::rooms::RoomsHandler;
    use crate::test_util;

    const SPACE: &str = "!hierarchy-space:b.c";
    const ALPHA: &str = "!alpha:b.c";
    const BETA: &str = "!beta:b.c";
    const GAMMA: &str = "!gamma:b.c";

    /// Sends `LoadMoreSpaceChildren` for `SPACE` through the handler.
    async fn ask_more(handler: &RoomsHandler, ctx: &CoreCtx) {
        handler
            .handle(
                RoomsCmd::LoadMoreSpaceChildren {
                    space: RoomId::from(SPACE),
                },
                ctx,
            )
            .await;
    }

    fn space_room(id: &str) -> SpaceRoom {
        SpaceRoom {
            room_id: OwnedRoomId::try_from(id).unwrap(),
            canonical_alias: None,
            name: None,
            display_name: String::new(),
            topic: None,
            avatar_url: None,
            room_type: None,
            num_joined_members: 0,
            join_rule: None,
            world_readable: None,
            guest_can_join: false,
            is_direct: None,
            children_count: 0,
            state: None,
            heroes: None,
            via: Vec::new(),
            suggested: false,
            is_dm: None,
        }
    }

    #[test]
    fn space_child_maps_a_joined_space_row() {
        let room = SpaceRoom {
            canonical_alias: Some(OwnedRoomAliasId::try_from("#work:b.c").unwrap()),
            name: Some("Work".to_owned()),
            topic: Some("Team".to_owned()),
            avatar_url: Some(OwnedMxcUri::from("mxc://b.c/avatar")),
            room_type: Some(RoomType::Space),
            num_joined_members: 7,
            children_count: 3,
            state: Some(RoomState::Joined),
            suggested: true,
            ..space_room(SPACE)
        };

        assert_eq!(
            to_vm(room),
            SpaceChild {
                room: RoomId::from(SPACE),
                name: Some("Work".to_owned()),
                topic: Some("Team".to_owned()),
                alias: Some("#work:b.c".to_owned()),
                avatar: Some(MxcUri::from("mxc://b.c/avatar")),
                is_space: true,
                member_count: 7,
                membership: Some(Membership::Joined),
                suggested: true,
                children_count: 3,
            }
        );
    }

    #[test]
    fn space_child_maps_an_unknown_room_without_state() {
        let room = SpaceRoom {
            name: Some(String::new()),
            topic: Some(String::new()),
            ..space_room(ALPHA)
        };

        assert_eq!(
            to_vm(room),
            SpaceChild {
                room: RoomId::from(ALPHA),
                name: None,
                topic: None,
                alias: None,
                avatar: None,
                is_space: false,
                member_count: 0,
                membership: None,
                suggested: false,
                children_count: 0,
            }
        );
    }

    #[test]
    fn membership_maps_all_states() {
        assert_eq!(membership_of(RoomState::Joined), Membership::Joined);
        assert_eq!(membership_of(RoomState::Invited), Membership::Invited);
        assert_eq!(membership_of(RoomState::Knocked), Membership::Knocked);
        assert_eq!(membership_of(RoomState::Left), Membership::Left);
        assert_eq!(membership_of(RoomState::Banned), Membership::Banned);
    }

    /// A `/hierarchy` chunk of `room`, with `children` as its `m.space.child` state.
    fn chunk(room: &str, name: &str, space: bool, children: &[&str]) -> Value {
        let children_state: Vec<Value> = children
            .iter()
            .map(|child| {
                json!({
                    "type": "m.space.child",
                    "state_key": child,
                    "sender": "@alice:b.c",
                    "origin_server_ts": 1,
                    "content": {"via": ["b.c"]},
                })
            })
            .collect();
        let mut chunk = json!({
            "room_id": room,
            "name": name,
            "num_joined_members": 2,
            "join_rule": "public",
            "world_readable": false,
            "guest_can_join": false,
            "children_state": children_state,
        });
        if space {
            chunk["room_type"] = json!("m.space");
        }
        chunk
    }

    /// The `/hierarchy` answer for `SPACE` and the children listed in `rooms`.
    fn page(rooms: Vec<Value>, next_batch: Option<&str>) -> Value {
        let mut body = json!({ "rooms": rooms });
        if let Some(token) = next_batch {
            body["next_batch"] = json!(token);
        }
        body
    }

    /// Mounts the hierarchy endpoint: `answer` gets the request, so it can tell the pages
    /// apart by their `from` token.
    async fn mount_hierarchy(
        server: &MatrixMockServer,
        answer: impl Fn(Option<String>) -> ResponseTemplate + Send + Sync + 'static,
    ) {
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v1/rooms/.*/hierarchy$"))
            .respond_with(move |req: &wiremock::Request| {
                let from = req
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == "from")
                    .map(|(_, value)| value.into_owned());
                answer(from)
            })
            .mount(server.server())
            .await;
    }

    /// Applies the diffs of `stream` to `list` until it holds `room`.
    async fn fold_until_listed(
        stream: &mut ListStream<SpaceChild>,
        list: &mut Vec<SpaceChild>,
        room: &str,
    ) {
        while !list.iter().any(|child| child.room == RoomId::from(room)) {
            let diff = stream.next().await.expect("the list stream ended early");
            diff.apply(list).expect("diff applies to the list");
        }
    }

    /// Waits for the next pagination state of `SPACE` and returns it.
    async fn next_page_state(rx: &mut broadcast::Receiver<Event>) -> HierarchyPage {
        let event = test_util::await_event(rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::SpaceChildrenPage { .. }))
        })
        .await;
        match event {
            Some(Event::Rooms(RoomsEvt::SpaceChildrenPage { space, page })) => {
                assert_eq!(space, RoomId::from(SPACE));
                page
            }
            other => panic!("no pagination state within 5s: {other:?}"),
        }
    }

    /// Every event already broadcast and not yet received.
    fn drained(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    /// Builds a context with `server` as the homeserver, logged in.
    async fn context(server: &MatrixMockServer, events: broadcast::Sender<Event>) -> CoreCtx {
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        // The directory lives as long as the test process; the files are not read back.
        std::mem::forget(dir);
        ctx
    }

    #[tokio::test]
    async fn hierarchy_lists_first_page_then_appends_on_load_more() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let first = page(
            vec![
                chunk(SPACE, "Hierarchy", true, &[ALPHA]),
                chunk(ALPHA, "Alpha", false, &[]),
            ],
            Some("page-2"),
        );
        let second = page(vec![chunk(BETA, "Beta", false, &[])], None);
        mount_hierarchy(&server, move |from| {
            let body = if from.as_deref() == Some("page-2") {
                &second
            } else {
                &first
            };
            ResponseTemplate::new(200).set_body_json(body)
        })
        .await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        tokio::time::timeout(Duration::from_secs(5), async {
            // The first page is loading, then more pages are left.
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::Loading);
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::Idle);

            // The first reset holds the children of the first page: the space is not its own child.
            let mut list = match stream.next().await {
                Some(ListDiff::Reset(items)) => items,
                other => panic!("the first diff is not a reset: {other:?}"),
            };
            assert_eq!(
                list,
                vec![SpaceChild {
                    room: RoomId::from(ALPHA),
                    name: Some("Alpha".to_owned()),
                    topic: None,
                    alias: None,
                    avatar: None,
                    is_space: false,
                    member_count: 2,
                    membership: None,
                    suggested: false,
                    children_count: 0,
                }]
            );

            handler
                .handle(
                    RoomsCmd::LoadMoreSpaceChildren {
                        space: RoomId::from(SPACE),
                    },
                    &ctx,
                )
                .await;
            fold_until_listed(&mut stream, &mut list, BETA).await;
            let rooms: Vec<RoomId> = list.iter().map(|child| child.room.clone()).collect();
            assert_eq!(rooms, [RoomId::from(ALPHA), RoomId::from(BETA)]);

            // The last page loads: the hierarchy has no page left.
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::Loading);
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::End);
        })
        .await
        .expect("both pages arrive within 5s");
    }

    #[tokio::test]
    async fn hierarchy_page_error_is_reported_and_load_more_retries() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        // The first request is refused; the retry gets the last page.
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let last = page(vec![chunk(BETA, "Beta", false, &[])], None);
        mount_hierarchy(&server, move |_| {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                ResponseTemplate::new(403).set_body_json(json!({
                    "errcode": "M_FORBIDDEN",
                    "error": "not allowed",
                }))
            } else {
                ResponseTemplate::new(200).set_body_json(&last)
            }
        })
        .await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        tokio::time::timeout(Duration::from_secs(5), async {
            // The list starts empty: the first reset comes after the failed page was reported.
            let mut list = match stream.next().await {
                Some(ListDiff::Reset(items)) => items,
                other => panic!("the first diff is not a reset: {other:?}"),
            };
            assert!(list.is_empty());
            // The failure is a pagination state, not an error event.
            let states: Vec<Event> = drained(&mut rx);
            let pages: Vec<HierarchyPage> = states
                .iter()
                .filter_map(|evt| match evt {
                    Event::Rooms(RoomsEvt::SpaceChildrenPage { page, .. }) => Some(page.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(pages.len(), 2, "unexpected events: {states:?}");
            assert_eq!(pages[0], HierarchyPage::Loading);
            assert!(
                matches!(pages[1], HierarchyPage::Failed(_)),
                "the failed page is not reported: {:?}",
                pages[1]
            );
            assert!(
                !states.iter().any(|evt| matches!(evt, Event::Error { .. })),
                "a failed page must not send Event::Error: {states:?}"
            );

            handler
                .handle(
                    RoomsCmd::LoadMoreSpaceChildren {
                        space: RoomId::from(SPACE),
                    },
                    &ctx,
                )
                .await;
            // The retry loads the last page.
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::Loading);
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::End);
            fold_until_listed(&mut stream, &mut list, BETA).await;
        })
        .await
        .expect("the retry arrives within 5s");
    }

    #[tokio::test]
    async fn load_more_during_a_page_loads_one_more_page() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let first = page(vec![chunk(ALPHA, "Alpha", false, &[])], Some("page-2"));
        let second = page(vec![chunk(BETA, "Beta", false, &[])], Some("page-3"));
        let third = page(vec![chunk(GAMMA, "Gamma", false, &[])], None);
        // Tokens of the requests seen, and a signal that page 2 has been asked for. Page 2
        // is slow, so a second `load_more` arrives while it is in flight.
        let seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let log = Arc::clone(&seen);
        let page_two_asked = Arc::new(Notify::new());
        let signal = Arc::clone(&page_two_asked);
        mount_hierarchy(&server, move |from| {
            log.lock().unwrap().push(from.clone());
            match from.as_deref() {
                None => ResponseTemplate::new(200).set_body_json(&first),
                Some("page-2") => {
                    signal.notify_one();
                    ResponseTemplate::new(200)
                        .set_body_json(&second)
                        .set_delay(Duration::from_millis(300))
                }
                _ => ResponseTemplate::new(200).set_body_json(&third),
            }
        })
        .await;
        let (events, _rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        tokio::time::timeout(Duration::from_secs(5), async {
            let mut list = match stream.next().await {
                Some(ListDiff::Reset(items)) => items,
                other => panic!("the first diff is not a reset: {other:?}"),
            };
            ask_more(&handler, &ctx).await;
            page_two_asked.notified().await;
            // Page 2 is still in flight: this request must not be lost.
            ask_more(&handler, &ctx).await;
            fold_until_listed(&mut stream, &mut list, GAMMA).await;
            let rooms: Vec<RoomId> = list.iter().map(|child| child.room.clone()).collect();
            assert_eq!(
                rooms,
                [RoomId::from(ALPHA), RoomId::from(BETA), RoomId::from(GAMMA)]
            );
        })
        .await
        .expect("three pages arrive within 5s");

        // Exactly one request per page: the queued request did not ask for a page twice.
        assert_eq!(
            *seen.lock().unwrap(),
            vec![None, Some("page-2".to_owned()), Some("page-3".to_owned())]
        );
    }

    #[tokio::test]
    async fn load_more_after_the_end_sends_no_request() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&requests);
        let only = page(vec![chunk(ALPHA, "Alpha", false, &[])], None);
        mount_hierarchy(&server, move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(&only)
        })
        .await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        tokio::time::timeout(Duration::from_secs(5), async {
            // The only page is also the last one.
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::Loading);
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::End);
            match stream.next().await {
                Some(ListDiff::Reset(items)) => assert_eq!(items.len(), 1),
                other => panic!("the first diff is not a reset: {other:?}"),
            }
            ask_more(&handler, &ctx).await;
            // The request is answered with the end, without a request to the server.
            assert_eq!(next_page_state(&mut rx).await, HierarchyPage::End);
            // No diff may follow. Absence cannot be awaited directly, so this is a short
            // bounded wait; a request sent to the server would show up within it.
            let quiet = tokio::time::timeout(Duration::from_millis(200), stream.next()).await;
            assert!(quiet.is_err(), "a diff arrived after the end: {quiet:?}");
        })
        .await
        .expect("the reset arrives within 5s");

        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }

    /// Applies the diffs of `stream` to `list` until its rows are `rooms`, in order.
    async fn fold_until_rooms(
        stream: &mut ListStream<SpaceChild>,
        list: &mut Vec<SpaceChild>,
        rooms: &[&str],
    ) {
        let wanted: Vec<RoomId> = rooms.iter().map(|room| RoomId::from(*room)).collect();
        loop {
            let rows: Vec<RoomId> = list.iter().map(|child| child.room.clone()).collect();
            if rows == wanted {
                return;
            }
            let diff = stream.next().await.expect("the list stream ended early");
            diff.apply(list).expect("diff applies to the list");
        }
    }

    /// A space with two children, on one page, for the hidden-room tests.
    async fn two_children_server() -> MatrixMockServer {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let body = page(
            vec![
                chunk(SPACE, "Hierarchy", true, &[ALPHA, BETA]),
                chunk(ALPHA, "Alpha", false, &[]),
                chunk(BETA, "Beta", false, &[]),
            ],
            None,
        );
        mount_hierarchy(&server, move |_| {
            ResponseTemplate::new(200).set_body_json(&body)
        })
        .await;
        server
    }

    /// A child hidden before the list is subscribed is left out of its first reset.
    #[tokio::test]
    async fn hierarchy_drops_hidden_child() {
        let server = two_children_server().await;
        let (events, _rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;
        ctx.set_hidden_rooms(BTreeSet::from([RoomId::from(ALPHA)]));

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        let mut list = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(5),
            fold_until_rooms(&mut stream, &mut list, &[BETA]),
        )
        .await
        .expect("the hierarchy arrives within 5s");
    }

    /// Hiding a child takes it out of the open hierarchy, and clearing the hidden set brings
    /// it back in its place.
    #[tokio::test]
    async fn hierarchy_refilters_when_hidden_set_changes() {
        let server = two_children_server().await;
        let (events, _rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;

        let mut list = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            fold_until_rooms(&mut stream, &mut list, &[ALPHA, BETA]).await;
            ctx.set_hidden_rooms(BTreeSet::from([RoomId::from(ALPHA)]));
            fold_until_rooms(&mut stream, &mut list, &[BETA]).await;
            ctx.set_hidden_rooms(BTreeSet::new());
            fold_until_rooms(&mut stream, &mut list, &[ALPHA, BETA]).await;
        })
        .await
        .expect("the hierarchy refilters within 5s");
    }

    #[tokio::test(start_paused = true)]
    async fn debounce_waits_for_a_quiet_moment_but_not_forever() {
        let mut debounce = Debounce::default();
        assert_eq!(debounce.due(), None);

        let start = Instant::now();
        debounce.touch(start);
        assert_eq!(debounce.due(), Some(start + REFRESH_QUIET));

        // Each new change pushes the refresh back...
        tokio::time::advance(Duration::from_millis(300)).await;
        debounce.touch(Instant::now());
        assert_eq!(
            debounce.due(),
            Some(start + Duration::from_millis(300) + REFRESH_QUIET)
        );

        // ...but a steady stream of changes cannot hold it past the cap.
        for _ in 0..20 {
            tokio::time::advance(Duration::from_millis(400)).await;
            debounce.touch(Instant::now());
        }
        assert_eq!(debounce.due(), Some(start + REFRESH_MAX));

        debounce.clear();
        assert_eq!(debounce.due(), None);
    }

    /// A raw `/sync` answer that puts `SPACE` in the joined rooms with `state` as its state.
    fn sync_body(state: Vec<Value>) -> Value {
        json!({
            "next_batch": "s1",
            "rooms": {"join": {SPACE: {"state": {"events": state}}}},
        })
    }

    fn state_event(kind: &str, key: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": key,
            "sender": "@alice:b.c",
            "origin_server_ts": 1,
            "event_id": format!("$evt-{kind}-{key}"),
            "content": content,
        })
    }

    /// The next answer of `/sync`, and a way to run one.
    #[derive(Clone)]
    struct SyncScript(Arc<Mutex<Value>>);

    impl SyncScript {
        async fn mount(server: &MatrixMockServer) -> Self {
            let next = Arc::new(Mutex::new(sync_body(Vec::new())));
            let answer = Arc::clone(&next);
            Mock::given(method("GET"))
                .and(path_regex(r"^/_matrix/client/v3/sync$"))
                .respond_with(move |_: &wiremock::Request| {
                    ResponseTemplate::new(200).set_body_json(answer.lock().unwrap().clone())
                })
                .mount(server.server())
                .await;
            Self(next)
        }

        /// Runs one `/sync` that answers `state` as the state of the space.
        async fn run(&self, client: &Client, state: Vec<Value>) {
            // A response with the token of the last one is skipped by the SDK.
            static TOKEN: AtomicUsize = AtomicUsize::new(0);
            let mut body = sync_body(state);
            body["next_batch"] = json!(format!("s{}", TOKEN.fetch_add(1, Ordering::SeqCst)));
            *self.0.lock().unwrap() = body;
            client
                .sync_once(matrix_sdk::config::SyncSettings::default())
                .await
                .expect("sync");
        }
    }

    /// A child added to the open space shows up without reopening it, from one refresh for the
    /// burst, and an unrelated state event of the space asks for none.
    #[tokio::test]
    async fn hierarchy_follows_children_added_while_open() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let requests = Arc::new(AtomicUsize::new(0));
        let children: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(vec![ALPHA]));
        {
            let (requests, children) = (Arc::clone(&requests), Arc::clone(&children));
            mount_hierarchy(&server, move |_| {
                requests.fetch_add(1, Ordering::SeqCst);
                let children = children.lock().unwrap().clone();
                let mut rooms = vec![chunk(SPACE, "Hierarchy", true, &children)];
                rooms.extend(children.iter().map(|room| chunk(room, room, false, &[])));
                ResponseTemplate::new(200).set_body_json(page(rooms, None))
            })
            .await;
        }
        let (events, _rx) = broadcast::channel(64);
        let ctx = context(&server, events).await;
        let client = ctx.client().expect("client");
        let sync = SyncScript::mount(&server).await;
        sync.run(&client, Vec::new()).await;

        let handler = RoomsHandler::default();
        let (sink, mut stream) = list_channel::<SpaceChild>(16);
        handler
            .subscribe_list(
                ListSubscription::new(ListKey::SpaceChildren(RoomId::from(SPACE)), sink),
                &ctx,
            )
            .await;
        let mut list = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(5),
            fold_until_rooms(&mut stream, &mut list, &[ALPHA]),
        )
        .await
        .expect("the first page arrives within 5s");
        assert_eq!(requests.load(Ordering::SeqCst), 1);

        // A state event that is not a child changes nothing and asks for nothing.
        sync.run(
            &client,
            vec![state_event("m.room.topic", "", json!({"topic": "new"}))],
        )
        .await;

        // Two children in one sync make one refresh.
        children.lock().unwrap().extend([BETA, GAMMA]);
        sync.run(
            &client,
            vec![
                state_event("m.space.child", BETA, json!({"via": ["b.c"]})),
                state_event("m.space.child", GAMMA, json!({"via": ["b.c"]})),
            ],
        )
        .await;
        tokio::time::timeout(
            Duration::from_secs(5),
            fold_until_rooms(&mut stream, &mut list, &[ALPHA, BETA, GAMMA]),
        )
        .await
        .expect("the new children arrive within 5s");
        assert_eq!(requests.load(Ordering::SeqCst), 2);

        // A child removed (its event emptied) goes away too.
        children.lock().unwrap().retain(|room| *room != BETA);
        sync.run(&client, vec![state_event("m.space.child", BETA, json!({}))])
            .await;
        tokio::time::timeout(
            Duration::from_secs(5),
            fold_until_rooms(&mut stream, &mut list, &[ALPHA, GAMMA]),
        )
        .await
        .expect("the removal arrives within 5s");
    }

    const R0: &str = "!r0:b.c";
    const R1: &str = "!r1:b.c";
    const R2: &str = "!r2:b.c";
    const R3: &str = "!r3:b.c";
    const R4: &str = "!r4:b.c";
    const R5: &str = "!r5:b.c";
    const R6: &str = "!r6:b.c";
    const R7: &str = "!r7:b.c";
    const R8: &str = "!r8:b.c";
    const R9: &str = "!r9:b.c";
    const R10: &str = "!r10:b.c";

    /// A row of the hierarchy: `room` with our membership `membership`.
    fn child(room: &str, membership: Option<Membership>) -> SpaceChild {
        SpaceChild {
            room: RoomId::from(room),
            name: None,
            topic: None,
            alias: None,
            avatar: None,
            is_space: false,
            member_count: 0,
            membership,
            suggested: false,
            children_count: 0,
        }
    }

    /// A joined row of the hierarchy.
    fn row(room: &str) -> SpaceChild {
        child(room, Some(Membership::Joined))
    }

    /// Hidden rows at the start, middle and end of the full list used by the table test.
    fn mid_hidden() -> BTreeSet<RoomId> {
        [R0, R2, R4, R6].into_iter().map(RoomId::from).collect()
    }

    /// Invites and knocks are never hidden; other rows (joined, left, unknown) are.
    #[test]
    fn hierarchy_keeps_hidden_invited_child() {
        let hidden: BTreeSet<RoomId> = ["!invite:b.c", "!knock:b.c", "!unknown:b.c", "!left:b.c"]
            .into_iter()
            .map(RoomId::from)
            .collect();
        let rows = vec![
            child("!invite:b.c", Some(Membership::Invited)),
            child("!knock:b.c", Some(Membership::Knocked)),
            child("!unknown:b.c", None),
            child("!left:b.c", Some(Membership::Left)),
        ];

        assert_eq!(
            shown(&rows, &hidden),
            vec![rows[0].clone(), rows[1].clone()]
        );
    }

    /// Checks one step: `diff` applied to `full` with `hidden` rows. The visible list must equal
    /// `shown` of the new full list, and the diff returned must replay the change on the old
    /// visible list.
    fn check_step(
        name: &str,
        mut full: Vec<SpaceChild>,
        hidden: &BTreeSet<RoomId>,
        diff: ListDiff<SpaceChild>,
    ) {
        let mut visible = shown(&full, hidden);
        let before = visible.clone();

        let mapped = apply_visible(diff, &mut full, &mut visible, hidden);

        assert_eq!(
            visible,
            shown(&full, hidden),
            "{name}: the visible list drifted from the full list"
        );
        let mut replayed = before;
        if let Some(mapped) = mapped {
            mapped
                .apply(&mut replayed)
                .unwrap_or_else(|err| panic!("{name}: the returned diff does not apply: {err}"));
        }
        assert_eq!(
            replayed, visible,
            "{name}: the returned diff does not replay the change"
        );
    }

    /// Every kind of diff, with hidden rows at the start, middle and end of the list: after each
    /// step the visible list is the shown rows of the full list.
    #[test]
    fn apply_visible_follows_the_full_list_for_every_diff() {
        let full = || {
            vec![
                row(R0),
                row(R1),
                row(R2),
                row(R3),
                row(R4),
                child(R6, Some(Membership::Invited)),
            ]
        };
        let hidden = mid_hidden();
        let steps: Vec<(&str, ListDiff<SpaceChild>)> = vec![
            (
                "insert a hidden row at the start",
                ListDiff::Insert {
                    index: 0,
                    value: row(R0),
                },
            ),
            (
                "insert a shown row in the middle",
                ListDiff::Insert {
                    index: 2,
                    value: row(R7),
                },
            ),
            (
                "insert a shown row at the end",
                ListDiff::Insert {
                    index: 6,
                    value: row(R8),
                },
            ),
            (
                "insert a hidden row in the middle",
                ListDiff::Insert {
                    index: 3,
                    value: row(R2),
                },
            ),
            (
                "remove the hidden row at the start",
                ListDiff::Remove { index: 0 },
            ),
            (
                "remove a shown row in the middle",
                ListDiff::Remove { index: 1 },
            ),
            (
                "remove the hidden row at the end",
                ListDiff::Remove { index: 4 },
            ),
            (
                "set a hidden row to a shown one",
                ListDiff::Set {
                    index: 0,
                    value: row(R5),
                },
            ),
            (
                "set a shown row to a hidden one",
                ListDiff::Set {
                    index: 3,
                    value: row(R0),
                },
            ),
            (
                "set a shown row to a shown one",
                ListDiff::Set {
                    index: 1,
                    value: row(R5),
                },
            ),
            (
                "set a hidden row to a hidden one",
                ListDiff::Set {
                    index: 2,
                    value: row(R4),
                },
            ),
            (
                "push a shown row to the front",
                ListDiff::PushFront(row(R7)),
            ),
            (
                "push a hidden row to the front",
                ListDiff::PushFront(row(R0)),
            ),
            ("push a shown row to the back", ListDiff::PushBack(row(R7))),
            ("push a hidden row to the back", ListDiff::PushBack(row(R4))),
            ("pop the hidden front row", ListDiff::PopFront),
            ("pop the shown back row", ListDiff::PopBack),
            (
                "append shown and hidden rows",
                ListDiff::Append(vec![row(R7), row(R0)]),
            ),
            ("append hidden rows only", ListDiff::Append(vec![row(R0)])),
            (
                "truncate past the hidden rows",
                ListDiff::Truncate { length: 3 },
            ),
            ("truncate to nothing", ListDiff::Truncate { length: 0 }),
            ("clear", ListDiff::Clear),
            (
                "reset",
                ListDiff::Reset(vec![
                    row(R0),
                    row(R9),
                    row(R2),
                    child(R10, Some(Membership::Invited)),
                ]),
            ),
        ];

        for (name, diff) in steps {
            check_step(name, full(), &hidden, diff);
        }
    }

    /// The front and back pops, when the row they remove is shown or hidden.
    #[test]
    fn apply_visible_pops_follow_the_removed_row() {
        let hidden = mid_hidden();
        let list = vec![row(R1), row(R0)];

        check_step(
            "pop a shown front row",
            list.clone(),
            &hidden,
            ListDiff::PopFront,
        );
        check_step("pop a hidden back row", list, &hidden, ListDiff::PopBack);
    }
}
