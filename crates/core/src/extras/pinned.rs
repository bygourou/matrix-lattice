//! The pinned rooms of the account (W10 pin rooms), persisted in the extras store. Their live
//! summaries (name, avatar, unread and highlight counts) are pushed to the UI for the space bar
//! buttons. Pinning works whether the PinRooms feature is on or not. The handler in `mod.rs` only
//! dispatches here.

use std::sync::Arc;

use matrix_sdk::RoomState;
use matrix_sdk_base::RoomInfoNotableUpdate;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use crate::api::extras::PinnedRoom;
use crate::api::{Area, Event, ExtrasEvt, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::ExtrasStore;
use crate::rooms::{unread_mentions, unread_messages};

/// Key of the watcher task that follows the pinned rooms.
const WATCH_TASK: &str = "extras-pinned";

/// Handles `ExtrasCmd::PinRoom`: stores the room, then answers with the pinned rooms.
pub(super) async fn pin(state: &Arc<StoreState>, request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let result = write_then_read(state, ctx, move |store| store.pin_room(&room)).await;
    answer(state, request, result, ctx).await;
}

/// Handles `ExtrasCmd::UnpinRoom`: removes the room, then answers with the pinned rooms.
pub(super) async fn unpin(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    ctx: &CoreCtx,
) {
    let result = write_then_read(state, ctx, move |store| store.unpin_room(&room)).await;
    answer(state, request, result, ctx).await;
}

/// Handles `ExtrasCmd::GetPinnedRooms`: answers with the pinned rooms.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = read(state, ctx).await;
    answer(state, request, result, ctx).await;
}

/// Publishes the pinned rooms of the account to the watcher, and returns them. Returns `None`
/// and publishes nothing when `store` is not the cached store of the logged-in account: a logout
/// or a login may have happened while the store was used. The check, the read and the publish
/// run under the cache lock, which the watcher also takes to clear the cache: a publish of an
/// earlier write can then never land after a later one.
pub(super) fn publish(
    state: &StoreState,
    ctx: &CoreCtx,
    store: &ExtrasStore,
) -> Result<Option<Vec<RoomId>>, ExtrasError> {
    let cache = features::lock(&state.cache);
    if !is_current(cache.as_ref(), ctx) {
        return Ok(None);
    }
    let ids = store.pinned_rooms()?;
    state.pinned.send_replace(ids.clone());
    Ok(Some(ids))
}

/// Whether the cached store belongs to the logged-in account.
fn is_current(cached: Option<&(String, Arc<ExtrasStore>)>, ctx: &CoreCtx) -> bool {
    match (cached, features::logged_in_user(ctx)) {
        (Some((owner, _)), Some(user)) => *owner == user,
        _ => false,
    }
}

/// The live summaries of the joined rooms among `ids`, in the same order. A room that is not
/// joined (left, unknown) stays stored but is left out. Reads the client cache; a DM whose
/// member is not stored yet may fetch the member list for its avatar. Empty unless the cached
/// store belongs to the logged-in account, so the pinned rooms of one account are never
/// summarised with the client of another. The cache lock is held meanwhile, which keeps a logout
/// from ending between the check and the read.
pub(super) async fn summaries(
    state: &StoreState,
    ctx: &CoreCtx,
    ids: &[RoomId],
) -> Vec<PinnedRoom> {
    let client = {
        let cache = features::lock(&state.cache);
        if !is_current(cache.as_ref(), ctx) {
            return Vec::new();
        }
        let Some(client) = ctx.client() else {
            return Vec::new();
        };
        client
    };
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        let Ok(room_id) = matrix_sdk::ruma::RoomId::parse(id.as_str()) else {
            continue;
        };
        let Some(room) = client.get_room(&room_id) else {
            continue;
        };
        if !matches!(room.state(), RoomState::Joined) {
            continue;
        }
        let name = room.cached_display_name().map_or_else(
            || id.as_str().to_owned(),
            |name| crate::rooms::name::name_text(&name),
        );
        rows.push(PinnedRoom {
            room: id.clone(),
            name,
            avatar: crate::rooms::room_avatar(&room).await,
            unread_count: unread_messages(&room),
            highlight_count: unread_mentions(&room),
        });
    }
    rows
}

