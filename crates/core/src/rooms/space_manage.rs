//! 2.14c Spaces: manage. A child is an `m.space.child` state event in the space, keyed by the
//! child's room ID. A space is a room whose creation content has the `m.space` room type.

use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::api::client::room::create_room::RoomPowerLevelsContentOverride;
use matrix_sdk::ruma::api::client::room::create_room::v3::{CreationContent, Request, RoomPreset};
use matrix_sdk::ruma::events::InitialStateEvent;
use matrix_sdk::ruma::events::room::join_rules::{JoinRule, RoomJoinRulesEventContent};
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedServerName, int};
use matrix_sdk::{Client, Room};
use serde::Serialize;
use serde_json::json;

use super::general::{answer, find};
use super::{RoomsError, report};
use crate::api::rooms::RoomAccess;
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Adds a child to a space, answered by `ActionDone`. Sent as a state event rather than through
/// `SpaceService::add_child_to_space`, which ignores `suggested` and needs a running service.
pub(super) async fn add_child(
    request: RequestId,
    space: RoomId,
    child: RoomId,
    suggested: bool,
    ctx: &CoreCtx,
) {
    let outcome = match find(&space, ctx) {
        Ok(space) => write_child(&space, &child, suggested).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Removes a child from a space, answered by `ActionDone`. Like the SDK, it writes an empty
/// `m.space.child` rather than redacting the state event.
pub(super) async fn remove_child(request: RequestId, space: RoomId, child: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&space, ctx) {
        Ok(space) => clear_child(&space, &child).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Creates a space; answers `RoomsEvt::RoomCreated`.
pub(super) async fn create_space(
    request: RequestId,
    name: String,
    topic: Option<String>,
    access: RoomAccess,
    ctx: &CoreCtx,
) {
    let outcome = match ctx.client() {
        Some(client) => send_create(&client, name, topic, access).await,
        None => Err(RoomsError::NotLoggedIn),
    };
    match outcome {
        Ok(room) => ctx.emit(Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from(room.room_id().as_str()),
        })),
        Err(err) => {
            tracing::warn!(error = %err, "space creation failed");
            report(request, &err, ctx);
        }
    }
}

/// Sets the `m.space.child` state of `child` in `space`, with the child's routing servers.
/// The write replaces the whole content, so the child's current `order` is kept.
async fn write_child(space: &Room, child: &RoomId, suggested: bool) -> Result<(), RoomsError> {
    let child_id = parse_room(child)?;
    let mut content = SpaceChildEventContent::new(route_of(space, &child_id).await);
    content.suggested = suggested;
    if let Some(SyncOrStrippedState::Sync(event)) = space
        .get_state_event_static_for_key::<SpaceChildEventContent, _>(&child_id)
        .await
        .ok()
        .flatten()
        .and_then(|raw| raw.deserialize().ok())
        && let Some(original) = event.as_original()
    {
        content.order = original.content.order.clone();
    }
    space
        .send_state_event_for_key(&child_id, content)
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// Empties the `m.space.child` state of `child` in `space`, which removes the child.
async fn clear_child(space: &Room, child: &RoomId) -> Result<(), RoomsError> {
    let child_id = parse_room(child)?;
    space
        .send_state_event_raw("m.space.child", child_id.as_str(), json!({}))
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// Routing servers for `child`: the servers of its joined members when we know the room,
/// otherwise the server part of its room ID (empty for room versions without one).
async fn route_of(space: &Room, child: &OwnedRoomId) -> Vec<OwnedServerName> {
    if let Some(child_room) = space.client().get_room(child)
        && let Ok(servers) = child_room.route().await
        && !servers.is_empty()
    {
        return servers;
    }
    child
        .server_name()
        .map(|name| vec![name.to_owned()])
        .unwrap_or_default()
}

/// Sends the creation request for a space.
async fn send_create(
    client: &Client,
    name: String,
    topic: Option<String>,
    access: RoomAccess,
) -> Result<Room, RoomsError> {
    let request = space_request(name, topic, access)?;
    client
        .create_room(request)
        .await
        .map_err(RoomsError::from_sdk)
}

/// Builds the `createRoom` request of a space: type `m.space`, and events at level 100 so
/// that only admins post in the space (as Element does).
fn space_request(
    name: String,
    topic: Option<String>,
    access: RoomAccess,
) -> Result<Request, RoomsError> {
    let mut request = Request::new();
    request.name = Some(name).filter(|name| !name.is_empty());
    request.topic = topic.filter(|topic| !topic.is_empty());

    let mut creation = CreationContent::new();
    creation.room_type = Some(RoomType::Space);
    request.creation_content = Some(raw(&creation)?);

    let mut levels = RoomPowerLevelsContentOverride::new();
    levels.events_default = Some(int!(100));
    request.power_level_content_override = Some(raw(&levels)?);

    match access {
        RoomAccess::Private => request.preset = Some(RoomPreset::PrivateChat),
        RoomAccess::Public => {
            request.preset = Some(RoomPreset::PublicChat);
            request.visibility = Visibility::Public;
        }
        // The join rule in the initial state overrides the preset's `invite` rule.
        RoomAccess::Knock => {
            request.preset = Some(RoomPreset::PrivateChat);
            request.initial_state = vec![
                InitialStateEvent::with_empty_state_key(RoomJoinRulesEventContent::new(
                    JoinRule::Knock,
                ))
                .to_raw_any(),
            ];
        }
    }
    Ok(request)
}

/// Serializes a request field.
fn raw<T: Serialize>(value: &T) -> Result<Raw<T>, RoomsError> {
    Raw::new(value).map_err(|err| RoomsError::Sdk(err.to_string()))
}

/// Parses a room ID; anything else is reported as an invalid room.
fn parse_room(room: &RoomId) -> Result<OwnedRoomId, RoomsError> {
    matrix_sdk::ruma::RoomId::parse(room.as_str())
        .map_err(|_| RoomsError::Sdk("invalid room id".to_owned()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const SPACE: &str = "!space:localhost";
    const CHILD: &str = "!child:example.org";
    const MISSING: &str = "!missing:localhost";
    /// The room ID that `mock_create_room` answers with.
    const CREATED: &str = "!room:example.org";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context whose client is logged in and has joined `SPACE`.
    async fn joined_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let space = matrix_sdk::ruma::RoomId::parse(SPACE).unwrap();
        server.sync_joined_room(&client, &space).await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The answer to `request`: `ActionDone`, `RoomCreated` or an error.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::ActionDone { request: got })
            | Event::Rooms(RoomsEvt::RoomCreated { request: got, .. }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// The bodies of the received requests whose path contains `needle`.
    async fn bodies_of(server: &MatrixMockServer, needle: &str) -> Vec<Value> {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        requests
            .iter()
            .filter(|req| req.url.path().contains(needle))
            .map(|req| serde_json::from_slice(&req.body).unwrap())
            .collect()
    }

    /// Mocks the `m.space.child` state write in any room, answered with an event ID.
    async fn mock_child_put(server: &MatrixMockServer, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/m\.space\.child/.*$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$e:x" })))
            .expect(times)
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn add_child_writes_space_child_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_child_put(&server, 1).await;
        let request = RequestId::next();

        add_child(
            request,
            RoomId::from(SPACE),
            RoomId::from(CHILD),
            true,
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        let bodies = bodies_of(&server, "/state/m.space.child/").await;
        assert_eq!(bodies.len(), 1, "exactly one m.space.child write");
        // The child is not known locally, so its routing server is its room ID's server.
        assert_eq!(bodies[0]["via"], json!(["example.org"]));
        assert_eq!(bodies[0]["suggested"], true);
    }

    #[tokio::test]
    async fn add_child_keeps_existing_order() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        // The space already lists the child with an `order`.
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { SPACE: {
                    "state": { "events": [{
                        "type": "m.space.child",
                        "state_key": CHILD,
                        "event_id": "$child:localhost",
                        "sender": "@alice:localhost",
                        "origin_server_ts": 1,
                        "content": { "via": ["example.org"], "order": "a1" },
                    }] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        mock_child_put(&server, 1).await;
        let request = RequestId::next();

        add_child(
            request,
            RoomId::from(SPACE),
            RoomId::from(CHILD),
            true,
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        let bodies = bodies_of(&server, "/state/m.space.child/").await;
        assert_eq!(bodies.len(), 1, "exactly one m.space.child write");
        assert_eq!(bodies[0]["order"], "a1");
        assert_eq!(bodies[0]["suggested"], true);
    }

    #[tokio::test]
    async fn remove_child_empties_space_child_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_child_put(&server, 1).await;
        let request = RequestId::next();

        remove_child(request, RoomId::from(SPACE), RoomId::from(CHILD), &ctx).await;

        let got = answer_of(&mut rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        let bodies = bodies_of(&server, "/state/m.space.child/").await;
        assert_eq!(bodies, vec![json!({})]);
    }

    #[tokio::test]
    async fn create_space_sends_space_room_type() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        server.mock_create_room().ok().mock_once().mount().await;
        let request = RequestId::next();

        create_space(
            request,
            "Team".to_owned(),
            Some("Weekly".to_owned()),
            RoomAccess::Public,
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated {
                request,
                room: RoomId::from(CREATED),
            }))
        );
        let bodies = bodies_of(&server, "/createRoom").await;
        assert_eq!(bodies.len(), 1, "exactly one createRoom request");
        let body = &bodies[0];
        assert_eq!(body["creation_content"]["type"], "m.space");
        assert_eq!(body["name"], "Team");
        assert_eq!(body["topic"], "Weekly");
        assert_eq!(body["preset"], "public_chat");
        assert_eq!(body["visibility"], "public");
        assert_eq!(body["power_level_content_override"]["events_default"], 100);
    }

    #[tokio::test]
    async fn unknown_space_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_child_put(&server, 0).await;
        let add = RequestId::next();
        let remove = RequestId::next();

        add_child(add, RoomId::from(MISSING), RoomId::from(CHILD), false, &ctx).await;
        let got = answer_of(&mut rx, add).await;
        assert!(matches!(
            got,
            Some(Event::Error { kind: ErrorKind::NotFound, request: Some(r), .. }) if r == add
        ));

        remove_child(remove, RoomId::from(MISSING), RoomId::from(CHILD), &ctx).await;
        let got = answer_of(&mut rx, remove).await;
        assert!(matches!(
            got,
            Some(Event::Error { kind: ErrorKind::NotFound, request: Some(r), .. }) if r == remove
        ));
        assert!(bodies_of(&server, "/state/m.space.child/").await.is_empty());
    }
}
