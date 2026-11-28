use std::path::Path;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::rooms::CreateRoomOptions;
use crate::api::{Area, ErrorKind};
use crate::rooms::create::create_room;
use crate::test_util::{self, await_event};

const ROOM: &str = "!room:localhost";
const SPACE_EDITABLE: &str = "!editable:localhost";
const SPACE_OTHER: &str = "!other:localhost";
const SPACE_READONLY: &str = "!readonly:localhost";
const MISSING: &str = "!missing:localhost";
const BOB: &str = "@bob:localhost";
const TIMEOUT: Duration = Duration::from_secs(5);

/// A joined room with `state` events, as a sync response carries it.
fn joined(state: Vec<Value>) -> Value {
    json!({
        "state": { "events": state },
        "timeline": { "events": [], "limited": false, "prev_batch": "p" }
    })
}

/// A state event with an empty state key.
fn state_event(kind: &str, content: Value) -> Value {
    json!({
        "type": kind,
        "state_key": "",
        "event_id": format!("${kind}:localhost"),
        "sender": BOB,
        "origin_server_ts": 1,
        "content": content,
    })
}

/// The state of a space that `creator` made, with `levels` as its power levels.
fn space_state(creator: &str, levels: Value) -> Vec<Value> {
    vec![
        state_event(
            "m.room.create",
            json!({ "creator": creator, "type": "m.space" }),
        ),
        state_event("m.room.power_levels", levels),
    ]
}

/// Power levels where `own` is at 100 and everything else needs 50 (state events).
fn levels(own: &str) -> Value {
    json!({
        "users": { own: 100, BOB: 0 },
        "users_default": 0,
        "events_default": 0,
        "state_default": 50,
        "ban": 50,
        "kick": 50,
        "invite": 0,
        "redact": 50,
    })
}

/// Power levels where we are a plain member: state events need 50.
fn member_levels() -> Value {
    json!({
        "users": { BOB: 100 },
        "users_default": 0,
        "events_default": 0,
        "state_default": 50,
        "ban": 50,
        "kick": 50,
        "invite": 0,
        "redact": 50,
    })
}

/// A context on `client`, which has joined the rooms `rooms` (ID and state).
async fn synced_ctx(
    server: &MatrixMockServer,
    client: Client,
    dir: &Path,
    rooms: Vec<(&str, Vec<Value>)>,
) -> (CoreCtx, broadcast::Receiver<Event>) {
    let join: serde_json::Map<String, Value> = rooms
        .into_iter()
        .map(|(id, state)| (id.to_owned(), joined(state)))
        .collect();
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "next_batch": "s1",
            "rooms": { "join": join },
        })))
        .mount(server.server())
        .await;
    client.sync_once(SyncSettings::default()).await.unwrap();
    let (tx, rx) = broadcast::channel(32);
    let ctx = CoreCtx::new(test_util::test_config(dir), tx);
    ctx.set_client(Some(client));
    (ctx, rx)
}

/// The standard fixture: a room, a space we can edit, another space we can edit, and a space we
/// cannot edit. All are joined; `own` is at 100 in the spaces we can edit.
fn fixture(own: &str) -> Vec<(&'static str, Vec<Value>)> {
    vec![
        (
            ROOM,
            vec![
                state_event("m.room.create", json!({ "creator": own })),
                state_event("m.room.power_levels", levels(own)),
            ],
        ),
        (SPACE_EDITABLE, space_state(own, levels(own))),
        (SPACE_OTHER, space_state(own, levels(own))),
        (SPACE_READONLY, space_state(BOB, member_levels())),
    ]
}

/// The answer to `request`: the expected event, or the error that came first.
async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
    await_event(rx, TIMEOUT, |evt| match evt {
        Event::Rooms(RoomsEvt::ActionDone { request: got }) => *got == request,
        Event::Rooms(RoomsEvt::SpaceTargets { request: got, .. }) => *got == request,
        Event::Error {
            area: Area::Rooms,
            request: Some(got),
            ..
        } => *got == request,
        _ => false,
    })
    .await
}