/// Starts the watcher that pushes the summaries of the pinned rooms when they change.
pub(super) fn watch(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let task = tokio::spawn(run_watch(Arc::clone(state), ctx.clone()));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Handles `ExtrasCmd::PinRoom` and `UnpinRoom` writes and reads: applies `write`, publishes the
/// pinned rooms, and returns them after the change. Fails with `NoAccount` when the account
/// changed before the publish: the write then went to the store of the account it was for.
async fn write_then_read(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    write: impl FnOnce(&ExtrasStore) -> Result<(), ExtrasError> + Send + 'static,
) -> Result<Vec<RoomId>, ExtrasError> {
    let store = features::account_store(state, ctx).await?;
    let (state, ctx) = (Arc::clone(state), ctx.clone());
    features::blocking(move || {
        write(&store)?;
        publish(&state, &ctx, &store)?.ok_or(ExtrasError::NoAccount)
    })
    .await
}

/// The pinned rooms of the logged-in account.
async fn read(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<Vec<RoomId>, ExtrasError> {
    let store = features::account_store(state, ctx).await?;
    features::blocking(move || store.pinned_rooms()).await
}

/// Emits the answer to a request, or the error the UI can show.
async fn answer(
    state: &StoreState,
    request: RequestId,
    result: Result<Vec<RoomId>, ExtrasError>,
    ctx: &CoreCtx,
) {
    match result {
        Ok(ids) => ctx.emit(Event::Extras(ExtrasEvt::PinnedRooms {
            request: Some(request),
            rooms: summaries(state, ctx, &ids).await,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Follows the account and its pinned rooms. A room info update of a pinned room pushes its new
/// summary. A change of the pinned set or of the client pushes the summaries too. Each push
/// happens only when the summaries differ from the last ones pushed or answered, so a command
/// answer followed by the same change is not sent twice in a row.
async fn run_watch(state: Arc<StoreState>, ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    let mut pinned = state.pinned.subscribe();
    let mut notable = notable_updates(&changes);
    let mut last = {
        let ids = pinned.borrow().clone();
        summaries(&state, &ctx, &ids).await
    };
    loop {
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
                notable = notable_updates(&changes);
                refresh(&state, &ctx, &pinned, &mut last).await;
            }
            changed = pinned.changed() => {
                if changed.is_err() {
                    return;
                }
                refresh(&state, &ctx, &pinned, &mut last).await;
            }
            update = next_update(&mut notable), if notable.is_some() => {
                match update {
                    Ok(update) => {
                        if is_pinned(&pinned.borrow(), &update.room_id) {
                            refresh(&state, &ctx, &pinned, &mut last).await;
                        }
                    }
                    // Updates were missed: the summaries may have changed in any room.
                    Err(RecvError::Lagged(_)) => refresh(&state, &ctx, &pinned, &mut last).await,
                    // The client is gone: wait for the next client change instead of spinning.
                    Err(RecvError::Closed) => notable = None,
                }
            }
        }
    }
}

/// Recomputes the summaries of the pinned rooms and pushes them when they differ from `last`.
async fn refresh(
    state: &StoreState,
    ctx: &CoreCtx,
    pinned: &watch::Receiver<Vec<RoomId>>,
    last: &mut Vec<PinnedRoom>,
) {
    // The copy releases the watch lock before the cache lock is taken in `summaries`.
    let ids = pinned.borrow().clone();
    let fresh = summaries(state, ctx, &ids).await;
    if fresh != *last {
        ctx.emit(Event::Extras(ExtrasEvt::PinnedRooms {
            request: None,
            rooms: fresh.clone(),
        }));
        *last = fresh;
    }
}

/// The notable updates of the logged-in client, `None` without one.
fn notable_updates(
    changes: &watch::Receiver<Option<matrix_sdk::Client>>,
) -> Option<broadcast::Receiver<RoomInfoNotableUpdate>> {
    let client = changes.borrow().clone();
    client.map(|client| client.room_info_notable_update_receiver())
}

/// The next notable update, pending forever when there is no receiver.
async fn next_update(
    notable: &mut Option<broadcast::Receiver<RoomInfoNotableUpdate>>,
) -> Result<RoomInfoNotableUpdate, RecvError> {
    match notable {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

/// Whether `room` is one of the pinned rooms.
fn is_pinned(pinned: &[RoomId], room: &matrix_sdk::ruma::OwnedRoomId) -> bool {
    pinned.iter().any(|id| id.as_str() == room.as_str())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::publish;
    use crate::api::extras::PinnedRoom;
    use crate::api::{Event, ExtrasCmd, ExtrasEvt, RequestId, RoomId};
    use crate::ctx::{AreaHandler, CoreCtx};
    use crate::extras::ExtrasHandler;
    use crate::extras::ExtrasStore;
    use crate::extras::features::{self, StoreState, lock};
    use crate::test_util::{self, await_event};

    /// A context in `dir` with the in-memory fakes of `test_util`, logged in to `server`.
    async fn logged_in(
        dir: &Path,
        server: &MatrixMockServer,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir), events);
        ctx.set_client(Some(server.client_builder().build().await));
        (ctx, rx)
    }

    /// The answer to `request`: a `PinnedRooms` answer, or an error with it.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::PinnedRooms {
                request: Some(r), ..
            })
            | Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// Sends `cmd` to the handler and returns the answer it gets.
    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        next_answer(rx, request).await
    }

    /// The pinned rooms of an answer to `request`, panicking on anything else.
    fn rooms_of(answer: Option<Event>) -> Vec<PinnedRoom> {
        match answer {
            Some(Event::Extras(ExtrasEvt::PinnedRooms { rooms, .. })) => rooms,
            other => panic!("expected PinnedRooms, got {other:?}"),
        }
    }

    /// The room IDs of pinned summaries, in order.
    fn ids_of(rooms: &[PinnedRoom]) -> Vec<RoomId> {
        rooms.iter().map(|room| room.room.clone()).collect()
    }

    #[tokio::test]
    async fn pin_then_get_answers_in_order_with_unknown_rooms_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let (b, a) = (
            RoomId::from("!b:example.org"),
            RoomId::from("!a:example.org"),
        );
        let pin_b = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::PinRoom {
                request: pin_b,
                room: b.clone(),
            },
            pin_b,
        )
        .await;
        assert!(rooms_of(answer).is_empty());
        let pin_a = RequestId::next();
        send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::PinRoom {
                request: pin_a,
                room: a.clone(),
            },
            pin_a,
        )
        .await;
        let get = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetPinnedRooms { request: get },
            get,
        )
        .await;

        // Unknown rooms are stored, not listed.
        assert!(rooms_of(answer).is_empty());
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        assert_eq!(store.pinned_rooms().unwrap(), vec![b, a]);
    }

    #[tokio::test]
    async fn pinned_joined_rooms_listed_in_pin_order() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_a = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
        let room_b = matrix_sdk::ruma::RoomId::parse("!b:localhost").unwrap();
        server.sync_joined_room(&client, &room_a).await;
        server.sync_joined_room(&client, &room_b).await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let handler = ExtrasHandler::default();
        let (b, a) = (RoomId::from("!b:localhost"), RoomId::from("!a:localhost"));
        for room in [b.clone(), a.clone()] {
            let request = RequestId::next();
            let cmd = ExtrasCmd::PinRoom { request, room };
            send(&handler, &ctx, &mut rx, cmd, request).await;
        }
        let get = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetPinnedRooms { request: get },
            get,
        )
        .await;

        assert_eq!(ids_of(&rooms_of(answer)), vec![b, a]);
    }

    #[tokio::test]
    async fn unpin_answers_without_room() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let unpin = RequestId::next();
        let cmd = ExtrasCmd::UnpinRoom {
            request: unpin,
            room: RoomId::from("!never:example.org"),
        };

        let answer = send(&handler, &ctx, &mut rx, cmd, unpin).await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::PinnedRooms {
                request: Some(unpin),
                rooms: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn unpin_removes_pinned_joined_room_from_answer() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
        server.sync_joined_room(&client, &room).await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        let handler = ExtrasHandler::default();
        let a = RoomId::from("!a:localhost");
        let pin = RequestId::next();
        let pinned = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::PinRoom {
                request: pin,
                room: a.clone(),
            },
            pin,
        )
        .await;
        assert_eq!(ids_of(&rooms_of(pinned)), vec![a.clone()]);
        let unpin = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::UnpinRoom {
                request: unpin,
                room: a,
            },
            unpin,
        )
        .await;

        assert!(rooms_of(answer).is_empty());
    }

    #[tokio::test]
    async fn watcher_pushes_summaries_when_pinned_set_changes() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
        server.sync_joined_room(&client, &room).await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::PinnedRooms { request: None, .. })
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the pinned rooms");
        let pin = RequestId::next();
        // The answer and the watcher push may come in either order: only the push is awaited.
        handler
            .handle(
                ExtrasCmd::PinRoom {
                    request: pin,
                    room: RoomId::from("!a:localhost"),
                },
                &ctx,
            )
            .await;

        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::PinnedRooms { request: None, rooms }) if !rooms.is_empty()
            )
        })
        .await;
        assert_eq!(
            ids_of(&rooms_of(pushed)),
            vec![RoomId::from("!a:localhost")]
        );
    }

    #[tokio::test]
    async fn publish_skipped_when_account_changed() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = logged_in(dir.path(), &server).await;
        let user = ctx.client().unwrap().user_id().unwrap().to_string();
        let store =
            Arc::new(ExtrasStore::open(&dir.path().join("extras.sqlite"), "passphrase").unwrap());
        let room = RoomId::from("!general:example.org");
        store.pin_room(&room).unwrap();
        let state = StoreState::default();

        // The cache holds another account: nothing is published for the logged-in one.
        *lock(&state.cache) = Some(("@other:example.org".to_owned(), Arc::clone(&store)));
        assert_eq!(publish(&state, &ctx, &store).unwrap(), None);
        assert!(state.pinned.borrow().is_empty());

        // Nothing is cached: nothing is published.
        *lock(&state.cache) = None;
        assert_eq!(publish(&state, &ctx, &store).unwrap(), None);
        assert!(state.pinned.borrow().is_empty());

        // The cache holds the logged-in account: its pinned rooms are published.
        *lock(&state.cache) = Some((user, Arc::clone(&store)));
        assert_eq!(
            publish(&state, &ctx, &store).unwrap(),
            Some(vec![room.clone()])
        );
        assert_eq!(*state.pinned.borrow(), vec![room]);

        // Logged out while the store is still cached: the published set is not replaced.
        ctx.set_client(None);
        assert_eq!(publish(&state, &ctx, &store).unwrap(), None);
        assert_eq!(
            *state.pinned.borrow(),
            vec![RoomId::from("!general:example.org")]
        );
    }

    #[tokio::test]
    async fn logout_pushes_empty_pinned_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let room = matrix_sdk::ruma::RoomId::parse("!a:localhost").unwrap();
        server.sync_joined_room(&client, &room).await;
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        // The watcher pushes the login state first (nothing is pinned yet).
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::PinnedRooms { request: None, .. })
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the pinned rooms");
        let pin = RequestId::next();
        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::PinRoom {
                request: pin,
                room: RoomId::from("!a:localhost"),
            },
            pin,
        )
        .await;
        assert_eq!(
            ids_of(&rooms_of(answer)),
            vec![RoomId::from("!a:localhost")]
        );

        ctx.set_client(None);

        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::PinnedRooms { request: None, rooms }) if rooms.is_empty()
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::PinnedRooms {
                request: None,
                rooms: Vec::new(),
            }))
        );
        // The push above may come from the pinned rooms watcher, just before the features watcher
        // clears the published list.
        let mut published = handler.state.pinned.subscribe();
        let cleared = published.wait_for(Vec::is_empty);
        let cleared = tokio::time::timeout(Duration::from_secs(5), cleared).await;
        assert!(matches!(cleared, Ok(Ok(_))), "still published");
    }
}
