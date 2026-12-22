//! A public room created with an alias is found in the directory, joined, and a DM is opened
//! with its member (create room, start chat, explore rooms).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lattice_core::api::rooms::{
    CreateRoomOptions, RoomAccess, RoomListFilter, RoomListQuery, RoomSummary,
};
use lattice_core::api::{Command, Event, ListKey, RequestId, RoomId, RoomsCmd, RoomsEvt, UserId};
use tokio::time::Instant;

use crate::harness::{Device, STEP, user, wait_item};

/// Whether `event` is the error that answers `request`.
fn is_error(event: &Event, request: RequestId) -> bool {
    matches!(event, Event::Error { request: Some(r), .. } if *r == request)
}

/// Returns `event`, or panics with the error if it is one.
fn no_error(event: Event) -> Event {
    if let Event::Error { kind, .. } = &event {
        panic!("the request failed: {kind:?}");
    }
    event
}

/// Opens the DM of `device` with user `who`; returns the room and whether it existed.
async fn open_dm(device: &mut Device, who: u8) -> (RoomId, bool) {
    let request = RequestId::next();
    device.send(Command::Rooms(RoomsCmd::CreateDm {
        request,
        user: UserId::from(user(who)),
    }));
    let event = device
        .wait("the DM", |event| {
            matches!(event, Event::Rooms(RoomsEvt::DmReady { request: r, .. }) if *r == request)
                || is_error(event, request)
        })
        .await;
    let Event::Rooms(RoomsEvt::DmReady { room, existed, .. }) = no_error(event) else {
        unreachable!()
    };
    (room, existed)
}

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn public_room_found_joined_and_dm_opened() {
    let mut alice = Device::logged_in(1).await;
    let mut bob = Device::logged_in(2).await;

    // Alice creates a public room with an alias. The suffix keeps the names of each run unique.
    let tag = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis();
    let name = format!("e2e directory {tag}");
    let alias = format!("#e2edir{tag}:localhost");
    let request = RequestId::next();
    alice.send(Command::Rooms(RoomsCmd::CreateRoom {
        request,
        options: CreateRoomOptions {
            name: name.clone(),
            access: RoomAccess::Public,
            alias: Some(format!("e2edir{tag}")),
            encrypted: false,
            ..CreateRoomOptions::default()
        },
    }));
    let event = alice
        .wait("the room of Alice", |event| {
            matches!(event, Event::Rooms(RoomsEvt::RoomCreated { request: r, .. }) if *r == request)
                || is_error(event, request)
        })
        .await;
    let Event::Rooms(RoomsEvt::RoomCreated { room, .. }) = no_error(event) else {
        unreachable!()
    };

    // Bob searches the directory. The directory may lag behind the creation: each try is a new
    // request, repeated every second until the room is listed.
    let deadline = Instant::now() + STEP;
    let entry = loop {
        let request = RequestId::next();
        bob.send(Command::Rooms(RoomsCmd::SearchDirectory {
            request,
            server: None,
            term: name.clone(),
            since: None,
            limit: 20,
            room_type: None,
        }));
        let event = bob
            .wait("the directory page", |event| {
                matches!(event, Event::Rooms(RoomsEvt::DirectoryPage { request: r, .. }) if *r == request)
                    || is_error(event, request)
            })
            .await;
        let Event::Rooms(RoomsEvt::DirectoryPage { rooms, .. }) = no_error(event) else {
            unreachable!()
        };
        if let Some(entry) = rooms.into_iter().find(|entry| entry.room == room) {
            break entry;
        }
        assert!(
            Instant::now() < deadline,
            "the room {room} is not in the directory after {STEP:?}"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    assert_eq!(
        entry.alias,
        Some(alias.clone()),
        "wrong alias in the directory"
    );

    // Bob joins the room by its alias.
    let request = RequestId::next();
    bob.send(Command::Rooms(RoomsCmd::JoinRoom {
        request,
        target: alias,
        via: vec![],
    }));
    let event = bob
        .wait("the join of Bob", |event| {
            matches!(event, Event::Rooms(RoomsEvt::Joined { request: r, .. }) if *r == request)
                || is_error(event, request)
        })
        .await;
    let Event::Rooms(RoomsEvt::Joined { room: joined, .. }) = no_error(event) else {
        unreachable!()
    };
    assert_eq!(joined, room, "Bob joined another room than the one found");

    // Bob lists his invites before Alice opens the DM, so the invite shows up as it arrives.
    let mut invites = bob.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    bob.send(Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
        filter: RoomListFilter::Invites,
        ..RoomListQuery::default()
    })));

    // Alice opens a DM with Bob: a new room, which she keeps.
    let (dm, existed) = open_dm(&mut alice, 2).await;
    assert!(!existed, "the first DM of Alice already existed");
    let mut invite_items = Vec::new();
    wait_item(
        &mut invites,
        &mut invite_items,
        "the DM invite of Bob",
        |item| item.id == dm,
    )
    .await;
    // Before the join, only the invite says it is a DM (its `is_direct`): the room list's
    // flag comes from `m.direct`, which Bob has not written yet.
    // Asked as soon as the invite is listed: the core waits for Bob's own membership event,
    // which can be stored a little after the room (F44f).
    let request = RequestId::next();
    bob.send(Command::Rooms(RoomsCmd::GetInvitePreview {
        request,
        room: dm.clone(),
    }));
    let event = bob
        .wait("the preview of the DM invite", |event| {
            matches!(event, Event::Rooms(RoomsEvt::InvitePreview { request: r, .. }) if *r == request)
                || is_error(event, request)
        })
        .await;
    let Event::Rooms(RoomsEvt::InvitePreview { preview, .. }) = no_error(event) else {
        unreachable!()
    };
    assert!(preview.is_dm, "the DM invite of Bob is not flagged as a DM");

    // Opening the DM again reuses the same room, once Alice's `m.direct` came back through sync
    // (the room list flags it then); before that the server's answer is not known locally.
    let mut alice_rooms = alice.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    alice.send(Command::Rooms(RoomsCmd::SetRoomListQuery(
        RoomListQuery::default(),
    )));
    let mut alice_items = Vec::new();
    wait_item(
        &mut alice_rooms,
        &mut alice_items,
        "the DM flagged in Alice's room list",
        |item| item.id == dm && item.is_dm,
    )
    .await;
    let (again, existed) = open_dm(&mut alice, 2).await;
    assert!(
        existed,
        "the second DM of Alice did not reuse the first one"
    );
    assert_eq!(again, dm, "the second DM is another room");
}
