//! Fixtures for the right panel (W6, task 6.7a): plain `lattice_core::api` data, no network.

use lattice_core::api::media::MediaRef;
use lattice_core::api::rooms::{
    Member, MemberState, Membership, NotificationEntry, PinnedEvent, RoomSummary,
};
use lattice_core::api::timeline::{FileInfo, ImageInfo, MessageKind, RoomFile, ThreadRoot};
use lattice_core::api::{EventId, MxcUri, RoomId, UserId};

/// ID of the room of the fixtures.
pub const ROOM_ID: &str = "!design:lattice.test";
/// Name of the room of the fixtures.
pub const ROOM_NAME: &str = "Design review";
/// Name of the room of the `long` fixture.
pub const LONG_ROOM_NAME: &str =
    "Weekly sync of the Lattice design, product and accessibility team across all time zones";
/// Topic of the room.
pub const TOPIC: &str = "Weekly sync of the Lattice team, notes in the pinned messages";

/// Alice, an admin.
pub const ALICE: &str = "@alice:lattice.test";
/// Bob, a moderator. The own user of the moderator fixtures.
pub const BOB: &str = "@bob:lattice.test";
/// Carol, a member without a display name.
pub const CAROL: &str = "@carol:lattice.test";
/// Dave, invited and not joined yet.
pub const DAVE: &str = "@dave:lattice.test";
/// Erin, banned: not in the people list.
pub const ERIN: &str = "@erin:lattice.test";
/// Frank, who sent a pinned message and is not in the room any more.
pub const FRANK: &str = "@frank:lattice.test";

/// The ID of the room of the fixtures.
pub fn room_id() -> RoomId {
    RoomId::from(ROOM_ID)
}

/// The joined, encrypted room with a topic.
pub fn room() -> RoomSummary {
    summary(ROOM_ID, ROOM_NAME, Membership::Joined)
}

/// The joined room with a very long name, for the `long` fixture.
pub fn long_room() -> RoomSummary {
    summary(ROOM_ID, LONG_ROOM_NAME, Membership::Joined)
}

/// The members of the room: four in the people list (joined then invited) and one banned.
pub fn members() -> Vec<Member> {
    vec![
        member(ALICE, Some("Alice"), 100, MemberState::Joined),
        member(BOB, Some("Bob"), 50, MemberState::Joined),
        member(CAROL, None, 0, MemberState::Joined),
        member(DAVE, Some("Dave"), 0, MemberState::Invited),
        member(ERIN, Some("Erin"), 0, MemberState::Banned),
    ]
}

/// The pinned messages of the room, in pin order: Alice's with a text, Carol's whose text is
/// not available, and Frank's with a text and a time.
pub fn pinned_events() -> Vec<PinnedEvent> {
    vec![
        PinnedEvent {
            event: EventId::from("$alice-pin:lattice.test"),
            sender: UserId::from(ALICE),
            body: Some("Sprint goals: finish the right panel by Friday".to_owned()),
            timestamp_ms: None,
        },
        PinnedEvent {
            event: EventId::from("$carol-pin:lattice.test"),
            sender: UserId::from(CAROL),
            body: None,
            timestamp_ms: None,
        },
        PinnedEvent {
            event: EventId::from("$frank-pin:lattice.test"),
            sender: UserId::from(FRANK),
            body: Some("Meeting notes, week 42".to_owned()),
            timestamp_ms: Some(1_700_000_000_000),
        },
    ]
}

/// The threads of the room, newest first: one with replies and unread ones (its row has the
/// unread dot), one with a reply count of one, and one whose root text is not available.
pub fn threads() -> Vec<ThreadRoot> {
    let mut threads = vec![
        thread_root(
            "$thread-1",
            ALICE,
            Some("Should we move the sprint review?"),
            Some(3),
        ),
        thread_root("$thread-2", CAROL, None, None),
        thread_root(
            "$thread-3",
            BOB,
            Some("Draft of the new tiles, feedback welcome"),
            Some(1),
        ),
    ];
    if let Some(first) = threads.first_mut() {
        first.unread = true;
        first.latest_event = Some(EventId::from("$thread-1-reply"));
    }
    threads
}

/// The threads the user took part in, for the `threads_mine` fixture: two of them.
pub fn threads_mine() -> Vec<ThreadRoot> {
    vec![
        thread_root("$mine-1", BOB, Some("Ship the tiles on Friday?"), Some(2)),
        thread_root(
            "$mine-2",
            ALICE,
            Some("Notes from the design review"),
            Some(1),
        ),
    ]
}

/// A longer list of threads, for the `threads_long` fixture: more rows than the panel shows at
/// once, and a next page.
pub fn threads_long() -> Vec<ThreadRoot> {
    (1..=12)
        .map(|index| {
            let event = format!("$long-thread-{index}");
            let sender = if index % 2 == 0 { BOB } else { ALICE };
            let body = format!("Thread number {index} about the design review");
            thread_root(&event, sender, Some(body.as_str()), Some(index))
        })
        .collect()
}

/// The files of the room, newest first: a PDF with a size, a picture without one, and a file
/// without a size.
pub fn files() -> Vec<RoomFile> {
    vec![
        room_file(
            "$file-1",
            ALICE,
            "agenda.pdf",
            MessageKind::File(FileInfo {
                source: media("agenda.pdf"),
                filename: Some("agenda.pdf".to_owned()),
                size: Some(2_400_000),
                mimetype: Some("application/pdf".to_owned()),
            }),
        ),
        room_file(
            "$file-2",
            BOB,
            "tiles.png",
            MessageKind::Image(ImageInfo {
                source: media("tiles.png"),
                thumbnail: None,
                width: Some(800),
                height: Some(600),
                blurhash: None,
                mimetype: Some("image/png".to_owned()),
            }),
        ),
        room_file(
            "$file-3",
            CAROL,
            "notes.txt",
            MessageKind::File(FileInfo {
                source: media("notes.txt"),
                filename: None,
                size: None,
                mimetype: None,
            }),
        ),
    ]
}

