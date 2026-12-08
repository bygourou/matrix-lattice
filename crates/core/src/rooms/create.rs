//! 2.6 Create room / DM.

use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request, RoomPreset};
use matrix_sdk::ruma::events::InitialStateEvent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::encryption::RoomEncryptionEventContent;
use matrix_sdk::ruma::events::room::join_rules::{JoinRule, RoomJoinRulesEventContent};
use matrix_sdk::ruma::events::space::parent::SpaceParentEventContent;
use matrix_sdk::{Client, Room};

use crate::api::rooms::{CreateRoomOptions, RoomAccess};
use crate::api::{Event, RequestId, RoomId, RoomsEvt, UserId};
use crate::ctx::CoreCtx;

use super::space_manage::{parse_room, route_of, write_child};
use super::space_targets::can_send;
use super::{RoomsError, report};

/// Creates a room; answers `RoomsEvt::RoomCreated`.
pub(super) async fn create_room(request: RequestId, options: CreateRoomOptions, ctx: &CoreCtx) {
    let outcome = match ctx.client() {
        Some(client) => send_create(&client, options).await,
        None => Err(RoomsError::NotLoggedIn),
    };
    match outcome {
        Ok(room) => ctx.emit(Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: room_id(&room),
        })),
        Err(err) => {
            tracing::warn!(error = %err, "room creation failed");
            report(request, &err, ctx);
        }
    }
}