/// Mounts a state write answering `count` times (any `m.space.*` event).
async fn expect_space_writes(server: &MatrixMockServer, count: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.space\.(child|parent)/?"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$w:localhost" })),
        )
        .expect(count)
        .mount(server.server())
        .await;
}

#[tokio::test]
async fn space_targets_lists_editable_spaces_only() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    let request = RequestId::next();
    let order = OrderEcho::default();

    targets(
        request,
        RoomId::from(ROOM),
        SpaceScope::Home {
            show_all_rooms: false,
        },
        &order,
        &ctx,
    )
    .await;

    let Some(Event::Rooms(RoomsEvt::SpaceTargets {
        current, spaces, ..
    })) = answer_of(&mut rx, request).await
    else {
        panic!("expected the targets");
    };
    assert_eq!(current, None);
    let mut ids: Vec<&str> = spaces.iter().map(|space| space.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, [SPACE_EDITABLE, SPACE_OTHER]);
}

#[tokio::test]
async fn space_targets_keeps_scope_space_as_current_when_editable() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    let request = RequestId::next();
    let order = OrderEcho::default();

    targets(
        request,
        RoomId::from(ROOM),
        SpaceScope::Space(RoomId::from(SPACE_EDITABLE)),
        &order,
        &ctx,
    )
    .await;

    let Some(Event::Rooms(RoomsEvt::SpaceTargets { current, .. })) =
        answer_of(&mut rx, request).await
    else {
        panic!("expected the targets");
    };
    assert_eq!(current, Some(RoomId::from(SPACE_EDITABLE)));
}

#[tokio::test]
async fn space_targets_scope_space_not_editable_is_no_current() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    let request = RequestId::next();
    let order = OrderEcho::default();

    targets(
        request,
        RoomId::from(ROOM),
        SpaceScope::Space(RoomId::from(SPACE_READONLY)),
        &order,
        &ctx,
    )
    .await;

    let Some(Event::Rooms(RoomsEvt::SpaceTargets { current, .. })) =
        answer_of(&mut rx, request).await
    else {
        panic!("expected the targets");
    };
    assert_eq!(current, None);
}

#[tokio::test]
async fn space_targets_unknown_room_reports_not_found() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    let request = RequestId::next();
    let order = OrderEcho::default();

    targets(
        request,
        RoomId::from(MISSING),
        SpaceScope::Home {
            show_all_rooms: false,
        },
        &order,
        &ctx,
    )
    .await;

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
async fn move_to_space_adds_then_removes_from_source() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    // Child in the target, parent in the room, then the source's child and its parent.
    expect_space_writes(&server, 4).await;
    let request = RequestId::next();

    move_to(
        request,
        RoomId::from(ROOM),
        RoomId::from(SPACE_OTHER),
        Some(RoomId::from(SPACE_EDITABLE)),
        &ctx,
    )
    .await;

    assert_eq!(
        answer_of(&mut rx, request).await,
        Some(Event::Rooms(RoomsEvt::ActionDone { request }))
    );
    server.server().verify().await;
}

#[tokio::test]
async fn add_to_space_writes_only_the_target() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    // The child in the target, and the parent in the room: nothing is removed.
    expect_space_writes(&server, 2).await;
    let request = RequestId::next();

    move_to(
        request,
        RoomId::from(ROOM),
        RoomId::from(SPACE_OTHER),
        None,
        &ctx,
    )
    .await;

    assert_eq!(
        answer_of(&mut rx, request).await,
        Some(Event::Rooms(RoomsEvt::ActionDone { request }))
    );
    server.server().verify().await;
}

#[tokio::test]
async fn candidates_are_joined_rooms_that_are_not_children() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let mut rooms = fixture(&own);
    // ROOM is already a child of SPACE_EDITABLE.
    for (id, state) in rooms.iter_mut() {
        if *id == SPACE_EDITABLE {
            state.push(json!({
                "type": "m.space.child",
                "state_key": ROOM,
                "event_id": "$child:localhost",
                "sender": BOB,
                "origin_server_ts": 1,
                "content": { "via": ["localhost"] },
            }));
        }
    }
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), rooms).await;
    let request = RequestId::next();

    candidates(request, RoomId::from(SPACE_EDITABLE), &ctx).await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
        matches!(evt, Event::Rooms(RoomsEvt::SpaceCandidates { request: got, .. }) if *got == request)
    })
    .await;
    let Some(Event::Rooms(RoomsEvt::SpaceCandidates { rooms, .. })) = got else {
        panic!("expected the candidates, got {got:?}");
    };
    let mut ids: Vec<&str> = rooms.iter().map(|room| room.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![SPACE_OTHER, SPACE_READONLY]);
}