/// A longer list of files, for the `files_long` fixture: more rows than the panel shows at once,
/// and a next page.
pub fn files_long() -> Vec<RoomFile> {
    (1..=12)
        .map(|index| {
            let name = format!("document-{index}.pdf");
            let event = format!("$long-file-{index}");
            room_file(
                &event,
                ALICE,
                &name,
                MessageKind::File(FileInfo {
                    source: media(&name),
                    filename: Some(name.clone()),
                    size: Some(2_400_000),
                    mimetype: Some("application/pdf".to_owned()),
                }),
            )
        })
        .collect()
}

/// ID of the second room of the notifications fixtures.
pub const TEAM_ROOM_ID: &str = "!team:lattice.test";
/// Name of the second room of the notifications fixtures.
pub const TEAM_ROOM_NAME: &str = "Lattice team";

/// The notifications of the fixtures, newest first: a read one from Bob, a highlight from Alice
/// in the other room, an unread one with a long body, and a read one from Alice.
pub fn notifications() -> Vec<NotificationEntry> {
    let long_body = "Here is the long agenda for the design review, with every topic we want to \
        cover before the release and the questions we still have for the accessibility team";
    vec![
        NotificationEntry {
            read: true,
            ..notification("$notif-1", BOB, "Bob", "Can we move the review to Friday?")
        },
        NotificationEntry {
            room: RoomId::from(TEAM_ROOM_ID),
            room_name: TEAM_ROOM_NAME.to_owned(),
            is_highlight: true,
            ..notification(
                "$notif-2",
                ALICE,
                "Alice",
                "Bob, the tiles are ready for review",
            )
        },
        notification("$notif-3", CAROL, CAROL, long_body),
        NotificationEntry {
            read: true,
            ..notification("$notif-4", ALICE, "Alice", "Short")
        },
    ]
}

/// The notifications with the "Mentions" filter on: what the core answers, the highlights only.
pub fn notifications_mentions() -> Vec<NotificationEntry> {
    notifications()
        .into_iter()
        .filter(|entry| entry.is_highlight)
        .collect()
}

/// A longer list of notifications, for the `notifications_long` fixture: more rows than the panel
/// shows at once, and a next page.
pub fn notifications_long() -> Vec<NotificationEntry> {
    (1..=12)
        .map(|index| {
            let event = format!("$long-notif-{index}");
            let body = format!("Notification number {index} in the design review");
            notification(&event, ALICE, "Alice", &body)
        })
        .collect()
}

/// A notification from a room the client does not know (no name to show): the room name and the
/// sender name are the raw IDs, which are long and have no break.
pub fn notifications_unknown_room() -> Vec<NotificationEntry> {
    let room =
        "!unknown-room-with-a-very-long-identifier-that-has-no-break:federation.lattice.test";
    let sender = "@unknown-sender-with-a-very-long-identifier:federation.lattice.test";
    vec![NotificationEntry {
        room: RoomId::from(room),
        room_name: room.to_owned(),
        sender_name: sender.to_owned(),
        ..notification(
            "$notif-unknown",
            sender,
            sender,
            "Hello from a room we have never joined",
        )
    }]
}

/// A notification of the fixtures, in the room of the fixtures and unread.
fn notification(event: &str, sender: &str, sender_name: &str, body: &str) -> NotificationEntry {
    NotificationEntry {
        room: room_id(),
        room_name: ROOM_NAME.to_owned(),
        event: EventId::from(event),
        sender: UserId::from(sender),
        sender_name: sender_name.to_owned(),
        body: body.to_owned(),
        ts: 1_700_000_000_000,
        is_highlight: false,
        read: false,
    }
}

/// A thread root of the fixtures, sent at the same time for all of them.
fn thread_root(event: &str, sender: &str, body: Option<&str>, replies: Option<u32>) -> ThreadRoot {
    ThreadRoot {
        event: EventId::from(event),
        sender: UserId::from(sender),
        body: body.map(str::to_owned),
        redacted: false,
        timestamp_ms: Some(1_700_000_000_000),
        replies,
        latest_sender: replies.map(|_| UserId::from(BOB)),
        latest_body: replies.map(|_| "Latest reply".to_owned()),
        latest_event: None,
        latest_timestamp_ms: None,
        unread: false,
    }
}

/// A file message of the fixtures.
fn room_file(event: &str, sender: &str, body: &str, kind: MessageKind) -> RoomFile {
    RoomFile {
        event: EventId::from(event),
        sender: UserId::from(sender),
        timestamp_ms: Some(1_700_000_000_000),
        body: body.to_owned(),
        kind,
    }
}

/// The media of a file of the fixtures.
fn media(name: &str) -> MediaRef {
    let uri = format!("mxc://example.org/{name}");
    MediaRef {
        uri: MxcUri::from(uri.as_str()),
        source_json: "{}".to_owned(),
    }
}

/// A user ID of the fixtures.
pub fn user(id: &str) -> UserId {
    UserId::from(id)
}

/// The room summary of the fixtures.
fn summary(id: &str, name: &str, membership: Membership) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership,
        topic: Some(TOPIC.to_owned()),
    }
}

/// A member of the fixtures.
fn member(id: &str, name: Option<&str>, power_level: i64, state: MemberState) -> Member {
    Member {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: None,
        power_level,
        state,
    }
}
