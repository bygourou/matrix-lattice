//! An encrypted message from one user reaches another user's device, decrypted.

use lattice_core::api::rooms::{CreateRoomOptions, RoomListFilter, RoomListQuery, RoomSummary};
use lattice_core::api::timeline::{
    MembershipKind, TextFormat, TextKind, TimelineContent, TimelineEvt, TimelineItem,
    TimelineItemKind,
};
use lattice_core::api::{
    Command, Event, ListKey, RequestId, RoomsCmd, RoomsEvt, TimelineCmd, UserId,
};

use crate::harness::{Device, user, wait_item};

const BODY: &str = "hello from user 2, through the encrypted room";

/// Whether `item` is user `who` joining the room. An invited user joins as
/// `InvitationAccepted`, not `Joined`.
fn joined(item: &TimelineItem, who: &str) -> bool {
    matches!(&item.kind, TimelineItemKind::Event(event)
        if matches!(&event.content, TimelineContent::Membership(m)
            if matches!(m.change, MembershipKind::Joined | MembershipKind::InvitationAccepted)
                && m.user.as_str() == who))
}

/// Whether `item` is a decrypted text message `BODY` sent by user `who`.
fn message_from(item: &TimelineItem, who: &str) -> bool {
    matches!(&item.kind, TimelineItemKind::Event(event)
        if event.sender.as_str() == who
            && matches!(&event.content, TimelineContent::Message(m) if m.body == BODY))
}

#[tokio::test]
#[ignore = "needs the testing/ stack: run tools/e2e"]
async fn encrypted_message_reaches_the_other_user() {
    let mut alice = Device::logged_in(2).await;
    let mut bob = Device::logged_in(3).await;

    // Bob lists his invites, then Alice creates an encrypted room and invites him.
    let mut invites = bob.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    bob.send(Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
        filter: RoomListFilter::Invites,
        ..RoomListQuery::default()
    })));

    let request = RequestId::next();
    alice.send(Command::Rooms(RoomsCmd::CreateRoom {
        request,
        options: CreateRoomOptions {
            name: "e2e messaging".to_owned(),
            encrypted: true,
            invite: vec![UserId::from(user(3))],
            ..CreateRoomOptions::default()
        },
    }));
    let Event::Rooms(RoomsEvt::RoomCreated { room, .. }) = alice
        .wait("the room of Alice", |event| {
            matches!(event, Event::Rooms(RoomsEvt::RoomCreated { request: r, .. }) if *r == request)
        })
        .await
    else {
        unreachable!()
    };

    // Bob accepts the invite once it shows in his room list.
    let mut invite_items = Vec::new();
    wait_item(
        &mut invites,
        &mut invite_items,
        "the invite of Bob",
        |item| item.id == room,
    )
    .await;
    let request = RequestId::next();
    bob.send(Command::Rooms(RoomsCmd::AcceptInvite {
        request,
        room: room.clone(),
    }));
    bob.wait(
        "the join of Bob",
        |event| matches!(event, Event::Rooms(RoomsEvt::ActionDone { request: r }) if *r == request),
    )
    .await;

    // Alice sends only once Bob has joined, so the room key goes to Bob's device.
    let mut alice_timeline = alice
        .core
        .subscribe_list::<TimelineItem>(ListKey::Timeline(room.clone()));
    let mut alice_items = Vec::new();
    wait_item(
        &mut alice_timeline,
        &mut alice_items,
        "the join of Bob",
        |item| joined(item, &user(3)),
    )
    .await;

    let request = RequestId::next();
    alice.send(Command::Timeline(TimelineCmd::SendText {
        request,
        room: room.clone(),
        body: BODY.to_owned(),
        format: TextFormat::Plain,
        kind: TextKind::Text,
        emoticons: Vec::new(),
        mentions_room: false,
    }));
    alice
        .wait("the queued message", |event| {
            matches!(event, Event::Timeline(TimelineEvt::Queued { request: r, .. }) if *r == request)
        })
        .await;

    // Bob sees the message decrypted. A placeholder (unable to decrypt) may come first: the
    // wait goes on until the replacement arrives.
    let mut bob_timeline = bob
        .core
        .subscribe_list::<TimelineItem>(ListKey::Timeline(room.clone()));
    let mut bob_items = Vec::new();
    wait_item(
        &mut bob_timeline,
        &mut bob_items,
        "the decrypted message on Bob's device",
        |item| message_from(item, &user(2)),
    )
    .await;

    // And the push rules made it a desktop notification, with the decrypted body.
    bob.wait("the notification of the message", |event| {
        matches!(
            event,
            Event::Rooms(RoomsEvt::Notification(item)) if item.room == room && item.body == BODY
        )
    })
    .await;
}