#[tokio::test]
async fn candidates_of_a_space_we_cannot_edit_are_forbidden() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    let request = RequestId::next();

    candidates(request, RoomId::from(SPACE_READONLY), &ctx).await;

    assert!(matches!(
        answer_of(&mut rx, request).await,
        Some(Event::Error {
            kind: ErrorKind::Forbidden,
            ..
        })
    ));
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

#[tokio::test]
async fn create_in_space_gives_parent_then_adds_child() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    server.mock_create_room().ok().mock_once().mount().await;
    // The child event in the space; the parent event is part of the creation.
    expect_space_writes(&server, 1).await;
    let request = RequestId::next();
    let options = CreateRoomOptions {
        name: "Team".to_owned(),
        space: Some(RoomId::from(SPACE_EDITABLE)),
        ..Default::default()
    };

    create_room(request, options, &ctx).await;

    assert!(matches!(
        await_event(&mut rx, TIMEOUT, |evt| matches!(
            evt,
            Event::Rooms(RoomsEvt::RoomCreated { request: got, .. }) if *got == request
        ))
        .await,
        Some(Event::Rooms(RoomsEvt::RoomCreated { .. }))
    ));
    let bodies = create_bodies(&server).await;
    assert_eq!(bodies.len(), 1, "exactly one createRoom request");
    let parent = bodies[0]["initial_state"]
        .as_array()
        .and_then(|events| {
            events
                .iter()
                .find(|event| event["type"] == "m.space.parent")
        })
        .expect("the room names the space as its parent");
    assert_eq!(parent["state_key"], SPACE_EDITABLE);
    assert_eq!(parent["content"]["canonical"], true);
    server.server().verify().await;
}

#[tokio::test]
async fn create_in_space_we_cannot_edit_is_forbidden_and_creates_nothing() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/createRoom"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "room_id": "!new:localhost" })),
        )
        .expect(0)
        .mount(server.server())
        .await;
    let request = RequestId::next();
    let options = CreateRoomOptions {
        name: "Team".to_owned(),
        space: Some(RoomId::from(SPACE_READONLY)),
        ..Default::default()
    };

    create_room(request, options, &ctx).await;

    assert!(matches!(
        answer_of(&mut rx, request).await,
        Some(Event::Error {
            kind: ErrorKind::Forbidden,
            ..
        })
    ));
    server.server().verify().await;
}

#[tokio::test]
async fn move_to_space_we_cannot_edit_is_forbidden_and_writes_nothing() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    expect_space_writes(&server, 0).await;
    let request = RequestId::next();

    move_to(
        request,
        RoomId::from(ROOM),
        RoomId::from(SPACE_READONLY),
        Some(RoomId::from(SPACE_EDITABLE)),
        &ctx,
    )
    .await;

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
async fn move_from_space_we_cannot_edit_writes_nothing() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    expect_space_writes(&server, 0).await;
    let request = RequestId::next();

    move_to(
        request,
        RoomId::from(ROOM),
        RoomId::from(SPACE_OTHER),
        Some(RoomId::from(SPACE_READONLY)),
        &ctx,
    )
    .await;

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
async fn move_unknown_room_reports_not_found() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let client = server.client_builder().build().await;
    let own = client.user_id().unwrap().to_string();
    let (ctx, mut rx) = synced_ctx(&server, client, dir.path(), fixture(&own)).await;
    expect_space_writes(&server, 0).await;
    let request = RequestId::next();

    move_to(
        request,
        RoomId::from(MISSING),
        RoomId::from(SPACE_OTHER),
        None,
        &ctx,
    )
    .await;

    assert_eq!(
        answer_of(&mut rx, request).await,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
    server.server().verify().await;
}
