//! 2.11 Room settings: advanced. The room version and its upgrade, the room that replaced this
//! one (`m.room.tombstone`) and the room it replaces (the create event's predecessor). Reads come
//! from the local state, except the server's default version. An upgrade is a server call; the
//! joined members are then invited to the new room in the background, on a best-effort basis.

use matrix_sdk::ruma::api::client::membership::invite_user::{
    self,
    v3::{InvitationRecipient, InviteUserId},
};
use matrix_sdk::ruma::api::client::room::upgrade_room;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{OwnedRoomId, RoomVersionId};
use matrix_sdk::{Client, Room, RoomMemberships};
use tokio::task::JoinHandle;

use super::general::find;
use super::{RoomsError, report};
use crate::api::rooms::{RoomAdvanced, RoomSuccessor};
use crate::api::{Event, RequestId, RoomId, RoomsEvt, UserId};
use crate::ctx::CoreCtx;

/// Answers `RoomsEvt::Advanced`.
pub(super) async fn advanced(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(local) => advanced_of(&local).await,
        Err(err) => Err(err),
    };
    match outcome {
        Ok(info) => ctx.emit(Event::Rooms(RoomsEvt::Advanced { request, info })),
        Err(err) => {
            tracing::warn!(error = %err, "reading the room version failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `RoomsEvt::Successor`, from the local state only.
pub(super) fn successor(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match find(&room, ctx) {
        Ok(local) => ctx.emit(Event::Rooms(RoomsEvt::Successor {
            request,
            successor: successor_of(&local),
            room,
        })),
        Err(err) => report(request, &err, ctx),
    }
}

/// Answers `RoomsEvt::RoomUpgraded` with the new room, or the reported failure.
pub(super) async fn upgrade(
    request: RequestId,
    room: RoomId,
    version: String,
    invite_members: bool,
    ctx: &CoreCtx,
) {
    // The invites, when asked, run detached: the answer does not wait for them.
    run_upgrade(request, room, version, invite_members, ctx).await;
}

/// Sends the upgrade and answers it. Returns the background task that invites the members, when
/// asked and when the upgrade went through.
async fn run_upgrade(
    request: RequestId,
    room: RoomId,
    version: String,
    invite_members: bool,
    ctx: &CoreCtx,
) -> Option<JoinHandle<()>> {
    let local = match find(&room, ctx) {
        Ok(local) => local,
        Err(err) => {
            report(request, &err, ctx);
            return None;
        }
    };
    match send_upgrade(&local, &version).await {
        Ok(new) => {
            ctx.emit(Event::Rooms(RoomsEvt::RoomUpgraded {
                request,
                old: room.clone(),
                new: RoomId::from(new.as_str()),
            }));
            invite_members.then(|| {
                let ctx = ctx.clone();
                tokio::spawn(async move {
                    let users = invite_joined(&local, &new).await;
                    if !users.is_empty() {
                        ctx.emit(Event::Rooms(RoomsEvt::UpgradeInvitesFailed {
                            old: room,
                            new: RoomId::from(new.as_str()),
                            users,
                        }));
                    }
                })
            })
        }
        Err(err) => {
            tracing::warn!(error = %err, "room upgrade failed");
            report(request, &err, ctx);
            None
        }
    }
}

/// Builds the version and upgrade state of a room from its local state and the server.
async fn advanced_of(room: &Room) -> Result<RoomAdvanced, RoomsError> {
    let levels = room
        .power_levels()
        .await
        .map_err(|err| RoomsError::from_sdk(err.into()))?;
    let version = version_of(room);
    let recommended = recommended_version(&room.client()).await;
    let successor = successor_of(room);
    // Only a known version that differs from the recommended one can be upgraded, and only
    // once: a room that already has a successor is not upgraded again.
    let outdated = version
        .as_deref()
        .zip(recommended.as_deref())
        .is_some_and(|(version, recommended)| version != recommended);
    let can_upgrade = successor.is_none()
        && outdated
        && levels.user_can_send_state(room.own_user_id(), StateEventType::RoomTombstone);
    Ok(RoomAdvanced {
        room: RoomId::from(room.room_id().as_str()),
        version,
        recommended_version: recommended,
        can_upgrade,
        predecessor: room
            .predecessor_room()
            .map(|previous| RoomId::from(previous.room_id.as_str())),
        successor,
    })
}

/// The room version from the create event; `None` when there is no create event.
fn version_of(room: &Room) -> Option<String> {
    room.create_content()
        .map(|content| content.room_version.to_string())
}

/// The server's default room version. `None` when the server does not answer.
async fn recommended_version(client: &Client) -> Option<String> {
    match client.homeserver_capabilities().room_versions().await {
        Ok(versions) => Some(versions.default.to_string()),
        Err(err) => {
            tracing::warn!(error = %err, "the server's room versions are unknown");
            None
        }
    }
}

/// The room that replaced `room`, from its tombstone.
fn successor_of(room: &Room) -> Option<RoomSuccessor> {
    room.successor_room().map(|next| RoomSuccessor {
        room: RoomId::from(next.room_id.as_str()),
        reason: next.reason,
    })
}

/// Sends the upgrade. Returns the ID of the new room.
async fn send_upgrade(room: &Room, version: &str) -> Result<OwnedRoomId, RoomsError> {
    let version = RoomVersionId::try_from(version)
        .map_err(|_| RoomsError::Sdk(format!("invalid room version {version}")))?;
    let request = upgrade_room::v3::Request::new(room.room_id().to_owned(), version);
    let response = room.client().send(request).await?;
    Ok(response.replacement_room)
}

/// Invites the joined members of `old` to `new`, except us. Returns the members whose invite
/// failed. A failed invite is logged and does not undo the upgrade; a failed members read is
/// logged and invites nobody.
async fn invite_joined(old: &Room, new: &OwnedRoomId) -> Vec<UserId> {
    let members = match old.members(RoomMemberships::JOIN).await {
        Ok(members) => members,
        Err(err) => {
            tracing::warn!(error = %err, "reading the members to invite failed");
            return Vec::new();
        }
    };
    let own = old.own_user_id();
    let client = old.client();
    let mut failed = Vec::new();
    for member in members.iter().filter(|member| member.user_id() != own) {
        let recipient = InvitationRecipient::UserId(InviteUserId::new(member.user_id().to_owned()));
        let request = invite_user::v3::Request::new(new.clone(), recipient);
        if let Err(err) = client.send(request).await {
            tracing::warn!(error = %err, "inviting a member to the upgraded room failed");
            failed.push(UserId::from(member.user_id().as_str()));
        }
    }
    failed
}

/// Helpers shared by the room settings tests (here and in `banned`).
#[cfg(test)]
pub(super) mod test_support {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::Client;
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Map, Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use crate::api::{Area, Event, RequestId, RoomsEvt};
    use crate::ctx::CoreCtx;
    use crate::test_util::{self, await_event};

    pub(crate) const ROOM: &str = "!room:localhost";
    pub(crate) const CAROL: &str = "@carol:localhost";
    pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context on `client`, which has joined `ROOM` with `state` events.
    pub(crate) async fn synced_ctx(
        server: &MatrixMockServer,
        client: Client,
        dir: &Path,
        state: Vec<Value>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": state },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The answer to `request`: a room settings event that carries it, or an error for it.
    pub(crate) async fn answer_of(
        rx: &mut broadcast::Receiver<Event>,
        request: RequestId,
    ) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::Advanced { request: got, .. })
            | Event::Rooms(RoomsEvt::Successor { request: got, .. })
            | Event::Rooms(RoomsEvt::RoomUpgraded { request: got, .. })
            | Event::Rooms(RoomsEvt::Banned { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// A state event of the joined room, as a sync response carries it.
    pub(crate) fn state_event(kind: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": "",
            "event_id": format!("${kind}:localhost"),
            "sender": CAROL,
            "origin_server_ts": 1,
            "content": content,
        })
    }

    /// The power levels of `ROOM`: the listed users at their levels, state changes and bans at 50.
    pub(crate) fn levels_event(users: &[(&str, i64)]) -> Value {
        let users: Map<String, Value> = users
            .iter()
            .map(|(user, level)| ((*user).to_owned(), json!(level)))
            .collect();
        state_event(
            "m.room.power_levels",
            json!({ "users": users, "users_default": 0, "state_default": 50, "ban": 50 }),
        )
    }

    /// The create event of `ROOM`, made by `creator` at `version`.
    pub(crate) fn create_event(creator: &str, version: &str) -> Value {
        state_event(
            "m.room.create",
            json!({ "creator": creator, "room_version": version }),
        )
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::test_support::{
        ROOM, TIMEOUT, answer_of, create_event, levels_event, state_event, synced_ctx,
    };
    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::await_event;

    const OLD: &str = "!old:localhost";
    const NEW_ROOM: &str = "!new:localhost";
    const UNKNOWN: &str = "!unknown:localhost";
    const BOB: &str = "@bob:localhost";
    const CAROL: &str = "@carol:localhost";

    /// A membership event of `user` in `ROOM`.
    fn member(user: &str, membership: &str, name: &str) -> Value {
        json!({
            "type": "m.room.member",
            "event_id": format!("$member_{}:localhost", user.trim_start_matches('@').replace(':', "_")),
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": user,
            "sender": user,
            "content": { "membership": membership, "displayname": name },
        })
    }

    /// Answers the capabilities with `default` as the default room version.
    async fn mount_capabilities(server: &MatrixMockServer, default: &str) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/capabilities"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "capabilities": { "m.room_versions": {
                    "default": default,
                    "available": { "9": "stable", "10": "stable" },
                } }
            })))
            .mount(server.server())
            .await;
    }

    /// Answers the member list of a room with `members`, as the request for members that the SDK
    /// makes when the member list is not synced yet.
    async fn mount_members(server: &MatrixMockServer, members: &[Value]) {
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/members$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": members })))
            .mount(server.server())
            .await;
    }

    /// The `UpgradeInvitesFailed` events queued on `rx`. Only meaningful once the invites task was
    /// awaited: every event it sends is queued by then.
    fn queued_invite_failures(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|evt| matches!(evt, Event::Rooms(RoomsEvt::UpgradeInvitesFailed { .. })))
            .collect()
    }

    /// Answers every upgrade of a room with `NEW_ROOM`, once.
    async fn mount_upgrade(server: &MatrixMockServer) {
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/upgrade$"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "replacement_room": NEW_ROOM })),
            )
            .expect(1)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn advanced_reads_version_and_recommended() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let create = state_event(
            "m.room.create",
            json!({
                "creator": own,
                "room_version": "9",
                "predecessor": { "room_id": OLD, "event_id": "$old:localhost" },
            }),
        );
        mount_capabilities(&server, "10").await;
        let state = vec![create, levels_event(&[(own.as_str(), 100)])];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        advanced(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Advanced {
                request,
                info: RoomAdvanced {
                    room: RoomId::from(ROOM),
                    version: Some("9".to_owned()),
                    recommended_version: Some("10".to_owned()),
                    can_upgrade: true,
                    predecessor: Some(RoomId::from(OLD)),
                    successor: None,
                },
            }))
        );
    }

    #[tokio::test]
    async fn advanced_cannot_upgrade_without_power() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        mount_capabilities(&server, "10").await;
        // Our level (0) is below the 50 needed for `m.room.tombstone`.
        let state = vec![
            create_event(CAROL, "9"),
            levels_event(&[(CAROL, 100), (BOB, 50)]),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        advanced(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Advanced {
                request,
                info: RoomAdvanced {
                    room: RoomId::from(ROOM),
                    version: Some("9".to_owned()),
                    recommended_version: Some("10".to_owned()),
                    can_upgrade: false,
                    predecessor: None,
                    successor: None,
                },
            }))
        );
    }

    #[tokio::test]
    async fn advanced_cannot_upgrade_when_replaced() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        mount_capabilities(&server, "10").await;
        let state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
            state_event(
                "m.room.tombstone",
                json!({ "body": "Room upgraded", "replacement_room": NEW_ROOM }),
            ),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        advanced(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Advanced {
                request,
                info: RoomAdvanced {
                    room: RoomId::from(ROOM),
                    version: Some("9".to_owned()),
                    recommended_version: Some("10".to_owned()),
                    can_upgrade: false,
                    predecessor: None,
                    successor: Some(RoomSuccessor {
                        room: RoomId::from(NEW_ROOM),
                        reason: Some("Room upgraded".to_owned()),
                    }),
                },
            }))
        );
    }

    #[tokio::test]
    async fn advanced_no_recommended_when_capabilities_fail() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        // A server without the capabilities endpoint answers 404 (not retried by the SDK).
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/capabilities"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_UNRECOGNIZED", "error": "unknown endpoint"
            })))
            .mount(server.server())
            .await;
        let state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        advanced(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Advanced {
                request,
                info: RoomAdvanced {
                    room: RoomId::from(ROOM),
                    version: Some("9".to_owned()),
                    recommended_version: None,
                    can_upgrade: false,
                    predecessor: None,
                    successor: None,
                },
            }))
        );
    }

    #[tokio::test]
    async fn advanced_unknown_room_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        advanced(request, RoomId::from(UNKNOWN), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn successor_from_tombstone() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![
            create_event(CAROL, "9"),
            state_event(
                "m.room.tombstone",
                json!({ "body": "Room upgraded", "replacement_room": NEW_ROOM }),
            ),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        successor(request, RoomId::from(ROOM), &ctx);

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Successor {
                request,
                room: RoomId::from(ROOM),
                successor: Some(RoomSuccessor {
                    room: RoomId::from(NEW_ROOM),
                    reason: Some("Room upgraded".to_owned()),
                }),
            }))
        );
    }

    #[tokio::test]
    async fn successor_none() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let state = vec![create_event(CAROL, "9")];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        let request = RequestId::next();

        successor(request, RoomId::from(ROOM), &ctx);

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::Successor {
                request,
                room: RoomId::from(ROOM),
                successor: None,
            }))
        );
    }

    #[tokio::test]
    async fn successor_unknown_room_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        successor(request, RoomId::from(UNKNOWN), &ctx);

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn upgrade_sends_request_and_answers_new_room() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/upgrade$"))
            .and(body_partial_json(json!({ "new_version": "10" })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "replacement_room": NEW_ROOM })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        upgrade(request, RoomId::from(ROOM), "10".to_owned(), false, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::RoomUpgraded {
                request,
                old: RoomId::from(ROOM),
                new: RoomId::from(NEW_ROOM),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn upgrade_invites_members_when_asked() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let members = vec![
            member(&own, "join", "Me"),
            member(BOB, "join", "Bob"),
            // Invited, not joined: not invited to the new room.
            member(CAROL, "invite", "Carol"),
        ];
        let mut state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
        ];
        state.extend(members.iter().cloned());
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        mount_members(&server, &members).await;
        mount_upgrade(&server).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "user_id": BOB })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        for uninvited in [own.as_str(), CAROL] {
            Mock::given(method("POST"))
                .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
                .and(body_partial_json(json!({ "user_id": uninvited })))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .expect(0)
                .mount(server.server())
                .await;
        }
        let request = RequestId::next();

        let invites = run_upgrade(request, RoomId::from(ROOM), "10".to_owned(), true, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::RoomUpgraded {
                request,
                old: RoomId::from(ROOM),
                new: RoomId::from(NEW_ROOM),
            }))
        );
        invites.unwrap().await.unwrap();
        assert_eq!(queued_invite_failures(&mut rx), Vec::<Event>::new());
        server.server().verify().await;
    }

    #[tokio::test]
    async fn upgrade_invite_failure_keeps_upgrade() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let members = vec![member(&own, "join", "Me"), member(BOB, "join", "Bob")];
        let mut state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
        ];
        state.extend(members.iter().cloned());
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        mount_members(&server, &members).await;
        mount_upgrade(&server).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
            .and(body_partial_json(json!({ "user_id": BOB })))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN", "error": "not allowed"
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        let invites = run_upgrade(request, RoomId::from(ROOM), "10".to_owned(), true, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::RoomUpgraded {
                request,
                old: RoomId::from(ROOM),
                new: RoomId::from(NEW_ROOM),
            }))
        );
        invites.unwrap().await.unwrap();
        assert_eq!(
            await_event(&mut rx, TIMEOUT, |evt| {
                matches!(evt, Event::Rooms(RoomsEvt::UpgradeInvitesFailed { .. }))
            })
            .await,
            Some(Event::Rooms(RoomsEvt::UpgradeInvitesFailed {
                old: RoomId::from(ROOM),
                new: RoomId::from(NEW_ROOM),
                users: vec![UserId::from(BOB)],
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn upgrade_error_answers_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let own = client.user_id().unwrap().to_string();
        let state = vec![
            create_event(&own, "9"),
            levels_event(&[(own.as_str(), 100)]),
        ];
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), state).await;
        Mock::given(method("POST"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/upgrade$"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN", "error": "not allowed"
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        upgrade(request, RoomId::from(ROOM), "10".to_owned(), false, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Forbidden,
            })
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn upgrade_unknown_room_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), Vec::new()).await;
        let request = RequestId::next();

        upgrade(request, RoomId::from(UNKNOWN), "10".to_owned(), false, &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }
}
