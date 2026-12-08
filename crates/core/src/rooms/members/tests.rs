use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use matrix_sdk::config::SyncSettings;
use matrix_sdk::ruma::Int;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use wiremock::matchers::{body_json, body_partial_json, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::{ErrorKind, ListDiff, list_channel};
use crate::test_util::{self, await_event};

const ROOM: &str = "!room:localhost";
const ALICE: &str = "@alice:localhost";
const BOB: &str = "@bob:localhost";
const CAROL: &str = "@carol:localhost";
const DAVE: &str = "@dave:localhost";
const TIMEOUT: Duration = Duration::from_secs(5);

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
    mount_sync(&server, json!({ "next_batch": "s1", "rooms": rooms })).await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    Harness {
        server,
        ctx,
        rx,
        _dir: dir,
    }
}

/// Answers the sync endpoint with `body`.
async fn mount_sync(server: &MatrixMockServer, body: Value) {
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server.server())
        .await;
}

/// Answers the sync endpoint with `bodies` in turn; the last one repeats.
async fn mount_sync_sequence(server: &MatrixMockServer, bodies: Vec<Value>) {
    let answered = AtomicUsize::new(0);
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(move |_: &wiremock::Request| {
            let index = answered
                .fetch_add(1, Ordering::SeqCst)
                .min(bodies.len() - 1);
            ResponseTemplate::new(200).set_body_json(bodies[index].clone())
        })
        .mount(server.server())
        .await;
}

/// Answers the room members endpoint, in case the SDK fetches the list. Same members as
/// the sync state.
async fn mount_members(server: &MatrixMockServer, members: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/members$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": members })))
        .mount(server.server())
        .await;
}

/// A joined `ROOM` whose state holds `state` events.
fn joined_rooms(state: &[Value]) -> Value {
    json!({
        "join": {
            ROOM: {
                "state": { "events": state },
                "timeline": { "events": [], "limited": false, "prev_batch": "p" }
            }
        }
    })
}

/// A membership state event of `user` in `ROOM`.
fn member(user: &str, membership: &str, name: Option<&str>) -> Value {
    let mut content = json!({ "membership": membership });
    if let Some(name) = name {
        content["displayname"] = json!(name);
    }
    json!({
        "type": "m.room.member",
        "event_id": format!("$member_{}:localhost", user.trim_start_matches('@').replace(':', "_")),
        "origin_server_ts": 1,
        "room_id": ROOM,
        "state_key": user,
        "sender": ALICE,
        "content": content,
    })
}

/// The membership events of `ROOM`: Alice joined, Bob joined, Carol invited.
fn member_events() -> Vec<Value> {
    vec![
        member(ALICE, "join", Some("Alice")),
        member(BOB, "join", Some("Bob")),
        member(CAROL, "invite", Some("Carol")),
    ]
}

/// A power levels state event of `ROOM` giving each listed user its level.
fn power_levels(event_id: &str, users: &[(&str, i64)]) -> Value {
    let users: serde_json::Map<String, Value> = users
        .iter()
        .map(|(user, level)| ((*user).to_owned(), json!(level)))
        .collect();
    json!({
        "type": "m.room.power_levels",
        "event_id": event_id,
        "origin_server_ts": 1,
        "room_id": ROOM,
        "state_key": "",
        "sender": ALICE,
        "content": { "users": users },
    })
}

/// The state of `ROOM`: creator Alice (power 100), then the member events.
fn members_state() -> Vec<Value> {
    let mut state = vec![
        json!({
            "type": "m.room.create",
            "event_id": "$create:localhost",
            "origin_server_ts": 1,
            "room_id": ROOM,
            "state_key": "",
            "sender": ALICE,
            "content": { "creator": ALICE },
        }),
        power_levels("$power:localhost", &[(ALICE, 100)]),
    ];
    state.extend(member_events());
    state
}

fn row(id: &str, name: Option<&str>, power: i64, state: MemberState) -> Member {
    Member {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: None,
        power_level: power,
        state,
    }
}

