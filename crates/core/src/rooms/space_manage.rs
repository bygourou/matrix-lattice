//! 2.14c Spaces: manage. A child is an `m.space.child` state event in the space, keyed by the
//! child's room ID. A space is a room whose creation content has the `m.space` room type.

use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::api::client::room::create_room::RoomPowerLevelsContentOverride;
use matrix_sdk::ruma::api::client::room::create_room::v3::{CreationContent, Request, RoomPreset};
use matrix_sdk::ruma::events::InitialStateEvent;
use matrix_sdk::ruma::events::RoomAccountDataEventType;
use matrix_sdk::ruma::events::room::history_visibility::{
    HistoryVisibility, RoomHistoryVisibilityEventContent,
};
use matrix_sdk::ruma::events::room::join_rules::{
    AllowRule, JoinRule, Restricted, RoomJoinRulesEventContent,
};
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::events::space::parent::SpaceParentEventContent;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedServerName, int};
use matrix_sdk::{Client, Room};
use serde::Serialize;
use serde_json::json;

use super::general::{answer, find};
use super::space_list::read_summaries;
use super::space_order::{MAX_ORDER_LEN, OrderEcho, SPACE_ORDER_EVENT, reorder_lexicographically};
use super::{RoomsError, report};
use crate::api::rooms::{RoomAccess, SpaceSummary};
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

/// What `create_space` makes: the space, then its first rooms.
pub(super) struct NewSpace {
    /// Name of the space.
    pub(super) name: String,
    /// Topic of the space.
    pub(super) topic: Option<String>,
    /// Who can join the space; its first rooms follow it.
    pub(super) access: RoomAccess,
    /// Local part of the public alias, used for public spaces only.
    pub(super) alias: Option<String>,
    /// Names of the first rooms, in order; blank names are skipped.
    pub(super) rooms: Vec<String>,
}

/// Creates a space and its first rooms, which become its children; answers
/// `RoomsEvt::RoomCreated` with the space once the children were attempted. A child that fails
/// is reported by `RoomsEvt::SpaceRoomFailed` and does not fail the space.
pub(super) async fn create_space(request: RequestId, new: NewSpace, ctx: &CoreCtx) {
    let outcome = match ctx.client() {
        Some(client) => create_with_rooms(&client, new, request, ctx).await,
        None => Err(RoomsError::NotLoggedIn),
    };
    match outcome {
        Ok(space) => ctx.emit(Event::Rooms(RoomsEvt::RoomCreated {
            request,
            room: RoomId::from(space.room_id().as_str()),
        })),
        Err(err) => {
            tracing::warn!(error = %err, "space creation failed");
            report(request, &err, ctx);
        }
    }
}

/// Creates the space, then each first room in order, then attaches it to the space.
async fn create_with_rooms(
    client: &Client,
    new: NewSpace,
    request: RequestId,
    ctx: &CoreCtx,
) -> Result<Room, RoomsError> {
    let NewSpace {
        name,
        topic,
        access,
        alias,
        rooms,
    } = new;
    let space = send_create(client, name, topic, access, alias).await?;
    for room in rooms
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
    {
        if let Err(err) = add_first_room(client, &space, room, access).await {
            tracing::warn!(error = %err, "first room of the space failed");
            ctx.emit(Event::Rooms(RoomsEvt::SpaceRoomFailed {
                request,
                name: room.to_owned(),
                kind: err.kind(),
            }));
        }
    }
    Ok(space)
}

/// Creates a room named `name` with `space` as its parent, then adds it to the space as a
/// suggested child.
async fn add_first_room(
    client: &Client,
    space: &Room,
    name: &str,
    access: RoomAccess,
) -> Result<(), RoomsError> {
    let request = child_request(client, name, space.room_id(), access);
    let room = client
        .create_room(request)
        .await
        .map_err(RoomsError::from_sdk)?;
    let child = RoomId::from(room.room_id().as_str());
    write_child(space, &child, true).await
}

/// Moves a top-level space to index `to` among the top-level spaces; answers `SpaceMoved`.
pub(super) async fn move_space(
    request: RequestId,
    space: RoomId,
    to: usize,
    echo: &OrderEcho,
    writes: &tokio::sync::Mutex<()>,
    ctx: &CoreCtx,
) {
    let outcome = match ctx.client() {
        Some(client) => move_root(&client, &space, to, echo, writes).await,
        None => Err(RoomsError::NotLoggedIn),
    };
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::SpaceMoved { request })),
        Err(err) => report(request, &err, ctx),
    }
}

