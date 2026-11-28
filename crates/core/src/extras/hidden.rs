//! The rooms hidden by the account (W10 hide room), persisted in the extras store. They are
//! published to `CoreCtx::set_hidden_rooms` only while the HideRoom feature is on. The handler in
//! `mod.rs` only dispatches here.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::api::extras::{FeatureId, HiddenRoom};
use crate::api::{Area, Event, ExtrasEvt, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::ExtrasStore;

/// Handles `ExtrasCmd::HideRoom`: stores the room, then answers with the hidden rooms.
pub(super) async fn hide(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    name: String,
    ctx: &CoreCtx,
) {
    let name = if name.is_empty() {
        room_name(ctx, &room)
    } else {
        name
    };
    let result = write_then_read(state, ctx, move |store| store.hide_room(&room, &name)).await;
    answer(request, result, ctx);
}

/// The cached display name of `room`, else its ID (no network call).
fn room_name(ctx: &CoreCtx, room: &RoomId) -> String {
    ctx.client()
        .zip(matrix_sdk::ruma::RoomId::parse(room.as_str()).ok())
        .and_then(|(client, id)| client.get_room(&id))
        .and_then(|room| room.cached_display_name())
        .map(|name| crate::rooms::name::name_text(&name))
        .unwrap_or_else(|| room.as_str().to_owned())
}

/// Handles `ExtrasCmd::UnhideRoom`: removes the room, then answers with the hidden rooms.
pub(super) async fn unhide(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    ctx: &CoreCtx,
) {
    let result = write_then_read(state, ctx, move |store| store.unhide_room(&room)).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::GetHiddenRooms`: answers with the hidden rooms.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = read(state, ctx).await;
    answer(request, result, ctx);
}

/// Publishes the hidden rooms of the account: the stored set while HideRoom is on, an empty
/// set otherwise. Called after every change that can affect it. Returns `false` and publishes
/// nothing when `store` is not the cached store of the logged-in account: a logout or a login
/// may have happened while the store was used. The check and the publish run under the cache
/// lock, which the watcher also takes to clear or replace the cache.
pub(super) fn publish(
    state: &StoreState,
    ctx: &CoreCtx,
    store: &ExtrasStore,
) -> Result<bool, ExtrasError> {
    let rooms: BTreeSet<RoomId> = if store.enabled_features()?.contains(&FeatureId::HideRoom) {
        store
            .hidden_rooms()?
            .into_iter()
            .map(|hidden| hidden.room)
            .collect()
    } else {
        BTreeSet::new()
    };
    let cache = features::lock(&state.cache);
    let current = match (cache.as_ref(), features::logged_in_user(ctx)) {
        (Some((cached, _)), Some(user)) => *cached == user,
        _ => false,
    };
    if current {
        ctx.set_hidden_rooms(rooms);
    }
    Ok(current)
}

/// Applies `write` to the store, publishes the set, and returns the hidden rooms after the
/// change.
async fn write_then_read(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    write: impl FnOnce(&ExtrasStore) -> Result<(), ExtrasError> + Send + 'static,
) -> Result<Vec<HiddenRoom>, ExtrasError> {
    let store = features::account_store(state, ctx).await?;
    let (state, ctx) = (Arc::clone(state), ctx.clone());
    features::blocking(move || {
        write(&store)?;
        publish(&state, &ctx, &store)?;
        store.hidden_rooms()
    })
    .await
}

/// The hidden rooms of the logged-in account.
async fn read(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<Vec<HiddenRoom>, ExtrasError> {
    let store = features::account_store(state, ctx).await?;
    features::blocking(move || store.hidden_rooms()).await
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<HiddenRoom>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(rooms) => ctx.emit(Event::Extras(ExtrasEvt::HiddenRooms {
            request: Some(request),
            rooms,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::publish;
    use crate::api::extras::{FeatureId, HiddenRoom};
    use crate::api::{Event, ExtrasCmd, ExtrasEvt, RequestId, RoomId};
    use crate::ctx::{AreaHandler, CoreCtx};
    use crate::extras::ExtrasHandler;
    use crate::extras::ExtrasStore;
    use crate::extras::features::{StoreState, lock};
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

    /// The answer to `request`: a `Features` or `HiddenRooms` answer, or an error with it.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::Features {
                request: Some(r), ..
            })
            | Event::Extras(ExtrasEvt::HiddenRooms {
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

    /// The hidden rooms of an answer to `request`, panicking on anything else.
    fn rooms_of(answer: Option<Event>) -> Vec<HiddenRoom> {
        match answer {
            Some(Event::Extras(ExtrasEvt::HiddenRooms { rooms, .. })) => rooms,
            other => panic!("expected HiddenRooms, got {other:?}"),
        }
    }

    /// A hidden room with its name.
    fn hidden(room: &str, name: &str) -> HiddenRoom {
        HiddenRoom {
            room: RoomId::from(room),
            name: name.to_owned(),
        }
    }

    /// Turns the HideRoom feature on or off through the handler.
    async fn set_hide_feature(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        enabled: bool,
    ) {
        let request = RequestId::next();
        let cmd = ExtrasCmd::SetFeature {
            request,
            feature: FeatureId::HideRoom,
            enabled,
        };
        assert!(
            send(handler, ctx, rx, cmd, request).await.is_some(),
            "no answer to SetFeature"
        );
    }

    #[tokio::test]
    async fn hide_without_name_uses_room_id_when_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: RoomId::from("!unknown:example.org"),
            name: String::new(),
        };
        let answer = send(&handler, &ctx, &mut rx, cmd, hide).await;
        assert_eq!(
            rooms_of(answer),
            vec![hidden("!unknown:example.org", "!unknown:example.org")]
        );
    }

    #[tokio::test]
    async fn hide_then_get_lists_room() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: RoomId::from("!general:example.org"),
            name: "General".to_owned(),
        };
        let answer = send(&handler, &ctx, &mut rx, cmd, hide).await;
        assert_eq!(
            rooms_of(answer),
            vec![hidden("!general:example.org", "General")]
        );
        let get = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetHiddenRooms { request: get },
            get,
        )
        .await;

        assert_eq!(
            rooms_of(answer),
            vec![hidden("!general:example.org", "General")]
        );
    }

    #[tokio::test]
    async fn unhide_removes_room() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let room = RoomId::from("!general:example.org");
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: room.clone(),
            name: "General".to_owned(),
        };
        send(&handler, &ctx, &mut rx, cmd, hide).await;
        let unhide = RequestId::next();
        let cmd = ExtrasCmd::UnhideRoom {
            request: unhide,
            room,
        };

        let answer = send(&handler, &ctx, &mut rx, cmd, unhide).await;

        assert_eq!(rooms_of(answer), vec![]);
    }

    #[tokio::test]
    async fn hidden_rooms_sorted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        // "Alpha" and "alpha" tie on the case-insensitive name: ID breaks the tie.
        for (room, name) in [
            ("!c:example.org", "Gamma"),
            ("!b:example.org", "Alpha"),
            ("!a:example.org", "alpha"),
        ] {
            let request = RequestId::next();
            let cmd = ExtrasCmd::HideRoom {
                request,
                room: RoomId::from(room),
                name: name.to_owned(),
            };
            send(&handler, &ctx, &mut rx, cmd, request).await;
        }
        let get = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::GetHiddenRooms { request: get },
            get,
        )
        .await;

        assert_eq!(
            rooms_of(answer),
            vec![
                hidden("!a:example.org", "alpha"),
                hidden("!b:example.org", "Alpha"),
                hidden("!c:example.org", "Gamma"),
            ]
        );
    }

    #[tokio::test]
    async fn hide_publishes_set_when_feature_on() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        set_hide_feature(&handler, &ctx, &mut rx, true).await;
        let room = RoomId::from("!general:example.org");
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: room.clone(),
            name: "General".to_owned(),
        };

        send(&handler, &ctx, &mut rx, cmd, hide).await;

        let published = ctx.hidden_rooms();
        assert!(published.borrow().contains(&room));
    }

    #[tokio::test]
    async fn hide_publishes_nothing_when_feature_off() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: RoomId::from("!general:example.org"),
            name: "General".to_owned(),
        };

        let answer = send(&handler, &ctx, &mut rx, cmd, hide).await;

        // The room is stored (the answer lists it), but nothing is published.
        assert_eq!(
            rooms_of(answer),
            vec![hidden("!general:example.org", "General")]
        );
        let published = ctx.hidden_rooms();
        assert!(published.borrow().is_empty());
    }

    #[tokio::test]
    async fn turning_feature_off_clears_published_set() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        set_hide_feature(&handler, &ctx, &mut rx, true).await;
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: RoomId::from("!general:example.org"),
            name: "General".to_owned(),
        };
        send(&handler, &ctx, &mut rx, cmd, hide).await;
        assert!(!ctx.hidden_rooms().borrow().is_empty());

        set_hide_feature(&handler, &ctx, &mut rx, false).await;

        let published = ctx.hidden_rooms();
        assert!(published.borrow().is_empty());
    }

    #[tokio::test]
    async fn publish_skipped_when_account_changed() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, _rx) = logged_in(dir.path(), &server).await;
        let user = ctx.client().unwrap().user_id().unwrap().to_string();
        let store =
            Arc::new(ExtrasStore::open(&dir.path().join("extras.sqlite"), "passphrase").unwrap());
        store.set_feature(FeatureId::HideRoom, true).unwrap();
        let room = RoomId::from("!general:example.org");
        store.hide_room(&room, "General").unwrap();
        let state = StoreState::default();
        let published = ctx.hidden_rooms();

        // The cache holds another account: nothing is published for the logged-in one.
        *lock(&state.cache) = Some(("@other:example.org".to_owned(), Arc::clone(&store)));
        assert!(!publish(&state, &ctx, &store).unwrap());
        assert!(published.borrow().is_empty());

        // Nothing is cached: nothing is published.
        *lock(&state.cache) = None;
        assert!(!publish(&state, &ctx, &store).unwrap());
        assert!(published.borrow().is_empty());

        // The cache holds the logged-in account: its hidden rooms are published.
        *lock(&state.cache) = Some((user, Arc::clone(&store)));
        assert!(publish(&state, &ctx, &store).unwrap());
        assert!(published.borrow().contains(&room));

        // Logged out while the store is still cached: the published set is not replaced.
        ctx.set_hidden_rooms(BTreeSet::new());
        ctx.set_client(None);
        assert!(!publish(&state, &ctx, &store).unwrap());
        assert!(published.borrow().is_empty());
    }

    #[tokio::test]
    async fn logout_clears_published_hidden_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = logged_in(dir.path(), &server).await;
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        // The watcher pushes the login state first.
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::HiddenRooms { request: None, .. })
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the hidden rooms");
        set_hide_feature(&handler, &ctx, &mut rx, true).await;
        let room = RoomId::from("!general:example.org");
        let hide = RequestId::next();
        let cmd = ExtrasCmd::HideRoom {
            request: hide,
            room: room.clone(),
            name: "General".to_owned(),
        };
        send(&handler, &ctx, &mut rx, cmd, hide).await;
        let published = ctx.hidden_rooms();
        assert!(published.borrow().contains(&room));

        ctx.set_client(None);

        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::HiddenRooms { request: None, rooms }) if rooms.is_empty()
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::HiddenRooms {
                request: None,
                rooms: Vec::new(),
            }))
        );
        assert!(published.borrow().is_empty());
    }
}