#[test]
fn member_mapping_maps_membership_and_power() {
    assert_eq!(member_state(&MembershipState::Join), MemberState::Joined);
    assert_eq!(member_state(&MembershipState::Invite), MemberState::Invited);
    assert_eq!(member_state(&MembershipState::Knock), MemberState::Knocking);
    assert_eq!(member_state(&MembershipState::Ban), MemberState::Banned);
    assert_eq!(member_state(&MembershipState::Leave), MemberState::Left);

    assert_eq!(power_of(UserPowerLevel::Int(Int::from(50))), 50);
    assert_eq!(power_of(UserPowerLevel::Int(Int::from(-1))), -1);
    assert_eq!(power_of(UserPowerLevel::Infinite), i64::MAX);

    let got = member_row(
        UserId::from(ALICE),
        Some("Alice"),
        Some(MxcUri::from("mxc://localhost/alice")),
        UserPowerLevel::Int(Int::from(100)),
        &MembershipState::Join,
    );
    assert_eq!(
        got,
        Member {
            id: UserId::from(ALICE),
            display_name: Some("Alice".to_owned()),
            avatar: Some(MxcUri::from("mxc://localhost/alice")),
            power_level: 100,
            state: MemberState::Joined,
        }
    );
}

#[test]
fn members_sorted_by_power_then_name() {
    let mut rows = vec![
        row("@zed:b.c", Some("Zed"), 0, MemberState::Joined),
        row("@amy:b.c", Some("amy"), 0, MemberState::Joined),
        row("@root:b.c", None, 100, MemberState::Joined),
        row("@bob:b.c", Some("Bob"), 50, MemberState::Joined),
        // Same name: the ID breaks the tie.
        row("@sam2:b.c", Some("Sam"), 0, MemberState::Invited),
        row("@sam1:b.c", Some("Sam"), 0, MemberState::Joined),
    ];
    sort_members(&mut rows);
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "@root:b.c",
            "@bob:b.c",
            "@amy:b.c",
            "@sam1:b.c",
            "@sam2:b.c",
            "@zed:b.c"
        ]
    );
}

#[tokio::test]
async fn members_stream_emits_initial_list() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    mount_sync(
        &server,
        json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) }),
    )
    .await;
    mount_members(&server, member_events()).await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    let (sink, mut stream) = list_channel::<Member>(16);
    let room = RoomId::from(ROOM);

    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &ctx,
    );

    let first = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the member list arrives within 5s");
    assert_eq!(
        first,
        Some(ListDiff::Reset(vec![
            row(ALICE, Some("Alice"), 100, MemberState::Joined),
            row(BOB, Some("Bob"), 0, MemberState::Joined),
            row(CAROL, Some("Carol"), 0, MemberState::Invited),
        ]))
    );
}

/// Syncs a second membership change (Dave joins) and checks the list is re-sent.
#[tokio::test]
async fn members_stream_resets_on_membership_change() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let first_sync = json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) });
    let joined_later = json!({
        "next_batch": "s2",
        "rooms": joined_rooms(&[member(DAVE, "join", Some("Dave"))]),
    });
    // The first answer is the initial state; the second adds Dave.
    mount_sync_sequence(&server, vec![first_sync, joined_later]).await;
    mount_members(&server, member_events()).await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client.clone()));
    let (sink, mut stream) = list_channel::<Member>(16);
    let room = RoomId::from(ROOM);
    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &ctx,
    );
    let mut list: Vec<Member> = Vec::new();
    let initial = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the member list arrives within 5s")
        .expect("the stream is open");
    initial.apply(&mut list).unwrap();
    assert_eq!(list.len(), 3);

    client.sync_once(SyncSettings::default()).await.unwrap();

    tokio::time::timeout(TIMEOUT, async {
        while !list.iter().any(|row| row.id.as_str() == DAVE) {
            let diff = stream.next().await.expect("the stream is open");
            diff.apply(&mut list).unwrap();
        }
    })
    .await
    .expect("Dave shows up within 5s");
    let dave = list.iter().find(|row| row.id.as_str() == DAVE).unwrap();
    assert_eq!(dave.state, MemberState::Joined);
    assert_eq!(list.len(), 4);
}