/// Writes the orders that move the top-level space `space` to index `to`. Only the spaces whose
/// order changes are written; each write is shown at once through `echo`. The writes are not
/// atomic: when one fails, the orders written before it stay (they are shown, and the list is
/// sent again), and the move is reported as failed. `writes` is held from the read to the last
/// write, so that a move planned meanwhile sees these orders.
async fn move_root(
    client: &Client,
    space: &RoomId,
    to: usize,
    echo: &OrderEcho,
    writes: &tokio::sync::Mutex<()>,
) -> Result<(), RoomsError> {
    let _turn = writes.lock().await;
    let roots: Vec<SpaceSummary> = read_summaries(client, echo)
        .await
        .into_iter()
        .filter(|summary| summary.parents.is_empty())
        .collect();
    let from = roots
        .iter()
        .position(|root| root.id == *space)
        .ok_or(RoomsError::RoomNotFound)?;
    let orders: Vec<Option<String>> = roots.iter().map(|root| root.order.clone()).collect();
    let to = to.min(roots.len().saturating_sub(1));
    let changes = reorder_lexicographically(&orders, from, to, MAX_ORDER_LEN);
    if changes.is_empty() && from != to {
        // No order fits between the neighbours, so the space would not move.
        return Err(RoomsError::Sdk(
            "no room order fits at that position".to_owned(),
        ));
    }
    for (index, order) in changes {
        let Some(root) = roots.get(index) else {
            continue;
        };
        write_order(client, &parse_room(&root.id)?, &order, echo).await?;
    }
    Ok(())
}

/// Writes the MSC3230 `order` of `space` in our room account data, after showing it through
/// `echo`; the echo is dropped again when the write fails.
async fn write_order(
    client: &Client,
    space: &OwnedRoomId,
    order: &str,
    echo: &OrderEcho,
) -> Result<(), RoomsError> {
    let room = client.get_room(space).ok_or(RoomsError::RoomNotFound)?;
    let content = serde_json::value::to_raw_value(&json!({ "order": order }))
        .map_err(|err| RoomsError::Sdk(err.to_string()))?;
    echo.set(space, order);
    let sent = room
        .set_account_data_raw(
            RoomAccountDataEventType::from(SPACE_ORDER_EVENT),
            Raw::from_json(content),
        )
        .await;
    sent.map(|_| ()).map_err(|err| {
        echo.forget(space, order);
        RoomsError::from_sdk(err)
    })
}

