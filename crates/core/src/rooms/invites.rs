//! 2.5 Invites: what an invite is about, then accept, decline, or decline and ignore the inviter.

use std::time::Duration;

use matrix_sdk::room::Invite;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::{Room, RoomState};

use crate::api::rooms::{InvitePreview, Inviter};
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

use super::{RoomsError, report};

/// How long a preview waits for our own membership event: an invite can reach the room list
/// before the sync that stores its member state is processed.
const OWN_MEMBER_WAIT: Duration = Duration::from_secs(5);

/// How often the store is read again while waiting for our own membership event.
const OWN_MEMBER_POLL: Duration = Duration::from_millis(100);

/// Answers `RoomsEvt::InvitePreview`.
pub(super) async fn preview(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match load_preview(&room, ctx, OWN_MEMBER_WAIT).await {
        Ok(preview) => ctx.emit(Event::Rooms(RoomsEvt::InvitePreview { request, preview })),
        Err(err) => fail(request, "invite preview", &err, ctx),
    }
}

/// Accepts the invite.
pub(super) async fn accept(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match accept_room(&room, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => fail(request, "accept invite", &err, ctx),
    }
}

/// Declines the invite, optionally ignoring the inviter.
pub(super) async fn decline(request: RequestId, room: RoomId, ignore_inviter: bool, ctx: &CoreCtx) {
    match decline_room(&room, ignore_inviter, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => fail(request, "decline invite", &err, ctx),
    }
}

/// Logs the failure, then reports it to the UI.
fn fail(request: RequestId, what: &str, err: &RoomsError, ctx: &CoreCtx) {
    tracing::warn!(error = %err, "{what} failed");
    report(request, err, ctx);
}

/// The room, if it is known and still an invite.
fn invited_room(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    let room = client.get_room(&id).ok_or(RoomsError::RoomNotFound)?;
    if room.state() != RoomState::Invited {
        return Err(RoomsError::Sdk("not an invite".to_owned()));
    }
    Ok(room)
}

/// Waits up to `wait` until our own membership event of `room` is in the store. Returns
/// whether it is; a store error ends the wait (the caller's read reports it).
async fn wait_own_member(room: &Room, wait: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        match room.get_member_no_sync(room.own_user_id()).await {
            Ok(Some(_)) => return true,
            Err(_) => return false,
            Ok(None) if tokio::time::Instant::now() >= deadline => return false,
            Ok(None) => tokio::time::sleep(OWN_MEMBER_POLL).await,
        }
    }
}

/// The preview of the invite to `room_id`. The invite's own member event (who invited us,
/// whether it is a DM) may be stored a little after the room: wait up to `wait` for it.
async fn load_preview(
    room_id: &RoomId,
    ctx: &CoreCtx,
    wait: Duration,
) -> Result<InvitePreview, RoomsError> {
    let room = invited_room(room_id, ctx)?;
    if !wait_own_member(&room, wait).await {
        tracing::debug!(room = %room_id.as_str(), "own membership of the invite not stored yet");
    }
    let name = room
        .display_name()
        .await
        .map_err(|err| RoomsError::Sdk(err.to_string()))?
        .to_string();
    let is_dm = room
        .is_direct()
        .await
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    let details = room.invite_details().await.map_err(RoomsError::from_sdk)?;
    Ok(to_vm(&room, name, is_dm, Some(inviter_to_vm(&details))))
}

async fn accept_room(room_id: &RoomId, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let room = invited_room(room_id, ctx)?;
    room.join().await.map_err(RoomsError::from_sdk)
}

async fn decline_room(
    room_id: &RoomId,
    ignore_inviter: bool,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let room = invited_room(room_id, ctx)?;
    if ignore_inviter {
        ignore_inviter_of(&room).await?;
    }
    room.leave().await.map_err(RoomsError::from_sdk)
}

/// Adds the inviter to the ignore list. An inviter that cannot be read is only logged:
/// the decline goes on without ignoring anyone.
async fn ignore_inviter_of(room: &Room) -> Result<(), RoomsError> {
    match room.invite_details().await {
        Ok(details) => room
            .client()
            .account()
            .ignore_user(&details.inviter_id)
            .await
            .map_err(RoomsError::from_sdk),
        Err(err) => {
            let err = RoomsError::from_sdk(err);
            tracing::warn!(kind = ?err.kind(), "inviter unknown, declining without ignoring");
            Ok(())
        }
    }
}