/// Opens or reuses a DM; answers `RoomsEvt::DmReady`.
pub(super) async fn create_dm(request: RequestId, user: UserId, ctx: &CoreCtx) {
    let outcome = match ctx.client() {
        Some(client) => open_dm(&client, &user).await,
        None => Err(RoomsError::NotLoggedIn),
    };
    match outcome {
        Ok((room, existed)) => ctx.emit(Event::Rooms(RoomsEvt::DmReady {
            request,
            room,
            existed,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "dm creation failed");
            report(request, &err, ctx);
        }
    }
}

/// Sends the creation request built from `options`. With `options.space`, the room is created
/// with `m.space.parent` (canonical, as Element does) and then added to the space with
/// `m.space.child`. We must be allowed to edit the space, which is checked before the creation.
async fn send_create(client: &Client, options: CreateRoomOptions) -> Result<Room, RoomsError> {
    let Some(space) = options.space.clone() else {
        return client
            .create_room(room_request(options)?)
            .await
            .map_err(RoomsError::from_sdk);
    };
    let space_id = parse_room(&space)?;
    let space_room = client.get_room(&space_id).ok_or(RoomsError::RoomNotFound)?;
    if !can_send(&space_room, StateEventType::SpaceChild).await {
        return Err(RoomsError::NotEditable);
    }
    let via = route_of(&space_room, &space_id).await;
    let mut request = room_request(options)?;
    let mut parent = SpaceParentEventContent::new(via);
    parent.canonical = true;
    request
        .initial_state
        .push(InitialStateEvent::new(space_id, parent).to_raw_any());
    let room = client
        .create_room(request)
        .await
        .map_err(RoomsError::from_sdk)?;
    write_child(&space_room, &room_id(&room), false).await?;
    Ok(room)
}

/// Builds the `createRoom` request. The homeserver's default room version is used:
/// knocking needs room version 7 or later.
fn room_request(options: CreateRoomOptions) -> Result<Request, RoomsError> {
    let mut request = Request::new();
    request.name = Some(options.name).filter(|name| !name.is_empty());
    request.topic = options.topic.filter(|topic| !topic.is_empty());
    request.room_alias_name = options.alias.filter(|alias| !alias.is_empty());
    request.invite = options
        .invite
        .iter()
        .map(|user| parse_user(user.as_str()))
        .collect::<Result<_, _>>()?;

    let mut initial_state = Vec::new();
    match options.access {
        RoomAccess::Private => request.preset = Some(RoomPreset::PrivateChat),
        RoomAccess::Public => {
            request.preset = Some(RoomPreset::PublicChat);
            request.visibility = Visibility::Public;
        }
        // The join rule in the initial state overrides the preset's `invite` rule.
        RoomAccess::Knock => {
            request.preset = Some(RoomPreset::PrivateChat);
            initial_state.push(
                InitialStateEvent::with_empty_state_key(RoomJoinRulesEventContent::new(
                    JoinRule::Knock,
                ))
                .to_raw_any(),
            );
        }
    }
    if options.encrypted {
        initial_state.push(
            InitialStateEvent::with_empty_state_key(
                RoomEncryptionEventContent::with_recommended_defaults(),
            )
            .to_raw_any(),
        );
    }
    request.initial_state = initial_state;
    Ok(request)
}

/// Returns the DM with `user` if one exists (no network), otherwise creates it.
async fn open_dm(client: &Client, user: &UserId) -> Result<(RoomId, bool), RoomsError> {
    let user = parse_user(user.as_str())?;
    if let Some(room) = client.get_dm_room(&user) {
        return Ok((room_id(&room), true));
    }
    let room = client
        .create_dm(&user)
        .await
        .map_err(RoomsError::from_sdk)?;
    Ok((room_id(&room), false))
}

/// Parses a Matrix user ID; anything else is reported as an invalid user.
fn parse_user(user: &str) -> Result<OwnedUserId, RoomsError> {
    matrix_sdk::ruma::UserId::parse(user).map_err(|_| RoomsError::Sdk("invalid user id".to_owned()))
}

/// The room ID as the contract carries it.
fn room_id(room: &Room) -> RoomId {
    RoomId::from(room.room_id().as_str())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    /// The room ID that `mock_create_room` answers with.
    const CREATED: &str = "!room:example.org";
    const DM: &str = "!dm:localhost";
    const BOB: &str = "@bob:localhost";

    /// A context with a logged-in client and no rooms.
    async fn ctx_with_client(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The bodies of the `createRoom` requests the server received.
    async fn create_bodies(server: &MatrixMockServer) -> Vec<Value> {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        requests
            .iter()
            .filter(|req| req.url.path() == "/_matrix/client/v3/createRoom")
            .map(|req| serde_json::from_slice(&req.body).unwrap())
            .collect()
    }

    /// The `initial_state` entry of the given event type, if any.
    fn initial_state<'a>(body: &'a Value, kind: &str) -> Option<&'a Value> {
        body["initial_state"]
            .as_array()?
            .iter()
            .find(|event| event["type"] == kind)
    }

    /// The error answer of a rooms command for `request`.
    fn error_for(request: RequestId, kind: ErrorKind) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind,
        }
    }

    /// Creates a room with `options` on a server that accepts one creation.
    /// Returns the answer and the body of the request.
    async fn create_with(options: CreateRoomOptions) -> (Option<Event>, Value) {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        server.mock_create_room().ok().mock_once().mount().await;
        let request = RequestId::next();

        create_room(request, options, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomCreated { request: got, .. }) if *got == request)
        })
        .await;
        let mut bodies = create_bodies(&server).await;
        assert_eq!(bodies.len(), 1, "exactly one createRoom request");
        (got, bodies.remove(0))
    }

    #[tokio::test]
    async fn create_private_room_sends_private_preset() {
        let options = CreateRoomOptions {
            name: "Team".to_owned(),
            topic: Some("Weekly".to_owned()),
            access: RoomAccess::Private,
            alias: Some("team".to_owned()),
            invite: vec![UserId::from(BOB)],
            ..Default::default()
        };

        let (got, body) = create_with(options).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { room, .. })) if room == RoomId::from(CREATED)
        ));
        assert_eq!(body["preset"], "private_chat");
        // Private is the default, which ruma does not serialize.
        assert!(body.get("visibility").is_none());
        assert_eq!(body["name"], "Team");
        assert_eq!(body["topic"], "Weekly");
        assert_eq!(body["room_alias_name"], "team");
        assert_eq!(body["invite"], json!([BOB]));
        assert!(initial_state(&body, "m.room.encryption").is_none());
    }

    #[tokio::test]
    async fn create_public_room_sets_directory_visibility() {
        let options = CreateRoomOptions {
            name: "Open".to_owned(),
            access: RoomAccess::Public,
            ..Default::default()
        };

        let (got, body) = create_with(options).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
        ));
        assert_eq!(body["preset"], "public_chat");
        assert_eq!(body["visibility"], "public");
    }

    #[tokio::test]
    async fn knock_room_sends_knock_join_rule() {
        let options = CreateRoomOptions {
            name: "Ask me".to_owned(),
            access: RoomAccess::Knock,
            ..Default::default()
        };

        let (got, body) = create_with(options).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
        ));
        // Private is the default, which ruma does not serialize.
        assert!(body.get("visibility").is_none());
        let join_rules = initial_state(&body, "m.room.join_rules").expect("join rules state");
        assert_eq!(join_rules["state_key"], "");
        assert_eq!(join_rules["content"]["join_rule"], "knock");
    }

    #[tokio::test]
    async fn encrypted_room_sends_encryption_state() {
        let options = CreateRoomOptions {
            name: "Secret".to_owned(),
            encrypted: true,
            ..Default::default()
        };

        let (got, body) = create_with(options).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
        ));
        let encryption = initial_state(&body, "m.room.encryption").expect("encryption state");
        assert_eq!(encryption["state_key"], "");
        assert_eq!(encryption["content"]["algorithm"], "m.megolm.v1.aes-sha2");
    }

    /// Syncs one joined room `DM` whose state is `state`, marked by `m.direct` as the DM with
    /// bob, then asks the DM with bob on a server that must not get a `createRoom`.
    async fn create_dm_with_room_state(state: Value) -> (Option<Event>, Vec<Value>) {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { DM: {
                    "state": { "events": state },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } },
                "account_data": { "events": [
                    { "type": "m.direct", "content": { BOB: [DM] } }
                ] }
            })))
            .mount(server.server())
            .await;
        ctx.client()
            .unwrap()
            .sync_once(SyncSettings::default())
            .await
            .unwrap();
        server.mock_create_room().ok().never().mount().await;
        let request = RequestId::next();

        create_dm(request, UserId::from(BOB), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::DmReady { request: got, .. }) if *got == request)
        })
        .await;
        (got, create_bodies(&server).await)
    }

    #[tokio::test]
    async fn create_dm_reuses_existing_dm() {
        let (got, creations) = create_dm_with_room_state(json!([])).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::DmReady {
                room,
                existed: true,
                ..
            })) if room == RoomId::from(DM)
        ));
        assert!(creations.is_empty(), "no createRoom for an existing DM");
    }

    #[tokio::test]
    async fn create_dm_reuses_dm_while_user_is_invited() {
        // The DM we created: bob is still only invited, and the room is joined.
        let invite = json!({
            "type": "m.room.member",
            "state_key": BOB,
            "sender": "@alice:localhost",
            "event_id": "$invite:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "membership": "invite", "is_direct": true }
        });
        let (got, creations) = create_dm_with_room_state(json!([invite])).await;

        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::DmReady {
                room,
                existed: true,
                ..
            })) if room == RoomId::from(DM)
        ));
        assert!(creations.is_empty(), "no second DM while bob is invited");
    }

    #[tokio::test]
    async fn create_dm_creates_when_none() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        server.mock_create_room().ok().mock_once().mount().await;
        let request = RequestId::next();

        create_dm(request, UserId::from(BOB), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::DmReady { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::DmReady {
                request,
                room: RoomId::from(CREATED),
                existed: false,
            }))
        );
        let mut bodies = create_bodies(&server).await;
        assert_eq!(bodies.len(), 1, "exactly one createRoom request");
        let body = bodies.remove(0);
        assert_eq!(body["is_direct"], true);
        assert_eq!(body["invite"], json!([BOB]));
        assert_eq!(body["preset"], "trusted_private_chat");
    }

    #[tokio::test]
    async fn invalid_user_reports_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with_client(&server, dir.path()).await;
        server.mock_create_room().ok().never().mount().await;
        let dm_request = RequestId::next();
        let room_request = RequestId::next();
        let invalid = || ErrorKind::Other("invalid user id".to_owned());

        create_dm(dm_request, UserId::from("not a user"), &ctx).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == dm_request)
        })
        .await;
        assert_eq!(got, Some(error_for(dm_request, invalid())));

        let options = CreateRoomOptions {
            name: "Team".to_owned(),
            invite: vec![UserId::from("bob")],
            ..Default::default()
        };
        create_room(room_request, options, &ctx).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == room_request)
        })
        .await;
        assert_eq!(got, Some(error_for(room_request, invalid())));
        assert!(create_bodies(&server).await.is_empty());
    }

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let room_request = RequestId::next();
        let dm_request = RequestId::next();

        create_room(room_request, CreateRoomOptions::default(), &ctx).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == room_request)
        })
        .await;
        assert_eq!(got, Some(error_for(room_request, ErrorKind::Auth)));

        create_dm(dm_request, UserId::from(BOB), &ctx).await;
        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == dm_request)
        })
        .await;
        assert_eq!(got, Some(error_for(dm_request, ErrorKind::Auth)));
    }
}