/// Sets the `m.space.child` state of `child` in `space`, with the child's routing servers.
/// The write replaces the whole content, so the child's current `order` is kept.
pub(super) async fn write_child(
    space: &Room,
    child: &RoomId,
    suggested: bool,
) -> Result<(), RoomsError> {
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
pub(super) async fn clear_child(space: &Room, child: &RoomId) -> Result<(), RoomsError> {
    let child_id = parse_room(child)?;
    space
        .send_state_event_raw("m.space.child", child_id.as_str(), json!({}))
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// Routing servers for `child`: the servers of its joined members when we know the room,
/// otherwise the server part of its room ID (empty for room versions without one).
pub(super) async fn route_of(space: &Room, child: &OwnedRoomId) -> Vec<OwnedServerName> {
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
    alias: Option<String>,
) -> Result<Room, RoomsError> {
    let request = space_request(name, topic, access, alias)?;
    client
        .create_room(request)
        .await
        .map_err(RoomsError::from_sdk)
}

/// Builds the `createRoom` request of a space: type `m.space`, and events at level 100 so
/// that only admins post in the space (as Element does). Invites are open to everyone in a
/// public space and to admins only otherwise; a public space has a readable history and,
/// when given, an alias.
fn space_request(
    name: String,
    topic: Option<String>,
    access: RoomAccess,
    alias: Option<String>,
) -> Result<Request, RoomsError> {
    let public = access == RoomAccess::Public;
    let mut request = Request::new();
    request.name = Some(name).filter(|name| !name.is_empty());
    request.topic = topic.filter(|topic| !topic.is_empty());
    if public {
        request.room_alias_name = alias.filter(|alias| !alias.is_empty());
    }

    let mut creation = CreationContent::new();
    creation.room_type = Some(RoomType::Space);
    request.creation_content = Some(raw(&creation)?);

    let mut levels = RoomPowerLevelsContentOverride::new();
    levels.events_default = Some(int!(100));
    levels.invite = Some(if public { int!(0) } else { int!(50) });
    request.power_level_content_override = Some(raw(&levels)?);

    let mut initial_state = Vec::new();
    match access {
        RoomAccess::Private => request.preset = Some(RoomPreset::PrivateChat),
        RoomAccess::Public => {
            request.preset = Some(RoomPreset::PublicChat);
            request.visibility = Visibility::Public;
            initial_state.push(
                InitialStateEvent::with_empty_state_key(RoomHistoryVisibilityEventContent::new(
                    HistoryVisibility::WorldReadable,
                ))
                .to_raw_any(),
            );
        }
        // The join rule in the initial state overrides the preset's `invite` rule.
        RoomAccess::Knock => {
            request.preset = Some(RoomPreset::PrivateChat);
            initial_state.push(join_rule_state(JoinRule::Knock));
        }
    }
    request.initial_state = initial_state;
    Ok(request)
}

/// Builds the `createRoom` request of a first room of `space`, with `m.space.parent` pointing
/// at it (canonical, routed through our server). A public space gets a public room; any other
/// space gets a room restricted to the members of the space (as Element does).
fn child_request(
    client: &Client,
    name: &str,
    space: &matrix_sdk::ruma::RoomId,
    access: RoomAccess,
) -> Request {
    let via: Vec<OwnedServerName> = client
        .user_id()
        .map(|user| user.server_name().to_owned())
        .into_iter()
        .collect();
    let mut parent = SpaceParentEventContent::new(via);
    parent.canonical = true;

    let mut request = Request::new();
    request.name = Some(name.to_owned()).filter(|name| !name.is_empty());
    let join_rule = if access == RoomAccess::Public {
        request.preset = Some(RoomPreset::PublicChat);
        JoinRule::Public
    } else {
        request.preset = Some(RoomPreset::PrivateChat);
        JoinRule::Restricted(Restricted::new(vec![AllowRule::room_membership(
            space.to_owned(),
        )]))
    };
    request.initial_state = vec![
        InitialStateEvent::new(space.to_owned(), parent).to_raw_any(),
        join_rule_state(join_rule),
    ];
    request
}

/// The initial `m.room.join_rules` state event for `rule`.
fn join_rule_state(rule: JoinRule) -> Raw<matrix_sdk::ruma::events::AnyInitialStateEvent> {
    InitialStateEvent::with_empty_state_key(RoomJoinRulesEventContent::new(rule)).to_raw_any()
}

/// Serializes a request field.
fn raw<T: Serialize>(value: &T) -> Result<Raw<T>, RoomsError> {
    Raw::new(value).map_err(|err| RoomsError::Sdk(err.to_string()))
}

/// Parses a room ID; anything else is reported as an invalid room.
pub(super) fn parse_room(room: &RoomId) -> Result<OwnedRoomId, RoomsError> {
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
    use wiremock::{Mock, Respond, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const SPACE: &str = "!space:localhost";
    const CHILD: &str = "!child:example.org";
    const MISSING: &str = "!missing:localhost";
    const ROOT_A: &str = "!roota:localhost";
    const ROOT_B: &str = "!rootb:localhost";
    const ROOT_C: &str = "!rootc:localhost";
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
            | Event::Rooms(RoomsEvt::RoomCreated { request: got, .. })
            | Event::Rooms(RoomsEvt::SpaceMoved { request: got }) => *got == request,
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
            NewSpace {
                name: "Team".to_owned(),
                topic: Some("Weekly".to_owned()),
                access: RoomAccess::Public,
                alias: None,
                rooms: Vec::new(),
            },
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

    /// Answers `createRoom`: the space (its request has `creation_content`) gets `CREATED`, a
    /// first room gets `!<name>:example.org`, and the room named `refused` gets a 400.
    struct CreateRoomStub {
        refused: Option<&'static str>,
    }

    impl Respond for CreateRoomStub {
        fn respond(&self, req: &wiremock::Request) -> ResponseTemplate {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
            if body.get("creation_content").is_some() {
                return ResponseTemplate::new(200).set_body_json(json!({ "room_id": CREATED }));
            }
            let name = body["name"].as_str().unwrap_or_default();
            if self.refused == Some(name) {
                return ResponseTemplate::new(400)
                    .set_body_json(json!({ "errcode": "M_UNKNOWN", "error": "refused" }));
            }
            let room = format!("!{}:example.org", name.to_lowercase());
            ResponseTemplate::new(200).set_body_json(json!({ "room_id": room }))
        }
    }

    /// Mocks `createRoom` with `CreateRoomStub`.
    async fn mock_create_rooms(server: &MatrixMockServer, refused: Option<&'static str>) {
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .respond_with(CreateRoomStub { refused })
            .mount(server.server())
            .await;
    }

    /// The `initial_state` event of type `kind` in a `createRoom` body.
    fn initial_state<'a>(body: &'a Value, kind: &str) -> Option<&'a Value> {
        body["initial_state"]
            .as_array()?
            .iter()
            .find(|event| event["type"] == kind)
    }

    /// The `createRoom` bodies of the first rooms (those without `creation_content`).
    async fn first_room_bodies(server: &MatrixMockServer) -> Vec<Value> {
        bodies_of(server, "/createRoom")
            .await
            .into_iter()
            .filter(|body| body.get("creation_content").is_none())
            .collect()
    }

    #[tokio::test]
    async fn create_space_sets_power_and_history_for_public() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_create_rooms(&server, None).await;
        let request = RequestId::next();

        create_space(
            request,
            NewSpace {
                name: "Team".to_owned(),
                topic: None,
                access: RoomAccess::Public,
                alias: Some("team".to_owned()),
                rooms: Vec::new(),
            },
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
        assert_eq!(body["room_alias_name"], "team");
        assert_eq!(body["power_level_content_override"]["events_default"], 100);
        assert_eq!(body["power_level_content_override"]["invite"], 0);
        let history = initial_state(body, "m.room.history_visibility")
            .expect("a public space has a history visibility state");
        assert_eq!(history["content"]["history_visibility"], "world_readable");
    }

    #[tokio::test]
    async fn create_space_private_children_are_restricted() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_create_rooms(&server, None).await;
        mock_child_put(&server, 2).await;
        let request = RequestId::next();

        create_space(
            request,
            NewSpace {
                name: "Team".to_owned(),
                topic: None,
                access: RoomAccess::Private,
                alias: Some("team".to_owned()),
                rooms: vec!["General".to_owned(), "Random".to_owned()],
            },
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
        ));
        let space = bodies_of(&server, "/createRoom")
            .await
            .into_iter()
            .find(|body| body.get("creation_content").is_some())
            .expect("the space is created");
        assert!(
            space.get("room_alias_name").is_none(),
            "no alias for a private space"
        );
        assert_eq!(space["power_level_content_override"]["invite"], 50);
        assert!(initial_state(&space, "m.room.history_visibility").is_none());

        let rooms = first_room_bodies(&server).await;
        assert_eq!(rooms.len(), 2, "one createRoom per first room");
        for room in &rooms {
            assert_eq!(room["preset"], "private_chat");
            let join = initial_state(room, "m.room.join_rules").expect("join rules are set");
            assert_eq!(join["content"]["join_rule"], "restricted");
            assert_eq!(
                join["content"]["allow"],
                json!([{ "type": "m.room_membership", "room_id": CREATED }])
            );
            let parent = initial_state(room, "m.space.parent").expect("the parent is set");
            assert_eq!(parent["state_key"], CREATED);
            assert_eq!(parent["content"]["canonical"], true);
        }
        let puts = bodies_of(&server, "/state/m.space.child/").await;
        assert_eq!(puts.len(), 2, "each first room is a child of the space");
        assert!(puts.iter().all(|body| body["suggested"] == true));
    }

    #[tokio::test]
    async fn create_space_skips_blank_room_names() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_create_rooms(&server, None).await;
        mock_child_put(&server, 2).await;
        let request = RequestId::next();

        create_space(
            request,
            NewSpace {
                name: "Team".to_owned(),
                topic: None,
                access: RoomAccess::Public,
                alias: None,
                rooms: vec![
                    "General".to_owned(),
                    "  ".to_owned(),
                    String::new(),
                    " Random ".to_owned(),
                ],
            },
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert!(matches!(
            got,
            Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
        ));
        let names: Vec<String> = first_room_bodies(&server)
            .await
            .iter()
            .map(|body| body["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(names, ["General", "Random"]);
    }

    #[tokio::test]
    async fn failed_child_still_answers_space() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        mock_create_rooms(&server, Some("Random")).await;
        mock_child_put(&server, 1).await;
        let request = RequestId::next();

        create_space(
            request,
            NewSpace {
                name: "Team".to_owned(),
                topic: None,
                access: RoomAccess::Public,
                alias: None,
                rooms: vec!["General".to_owned(), "Random".to_owned()],
            },
            &ctx,
        )
        .await;

        let mut events = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            events.push(evt);
        }
        assert!(
            events.contains(&Event::Rooms(RoomsEvt::RoomCreated {
                request,
                room: RoomId::from(CREATED),
            })),
            "the space is answered: {events:?}"
        );
        let failed = events
            .iter()
            .position(|evt| matches!(evt, Event::Rooms(RoomsEvt::SpaceRoomFailed { .. })));
        let answered = events.iter().position(|evt| {
            matches!(evt, Event::Rooms(RoomsEvt::RoomCreated { request: got, .. }) if *got == request)
        });
        assert_eq!(
            events
                .iter()
                .filter(|evt| matches!(evt, Event::Rooms(RoomsEvt::SpaceRoomFailed { .. })))
                .count(),
            1,
            "the failed child is reported: {events:?}"
        );
        assert!(
            matches!(
                failed.map(|index| &events[index]),
                Some(Event::Rooms(RoomsEvt::SpaceRoomFailed { request: got, name, .. }))
                    if *got == request && name == "Random"
            ),
            "the failed child is named, with the space's request: {events:?}"
        );
        assert!(
            failed < answered,
            "the failure comes before the space's answer: {events:?}"
        );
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

    /// A joined space `id` named `name`, with no children.
    fn joined_space(id: &str, name: &str) -> Value {
        let tag = id.trim_start_matches('!').replace(':', "_");
        json!({
            "state": { "events": [
                {
                    "type": "m.room.create",
                    "event_id": format!("$create_{tag}:localhost"),
                    "origin_server_ts": 1,
                    "room_id": id,
                    "state_key": "",
                    "sender": "@alice:localhost",
                    "content": { "type": "m.space", "creator": "@alice:localhost" },
                },
                {
                    "type": "m.room.name",
                    "event_id": format!("$name_{tag}:localhost"),
                    "origin_server_ts": 1,
                    "room_id": id,
                    "state_key": "",
                    "sender": "@alice:localhost",
                    "content": { "name": name },
                },
            ] },
            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
        })
    }

    /// A context whose client has synced the joined rooms `joined` (room ID -> sync JSON).
    async fn joined_rooms_ctx(
        server: &MatrixMockServer,
        dir: &Path,
        joined: Value,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": joined },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// Mocks the space order write in any room, answered `times` times.
    async fn mock_order_put(server: &MatrixMockServer, times: u64) {
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/account_data/org\.matrix\.msc3230\.space_order$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(times)
            .mount(server.server())
            .await;
    }

    /// The `(room, order)` of each space order write received; `room` is the room ID as it
    /// appears in the path.
    async fn order_writes(server: &MatrixMockServer) -> Vec<(String, String)> {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        requests
            .iter()
            .filter(|req| {
                req.url
                    .path()
                    .contains("/account_data/org.matrix.msc3230.space_order")
            })
            .map(|req| {
                let room = req
                    .url
                    .path()
                    .split("/rooms/")
                    .nth(1)
                    .and_then(|rest| rest.split('/').next())
                    .unwrap_or_default()
                    .to_owned();
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                (room, body["order"].as_str().unwrap_or_default().to_owned())
            })
            .collect()
    }

    #[tokio::test]
    async fn move_space_writes_account_data_and_answers() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        // Two top-level spaces without orders: Alpha is first by name.
        let (ctx, mut rx) = joined_rooms_ctx(
            &server,
            dir.path(),
            json!({
                ROOT_A: joined_space(ROOT_A, "Alpha"),
                ROOT_B: joined_space(ROOT_B, "Beta"),
            }),
        )
        .await;
        mock_order_put(&server, 2).await;
        let echo = OrderEcho::default();
        let request = RequestId::next();

        // Alpha moves to index 1, after Beta.
        move_space(
            request,
            RoomId::from(ROOT_A),
            1,
            &echo,
            &tokio::sync::Mutex::new(()),
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::SpaceMoved { request })));
        let writes = order_writes(&server).await;
        assert_eq!(writes.len(), 2, "one order written per space: {writes:?}");
        let order_in = |needle: &str| {
            writes
                .iter()
                .find(|(room, _)| room.contains(needle))
                .map(|(_, order)| order.clone())
        };
        let (Some(alpha), Some(beta)) = (order_in("roota"), order_in("rootb")) else {
            panic!("both spaces get an order: {writes:?}");
        };
        assert!(beta < alpha, "Beta now sorts first: {writes:?}");
        // The new order shows at once, before the server echoes it.
        let alpha_id = OwnedRoomId::try_from(ROOT_A).unwrap();
        assert_eq!(echo.resolve(&alpha_id, None), Some(alpha));
    }

    #[tokio::test]
    async fn move_space_unknown_space_errors() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_rooms_ctx(
            &server,
            dir.path(),
            json!({ ROOT_A: joined_space(ROOT_A, "Alpha") }),
        )
        .await;
        mock_order_put(&server, 0).await;
        let request = RequestId::next();

        move_space(
            request,
            RoomId::from(MISSING),
            0,
            &OrderEcho::default(),
            &tokio::sync::Mutex::new(()),
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert!(matches!(
            got,
            Some(Event::Error { kind: ErrorKind::NotFound, request: Some(r), .. }) if r == request
        ));
        assert!(order_writes(&server).await.is_empty());
    }

    /// Two moves started together end in the order of two moves one after the other: Alpha
    /// to the end and Gamma to the front both give Gamma, Beta, Alpha.
    #[tokio::test]
    async fn moves_at_once_plan_from_each_others_orders() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_rooms_ctx(
            &server,
            dir.path(),
            json!({
                ROOT_A: joined_space(ROOT_A, "Alpha"),
                ROOT_B: joined_space(ROOT_B, "Beta"),
                ROOT_C: joined_space(ROOT_C, "Gamma"),
            }),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/account_data/org\.matrix\.msc3230\.space_order$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;
        let echo = OrderEcho::default();
        let writes = tokio::sync::Mutex::new(());
        let (first, second) = (RequestId::next(), RequestId::next());

        tokio::join!(
            move_space(first, RoomId::from(ROOT_A), 2, &echo, &writes, &ctx),
            move_space(second, RoomId::from(ROOT_C), 0, &echo, &writes, &ctx),
        );

        let mut answers = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            answers.push(evt);
        }
        assert!(answers.contains(&Event::Rooms(RoomsEvt::SpaceMoved { request: first })));
        assert!(answers.contains(&Event::Rooms(RoomsEvt::SpaceMoved { request: second })));
        let client = ctx.client().expect("the client is set");
        let ids: Vec<String> = read_summaries(&client, &echo)
            .await
            .into_iter()
            .filter(|summary| summary.parents.is_empty())
            .map(|summary| summary.id.as_str().to_owned())
            .collect();
        assert_eq!(ids, [ROOT_C, ROOT_B, ROOT_A]);
    }

    /// A write the server refuses is answered as an error, its order is not shown, and no
    /// later write is attempted.
    #[tokio::test]
    async fn refused_order_write_answers_error_and_drops_its_echo() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_rooms_ctx(
            &server,
            dir.path(),
            json!({
                ROOT_A: joined_space(ROOT_A, "Alpha"),
                ROOT_B: joined_space(ROOT_B, "Beta"),
            }),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/account_data/org\.matrix\.msc3230\.space_order$",
            ))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(json!({ "errcode": "M_UNKNOWN", "error": "refused" })),
            )
            .mount(server.server())
            .await;
        let echo = OrderEcho::default();
        let request = RequestId::next();

        // Alpha moves after Beta, which needs two writes: the first one is refused.
        move_space(
            request,
            RoomId::from(ROOT_A),
            1,
            &echo,
            &tokio::sync::Mutex::new(()),
            &ctx,
        )
        .await;

        let got = answer_of(&mut rx, request).await;
        assert!(matches!(
            got,
            Some(Event::Error { request: Some(r), .. }) if r == request
        ));
        assert_eq!(order_writes(&server).await.len(), 1);
        for root in [ROOT_A, ROOT_B] {
            let id = OwnedRoomId::try_from(root).unwrap();
            assert_eq!(echo.resolve(&id, None), None, "{root} shows no echo");
        }
    }
}