/// Builds the view-model of an invite. The name is computed by the caller (it is async).
fn to_vm(room: &Room, name: String, is_dm: bool, inviter: Option<Inviter>) -> InvitePreview {
    // Before the room is joined the SDK may only know a few members; 0 means unknown.
    let joined = room.joined_members_count();
    InvitePreview {
        room: room.room_id().to_string().into(),
        name,
        topic: room.topic().filter(|topic| !topic.is_empty()),
        avatar: room.avatar_url().map(|url| url.to_string().into()),
        alias: room.canonical_alias().map(|alias| alias.to_string()),
        is_dm,
        member_count: (joined > 0).then_some(joined),
        inviter,
    }
}

/// Builds the inviter view-model. The ID is always known; the name and avatar only if
/// the inviter's member event is in the store.
fn inviter_to_vm(details: &Invite) -> Inviter {
    let member = details.inviter.as_ref();
    Inviter {
        id: details.inviter_id.to_string().into(),
        display_name: member.and_then(|m| m.display_name()).map(str::to_owned),
        avatar: member
            .and_then(|m| m.avatar_url())
            .map(|url| url.to_string().into()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use crate::api::{Area, ErrorKind, RequestId};
    use crate::ctx::CoreCtx;
    use crate::test_util::{self, await_event};

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);
    const ROOM: &str = "!invite:localhost";
    const JOINED: &str = "!joined:localhost";
    const ALICE: &str = "@alice:localhost";

    /// A mock server, a logged-in client synced with `rooms`, and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness(rooms: Value) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "next_batch": "s1", "rooms": rooms })),
            )
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// An invite to `ROOM` from Alice, with the room name and both member events.
    fn invite_rooms() -> Value {
        json!({
            "invite": {
                "!invite:localhost": {
                    "invite_state": {
                        "events": [
                            {
                                "type": "m.room.name",
                                "state_key": "",
                                "sender": "@alice:localhost",
                                "content": { "name": "Tea Room" }
                            },
                            {
                                "type": "m.room.member",
                                "state_key": "@example:localhost",
                                "sender": "@alice:localhost",
                                "content": { "membership": "invite", "is_direct": true }
                            },
                            {
                                "type": "m.room.member",
                                "state_key": "@alice:localhost",
                                "sender": "@alice:localhost",
                                "content": {
                                    "membership": "join",
                                    "displayname": "Alice",
                                    "avatar_url": "mxc://localhost/alice"
                                }
                            }
                        ]
                    }
                }
            }
        })
    }

    /// A room we have joined, so it is not an invite.
    fn joined_rooms() -> Value {
        json!({
            "join": {
                "!joined:localhost": {
                    "state": { "events": [] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                }
            }
        })
    }

    #[tokio::test]
    async fn preview_contains_inviter() {
        let mut h = harness(invite_rooms()).await;
        let request = RequestId::next();

        preview(request, RoomId::from(ROOM), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::InvitePreview { request: got, .. }) if *got == request)
        })
        .await;

        let Some(Event::Rooms(RoomsEvt::InvitePreview { preview, .. })) = got else {
            panic!("no InvitePreview event: {got:?}");
        };
        assert_eq!(preview.room, RoomId::from(ROOM));
        assert_eq!(preview.name, "Tea Room");
        assert!(preview.is_dm);
        assert_eq!(
            preview.inviter,
            Some(Inviter {
                id: "@alice:localhost".into(),
                display_name: Some("Alice".to_owned()),
                avatar: Some("mxc://localhost/alice".into()),
            })
        );
    }

    #[tokio::test]
    async fn preview_without_own_member_fails_after_the_wait() {
        let rooms = json!({
            "invite": {
                ROOM: {
                    "invite_state": {
                        "events": [{
                            "type": "m.room.name",
                            "state_key": "",
                            "sender": "@alice:localhost",
                            "content": { "name": "Tea Room" }
                        }]
                    }
                }
            }
        });
        let h = harness(rooms).await;

        let started = std::time::Instant::now();
        let got = load_preview(&RoomId::from(ROOM), &h.ctx, Duration::from_millis(300)).await;

        assert!(got.is_err(), "a preview without our member event: {got:?}");
        assert!(started.elapsed() >= Duration::from_millis(300));
    }

    #[tokio::test]
    async fn accept_joins_room() {
        let mut h = harness(invite_rooms()).await;
        let request = RequestId::next();
        let room_id = OwnedRoomId::try_from(ROOM).unwrap();
        h.server
            .mock_room_join(&room_id)
            .ok()
            .mock_once()
            .mount()
            .await;
        // The SDK reads the members of the room right after joining, and
        // records the joined invite as a direct chat in m.direct.
        h.server.mock_get_members().ok(vec![]).mount().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(h.server.server())
            .await;

        accept(request, RoomId::from(ROOM), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.verify().await;
    }

    #[tokio::test]
    async fn decline_leaves_room() {
        let mut h = harness(invite_rooms()).await;
        let request = RequestId::next();
        let room_id = OwnedRoomId::try_from(ROOM).unwrap();
        h.server
            .mock_room_leave()
            .ok(&room_id)
            .mock_once()
            .mount()
            .await;
        h.server.mock_room_forget().ok().mount().await;

        decline(request, RoomId::from(ROOM), false, &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;

        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.verify().await;
    }

    #[tokio::test]
    async fn decline_with_ignore_ignores_inviter() {
        let mut h = harness(invite_rooms()).await;
        let request = RequestId::next();
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/m\.ignored_user_list$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(h.server.server())
            .await;
        let room_id = OwnedRoomId::try_from(ROOM).unwrap();
        h.server
            .mock_room_leave()
            .ok(&room_id)
            .mock_once()
            .mount()
            .await;
        h.server.mock_room_forget().ok().mount().await;

        decline(request, RoomId::from(ROOM), true, &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;

        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        let requests = h
            .server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let ignored = requests.iter().any(|req| {
            req.method.as_str() == "PUT"
                && req.url.path().contains("m.ignored_user_list")
                && String::from_utf8_lossy(&req.body).contains(ALICE)
        });
        assert!(ignored, "the inviter was not written to the ignore list");
        h.server.verify().await;
    }

    #[tokio::test]
    async fn non_invite_is_rejected() {
        let mut h = harness(joined_rooms()).await;
        let request = RequestId::next();

        accept(request, RoomId::from(JOINED), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("not an invite".to_owned()),
            })
        );
    }

    /// The request an answer event is for; `None` for anything else.
    fn answered(evt: &Event) -> Option<RequestId> {
        match evt {
            Event::Rooms(RoomsEvt::ActionDone { request })
            | Event::Rooms(RoomsEvt::InvitePreview { request, .. }) => Some(*request),
            Event::Error { request, .. } => *request,
            _ => None,
        }
    }

    /// Runs the four invite commands on `room`, then checks that each request got
    /// exactly one answer. The commands are awaited, so every answer is already queued.
    async fn check_answers_once(ctx: &CoreCtx, rx: &mut broadcast::Receiver<Event>, room: &str) {
        let requests: Vec<RequestId> = (0..4).map(|_| RequestId::next()).collect();
        let id = RoomId::from(room);
        preview(requests[0], id.clone(), ctx).await;
        accept(requests[1], id.clone(), ctx).await;
        decline(requests[2], id.clone(), false, ctx).await;
        decline(requests[3], id, true, ctx).await;

        let mut answers = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            answers.extend(answered(&evt));
        }
        for request in requests {
            let count = answers.iter().filter(|got| **got == request).count();
            assert_eq!(count, 1, "{request:?} in {room} got {count} answers");
        }
    }

    #[tokio::test]
    async fn every_invite_command_answers_once() {
        let mut h = harness(joined_rooms()).await;
        let (bare_tx, mut bare_rx) = broadcast::channel(16);
        let bare = CoreCtx::new(test_util::test_config(h._dir.path()), bare_tx);

        // An unknown room, a joined room (not an invite), and a context with no client.
        check_answers_once(&h.ctx, &mut h.rx, "!missing:localhost").await;
        check_answers_once(&h.ctx, &mut h.rx, JOINED).await;
        check_answers_once(&bare, &mut bare_rx, ROOM).await;
    }
}
