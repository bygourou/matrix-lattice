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