#[tokio::test]
async fn invite_emits_action_done() {
    let mut h = harness(joined_rooms(&members_state())).await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
        .and(body_partial_json(json!({ "user_id": DAVE })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from(DAVE),
        None,
        &h.ctx,
    )
    .await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[tokio::test]
async fn kick_ban_unban_send_reason() {
    let mut h = harness(joined_rooms(&members_state())).await;
    for (action, endpoint) in [
        (Moderation::Kick, "kick"),
        (Moderation::Ban, "ban"),
        (Moderation::Unban, "unban"),
    ] {
        Mock::given(method("POST"))
            .and(path_regex(format!(
                r"^/_matrix/client/v3/rooms/.*/{endpoint}$"
            )))
            .and(body_partial_json(
                json!({ "user_id": BOB, "reason": endpoint }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        moderate(
            request,
            action,
            RoomId::from(ROOM),
            UserId::from(BOB),
            Some(endpoint.to_owned()),
            &h.ctx,
        )
        .await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
                matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
            })
            .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    }
    h.server.server().verify().await;
}

#[tokio::test]
async fn search_users_maps_results() {
    let mut h = harness(json!({})).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/user_directory/search"))
        .and(body_partial_json(json!({ "search_term": "bo" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "limited": false,
            "results": [
                {
                    "user_id": BOB,
                    "display_name": "Bob",
                    "avatar_url": "mxc://localhost/bob"
                },
                { "user_id": "@bogus:localhost" }
            ]
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    search_users(request, "bo".to_owned(), 10, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Rooms(RoomsEvt::UserSearchResults {
            request,
            users: vec![
                UserHit {
                    id: UserId::from(BOB),
                    display_name: Some("Bob".to_owned()),
                    avatar: Some(MxcUri::from("mxc://localhost/bob")),
                },
                UserHit {
                    id: UserId::from("@bogus:localhost"),
                    display_name: None,
                    avatar: None,
                },
            ],
        }))
    );
    h.server.server().verify().await;
}

#[tokio::test]
async fn existing_profile_emits_user_profile() {
    let mut h = harness(json!({})).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/profile/.*$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "displayname": "Bob"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    user_profile(request, UserId::from(BOB), &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserProfile { request: got, .. }) if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Rooms(RoomsEvt::UserProfile {
            request,
            user: UserId::from(BOB),
        }))
    );
    h.server.server().verify().await;
}

#[tokio::test]
async fn missing_profile_reports_not_found() {
    let mut h = harness(json!({})).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/_matrix/client/v3/profile/.*$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Profile not found"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    user_profile(request, UserId::from("@ghost:localhost"), &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
    h.server.server().verify().await;
}

#[tokio::test]
async fn unknown_room_reports_not_found() {
    let mut h = harness(json!({})).await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from("!missing:localhost"),
        UserId::from(BOB),
        None,
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
}

#[tokio::test]
async fn invalid_user_reports_error() {
    let mut h = harness(joined_rooms(&members_state())).await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from("not a user id"),
        None,
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Other("invalid user id".to_owned()),
        })
    );
}

#[tokio::test]
async fn no_client_reports_auth() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, mut rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
    let request = RequestId::next();

    search_users(request, "bo".to_owned(), 10, &ctx).await;

    let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Auth,
        })
    );
}

/// A promoted member moves up the list: the power level change re-sends the list.
#[tokio::test]
async fn members_stream_resets_on_power_level_change() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let first_sync = json!({ "next_batch": "s1", "rooms": joined_rooms(&members_state()) });
    // Carol (invited, 0) is promoted to 50: she goes ahead of Bob.
    let promoted = json!({
        "next_batch": "s2",
        "rooms": joined_rooms(&[power_levels("$power2:localhost", &[(ALICE, 100), (CAROL, 50)])]),
    });
    mount_sync_sequence(&server, vec![first_sync, promoted]).await;
    mount_members(&server, member_events()).await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client.clone()));
    let (sink, mut stream) = list_channel::<Member>(16);
    let room = RoomId::from(ROOM);
    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &ctx,
    );
    let mut list: Vec<Member> = Vec::new();
    let initial = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the member list arrives within 5s")
        .expect("the stream is open");
    initial.apply(&mut list).unwrap();
    assert_eq!(list[1].id.as_str(), BOB);

    client.sync_once(SyncSettings::default()).await.unwrap();

    tokio::time::timeout(TIMEOUT, async {
        while !list
            .iter()
            .any(|row| row.id.as_str() == CAROL && row.power_level == 50)
        {
            let diff = stream.next().await.expect("the stream is open");
            diff.apply(&mut list).unwrap();
        }
    })
    .await
    .expect("Carol is promoted within 5s");
    let ids: Vec<&str> = list.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, [ALICE, CAROL, BOB]);
}

