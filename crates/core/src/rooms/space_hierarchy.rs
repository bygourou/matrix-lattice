//! 2.14b Spaces: hierarchy browse, the `SpaceChildren` list of one space.
//!
//! The producer owns one `SpaceRoomList` (the SDK's paginated `/hierarchy` walk of the
//! space). It fetches the first page before its first reset, then one page per
//! `load_more`. `load_more` is a command keyed by space, not by list, so it reaches the
//! producer through the [`PAGERS`] registry.

use std::collections::HashMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk::RoomState;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk_ui::spaces::{SpaceRoom, SpaceRoomList};
use tokio::sync::Notify;

use super::RoomsError;
use crate::api::rooms::{Membership, SpaceChild};
use crate::api::{Area, ListDiff, ListKey, ListSink, ListSubscription, MxcUri, RoomId, SinkState};
use crate::ctx::CoreCtx;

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
/// space into `sink` until the sink closes or the space list ends.
async fn produce(
    mut sink: ListSink<SpaceChild>,
    space: RoomId,
    pager: Arc<Pager>,
    _registration: Registration,
    ctx: CoreCtx,
) {
    let Some(client) = ctx.client() else {
        sink.reset(Vec::new()).await;
        ctx.error(Area::Rooms, None, RoomsError::NotLoggedIn.kind());
        return;
    };
    let Ok(space_id) = OwnedRoomId::try_from(space.as_str()) else {
        sink.reset(Vec::new()).await;
        ctx.error(Area::Rooms, None, RoomsError::RoomNotFound.kind());
        return;
    };

    // Holding the list keeps its hierarchy walk alive for as long as the producer runs.
    let room_list = SpaceRoomList::new(client, space_id).await;
    // The first page is part of the first reset. A failure is reported; the list stays
    // empty until a `load_more` retries.
    load_page(&room_list, &ctx).await;

    // Subscribed after the first page, so the snapshot and the batches that follow it
    // have no gap between them.
    let (initial, updates) = room_list.subscribe_to_room_updates().await;
    let mut updates = pin!(updates);
    let mut snapshot: Vec<SpaceChild> = initial.into_iter().map(to_vm).collect();
    if sink.reset(snapshot.clone()).await == SinkState::Closed {
        return;
    }

    loop {
        tokio::select! {
            batch = updates.next() => {
                let Some(batch) = batch else { return };
                let diffs = batch_to_diffs(batch, to_vm, &mut snapshot);
                if !send_batch(&mut sink, &snapshot, diffs).await {
                    return;
                }
            }
            _ = pager.more.notified() => load_page(&room_list, &ctx).await,
            () = sink.closed() => return,
        }
    }
}

/// Requests the next page. The SDK does nothing when a page is in flight or the hierarchy
/// has none left. A failed request is reported, and the SDK goes back to idle, so the next
/// `load_more` asks again.
async fn load_page(room_list: &SpaceRoomList, ctx: &CoreCtx) {
    if let Err(err) = room_list.paginate().await {
        tracing::warn!(%err, "space hierarchy: page request failed");
        ctx.error(Area::Rooms, None, RoomsError::from_sdk(err).kind());
    }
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
                tracing::warn!(%err, "space hierarchy: diff does not apply to the snapshot");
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
    use crate::api::{ErrorKind, Event, ListStream, list_channel};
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
            let error = crate::test_util::await_event(&mut rx, Duration::from_secs(5), |evt| {
                matches!(
                    evt,
                    Event::Error {
                        area: Area::Rooms,
                        ..
                    }
                )
            })
            .await;
            assert_eq!(
                error,
                Some(Event::Error {
                    area: Area::Rooms,
                    request: None,
                    kind: ErrorKind::Forbidden,
                })
            );
            // The list starts empty, then the retry fills it.
            let mut list = match stream.next().await {
                Some(ListDiff::Reset(items)) => items,
                other => panic!("the first diff is not a reset: {other:?}"),
            };
            assert!(list.is_empty());

            handler
                .handle(
                    RoomsCmd::LoadMoreSpaceChildren {
                        space: RoomId::from(SPACE),
                    },
                    &ctx,
                )
                .await;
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
            match stream.next().await {
                Some(ListDiff::Reset(items)) => assert_eq!(items.len(), 1),
                other => panic!("the first diff is not a reset: {other:?}"),
            }
            ask_more(&handler, &ctx).await;
            // No diff may follow. Absence cannot be awaited directly, so this is a short
            // bounded wait; a request sent to the server would show up within it.
            let quiet = tokio::time::timeout(Duration::from_millis(200), stream.next()).await;
            assert!(quiet.is_err(), "a diff arrived after the end: {quiet:?}");
        })
        .await
        .expect("the reset arrives within 5s");

        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }
}