/// Logging out (the client goes away) ends the list with an empty reset.
#[tokio::test]
async fn client_change_ends_the_list() {
    let h = harness(joined_rooms(&members_state())).await;
    mount_members(&h.server, member_events()).await;
    let room = RoomId::from(ROOM);
    let (sink, mut stream) = list_channel::<Member>(16);
    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &h.ctx,
    );
    let first = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the member list arrives within 5s");
    assert!(matches!(first, Some(ListDiff::Reset(rows)) if rows.len() == 3));

    h.ctx.set_client(None);

    let cleared = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the list ends within 5s");
    assert_eq!(cleared, Some(ListDiff::Reset(Vec::new())));
    let end = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the stream ends within 5s");
    assert_eq!(end, None);
}

/// Dropping the stream ends the producer task.
#[tokio::test]
async fn dropping_the_stream_ends_the_producer() {
    let h = harness(joined_rooms(&members_state())).await;
    mount_members(&h.server, member_events()).await;
    let (sink, mut stream) = list_channel::<Member>(16);
    let room = RoomId::from(ROOM);
    let task = tokio::spawn(produce(sink, room, h.ctx.clone()));

    let first = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the member list arrives within 5s");
    assert!(matches!(first, Some(ListDiff::Reset(_))));
    drop(stream);

    tokio::time::timeout(TIMEOUT, task)
        .await
        .expect("the producer ends within 5s")
        .expect("the producer does not panic");
}

/// A room still missing after the next sync response ends the list: empty, with NotFound.
#[tokio::test]
async fn missing_room_ends_empty_after_a_sync() {
    let mut h = harness(json!({})).await;
    let room = RoomId::from("!missing:localhost");
    let (sink, mut stream) = list_channel::<Member>(16);
    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &h.ctx,
    );
    // The producer subscribes to the sync updates before this request is answered, so
    // this sync response is the one it waits for.
    let client = h.ctx.client().expect("the harness client");
    client.sync_once(SyncSettings::default()).await.unwrap();

    let first = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the list ends within 5s");
    assert_eq!(first, Some(ListDiff::Reset(Vec::new())));
    let end = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the stream ends within 5s");
    assert_eq!(end, None);

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Rooms,
                request: None,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::NotFound,
        })
    );
}

/// An invalid room ID ends the list with an empty reset, then reports it.
#[tokio::test]
async fn invalid_room_id_ends_empty() {
    let mut h = harness(json!({})).await;
    let room = RoomId::from("not a room id");
    let (sink, mut stream) = list_channel::<Member>(16);
    subscribe(
        ListSubscription::new(ListKey::Members(room.clone()), sink),
        room,
        &h.ctx,
    );

    let first = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the list ends within 5s");
    assert_eq!(first, Some(ListDiff::Reset(Vec::new())));
    let end = tokio::time::timeout(TIMEOUT, stream.next())
        .await
        .expect("the stream ends within 5s");
    assert_eq!(end, None);

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Rooms,
                request: None,
                ..
            }
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::NotFound,
        })
    );
}

/// Like `harness`, with our own member event (joined as "Me") in the room state.
async fn harness_with_own_member() -> Harness {
    harness_with_state(members_state()).await
}

/// Like `harness_with_own_member`, with `state` as the room state before our own member event.
async fn harness_with_state(mut state: Vec<Value>) -> Harness {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client
        .user_id()
        .expect("the mock client is logged in")
        .to_string();
    state.push(member(&me, "join", Some("Me")));
    mount_sync(
        &server,
        json!({ "next_batch": "s1", "rooms": joined_rooms(&state) }),
    )
    .await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    Harness {
        server,
        ctx,
        rx,
        _dir: dir,
    }
}

#[tokio::test]
async fn invite_with_reason_sends_reason() {
    let mut h = harness(joined_rooms(&members_state())).await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
        .and(body_partial_json(
            json!({ "user_id": DAVE, "reason": "welcome" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from(DAVE),
        Some("welcome".to_owned()),
        &h.ctx,
    )
    .await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[tokio::test]
async fn set_room_nick_puts_member_event_when_joined() {
    let mut h = harness_with_own_member().await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
        ))
        .and(body_partial_json(
            json!({ "membership": "join", "displayname": "Nick" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "event_id": "$nick:localhost"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_room_nick(request, RoomId::from(ROOM), Some("Nick".to_owned()), &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

/// Without our member event in the store, the SDK cannot rewrite it: an error answers.
#[tokio::test]
async fn set_room_nick_fails_without_member_event() {
    let mut h = harness(joined_rooms(&members_state())).await;
    let request = RequestId::next();

    set_room_nick(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert!(matches!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(got),
            kind: ErrorKind::Other(_),
        }) if got == request
    ));
}

#[tokio::test]
async fn set_direct_true_marks_room_for_members() {
    let mut h = harness(joined_rooms(&members_state())).await;
    mount_members(&h.server, member_events()).await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
        ))
        .and(body_partial_json(json!({ (BOB): [ROOM] })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_direct(request, RoomId::from(ROOM), true, &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

/// A room with nobody else: `set_is_direct` would write nothing, so the room is keyed by our own id.
#[tokio::test]
async fn set_direct_true_alone_marks_room_under_own_id() {
    // The room state without its member events: our own member is the one member of the room.
    let state: Vec<Value> = members_state()
        .into_iter()
        .filter(|event| event["type"] != "m.room.member")
        .collect();
    let mut h = harness_with_state(state).await;
    let me = h
        .ctx
        .client()
        .and_then(|client| client.user_id().map(ToString::to_string))
        .expect("the mock client is logged in");
    mount_members(&h.server, vec![member(&me, "join", Some("Me"))]).await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
        ))
        .and(body_json(json!({ (me.clone()): [ROOM] })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_direct(request, RoomId::from(ROOM), true, &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[tokio::test]
async fn set_direct_unknown_room_is_not_found() {
    let mut h = harness(json!({})).await;
    let request = RequestId::next();

    set_direct(request, RoomId::from("!missing:localhost"), true, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        })
    );
}

/// Matches a request whose JSON body has no `key`, or has it as null.
struct WithoutKey(&'static str);

impl wiremock::Match for WithoutKey {
    fn matches(&self, request: &wiremock::Request) -> bool {
        serde_json::from_slice::<Value>(&request.body)
            .is_ok_and(|body| body.get(self.0).is_none_or(Value::is_null))
    }
}

/// Like `harness`, with `body` as the first sync response (account data, encryption...).
async fn harness_with_body(body: Value) -> Harness {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    mount_sync(&server, body).await;
    client.sync_once(SyncSettings::default()).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (events, rx) = broadcast::channel(64);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    ctx.set_client(Some(client));
    Harness {
        server,
        ctx,
        rx,
        _dir: dir,
    }
}

/// The state event that turns `ROOM` encrypted.
fn encryption_event() -> Value {
    json!({
        "type": "m.room.encryption",
        "event_id": "$encryption:localhost",
        "origin_server_ts": 1,
        "room_id": ROOM,
        "state_key": "",
        "sender": ALICE,
        "content": { "algorithm": "m.megolm.v1.aes-sha2" },
    })
}

/// An encrypted `ROOM` with the usual members: an invite goes through the SDK helper.
#[tokio::test]
async fn invite_with_reason_in_encrypted_room_uses_sdk_path() {
    let mut state = members_state();
    state.push(encryption_event());
    let mut h = harness_with_body(json!({
        "next_batch": "s1",
        "rooms": joined_rooms(&state),
    }))
    .await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
        .and(body_partial_json(json!({ "user_id": DAVE })))
        .and(WithoutKey("reason"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from(DAVE),
        Some("welcome".to_owned()),
        &h.ctx,
    )
    .await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

/// A blank reason is no reason: the invite request carries none.
#[tokio::test]
async fn invite_with_blank_reason_sends_no_reason() {
    let mut h = harness(joined_rooms(&members_state())).await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
        .and(body_partial_json(json!({ "user_id": DAVE })))
        .and(WithoutKey("reason"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from(DAVE),
        Some("   ".to_owned()),
        &h.ctx,
    )
    .await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[tokio::test]
async fn invite_with_reason_forbidden_carries_the_server_message() {
    let mut h = harness(joined_rooms(&members_state())).await;
    Mock::given(method("POST"))
        .and(path_regex(r"^/_matrix/client/v3/rooms/.*/invite$"))
        .and(body_partial_json(json!({ "reason": "welcome" })))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "You are not allowed to invite"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    invite(
        request,
        RoomId::from(ROOM),
        UserId::from(DAVE),
        Some("welcome".to_owned()),
        &h.ctx,
    )
    .await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Other("You are not allowed to invite".to_owned()),
        })
    );
    h.server.server().verify().await;
}

/// Blank resets our per-room name: the member event goes out with no displayname.
#[tokio::test]
async fn set_room_nick_blank_resets_to_global_name() {
    let mut h = harness_with_own_member().await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
        ))
        .and(body_partial_json(json!({ "membership": "join" })))
        .and(WithoutKey("displayname"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "event_id": "$nick:localhost"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_room_nick(request, RoomId::from(ROOM), Some("  ".to_owned()), &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[tokio::test]
async fn set_room_nick_none_resets_to_global_name() {
    let mut h = harness_with_own_member().await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/rooms/.*/state/m\.room\.member/.*$",
        ))
        .and(body_partial_json(json!({ "membership": "join" })))
        .and(WithoutKey("displayname"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "event_id": "$nick:localhost"
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_room_nick(request, RoomId::from(ROOM), None, &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

/// Unmarking the only direct room leaves the `m.direct` content empty.
#[tokio::test]
async fn set_direct_false_unmarks_room() {
    let mut h = harness_with_body(json!({
        "next_batch": "s1",
        "rooms": joined_rooms(&members_state()),
        "account_data": {
            "events": [{
                "type": "m.direct",
                "content": { (BOB): [ROOM] },
            }],
        },
    }))
    .await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/user/.*/account_data/m\.direct$",
        ))
        .and(body_json(json!({})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    set_direct(request, RoomId::from(ROOM), false, &h.ctx).await;

    let got = await_event(
        &mut h.rx,
        TIMEOUT,
        |evt| matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request),
    )
    .await;
    assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    h.server.server().verify().await;
}

#[test]
fn search_limit_defaults_and_caps() {
    assert_eq!(search_limit(0), 20);
    assert_eq!(search_limit(1), 1);
    assert_eq!(search_limit(100), 100);
    assert_eq!(search_limit(500), 100);
}

/// A limit above the maximum is sent capped.
#[tokio::test]
async fn search_sends_the_capped_limit() {
    let mut h = harness(json!({})).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/user_directory/search"))
        .and(body_partial_json(json!({ "limit": 100 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "limited": false,
            "results": []
        })))
        .expect(1)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    search_users(request, "bo".to_owned(), 500, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Rooms(RoomsEvt::UserSearchResults {
            request,
            users: Vec::new(),
        }))
    );
    h.server.server().verify().await;
}

/// A blank term answers with no results and sends no request.
#[tokio::test]
async fn blank_search_term_sends_no_request() {
    let mut h = harness(json!({})).await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/user_directory/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "limited": false,
            "results": []
        })))
        .expect(0)
        .mount(h.server.server())
        .await;
    let request = RequestId::next();

    search_users(request, "   ".to_owned(), 10, &h.ctx).await;

    let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::UserSearchResults { request: got, .. }) if *got == request)
        })
        .await;
    assert_eq!(
        got,
        Some(Event::Rooms(RoomsEvt::UserSearchResults {
            request,
            users: Vec::new(),
        }))
    );
    h.server.server().verify().await;
}
