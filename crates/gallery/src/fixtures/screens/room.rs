//! Fixtures for the room view page (W6, task 6.4a): plain `lattice_core::api` data, no network.

use lattice_core::api::rooms::{InvitePreview, Inviter, Membership, RoomSuccessor, RoomSummary};
use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, StateChange, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind, VirtualItem,
};
use lattice_core::api::{EventId, RoomId, UserId};

/// ID of the joined room of the fixtures.
pub const ROOM_ID: &str = "!design:lattice.test";
/// Name of the joined room.
pub const ROOM_NAME: &str = "Design review";
/// ID of the invited room.
pub const INVITE_ID: &str = "!team:lattice.test";
/// ID of the room that replaced the joined room in the `replaced` fixture.
pub const SUCCESSOR_ID: &str = "!design-v11:lattice.test";
/// The event the `focused` fixture jumps to: a message of [`timeline`], near its start, so
/// that the jump scrolls up from the live end.
pub const JUMP_EVENT: &str = "$3";

/// Messages of the timeline: sender ID, sender name, body.
const MESSAGES: &[(&str, &str, &str)] = &[
    (
        "@alice:lattice.test",
        "Alice",
        "Morning! The settings mockups are in the drive.",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "Thanks, I'll look at them after the standup.",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "Great. I changed the spacing of the sidebar too.",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "Does the room list still fit on a small window?",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "It does down to 900 px. Below that the avatars shrink.",
    ),
    (
        "@em:lattice.test",
        "Em",
        "Shrinking the avatars is fine by me.",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "Good. What about the dark theme?",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "Same tokens, so it follows the palette.",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "Nice. I'll check the contrast of the badges.",
    ),
    (
        "@em:lattice.test",
        "Em",
        "Please check the muted text too, it was low last time.",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "Will do. Anything else for the review?",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "The encryption shield on the header, is it clear enough?",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "We can add a tooltip if people ask.",
    ),
    ("@em:lattice.test", "Em", "Let's keep it as it is for now."),
    (
        "@bob:lattice.test",
        "Bob",
        "Agreed. Next item: the call buttons.",
    ),
    (
        "@alice:lattice.test",
        "Alice",
        "They stay disabled until the calls land.",
    ),
    (
        "@bob:lattice.test",
        "Bob",
        "Then a tooltip explains why. Fine.",
    ),
    ("@alice:lattice.test", "Alice", "Let me post the spec link."),
    (
        "@alice:lattice.test",
        "Alice",
        "https://lattice.test/spec/room-view",
    ),
    ("@bob:lattice.test", "Bob", "Got it, reading now."),
    (
        "@em:lattice.test",
        "Em",
        "I'll review the invite screen tomorrow.",
    ),
    ("@alice:lattice.test", "Alice", "Perfect, thanks everyone."),
    ("@bob:lattice.test", "Bob", "See you at the demo."),
    ("@em:lattice.test", "Em", "Bye for now."),
];

/// Messages after the read marker.
const UNREAD: usize = 4;

/// Users typing in the joined room.
const TYPING: &[(&str, &str)] = &[
    ("@alice:lattice.test", "Alice"),
    ("@bob:lattice.test", "Bob"),
];

/// Name of the room of the `long` fixture: far longer than the header.
const LONG_ROOM_NAME: &str = "Quarterly planning for the Lattice design, product and engineering teams across every time zone";

/// Users typing in the `long` fixture.
const MANY_TYPING: &[&str] = &[
    "@carol:lattice.test",
    "@dan:lattice.test",
    "@erin:lattice.test",
    "@frank:lattice.test",
    "@grace:lattice.test",
    "@heidi:lattice.test",
];

/// The joined, encrypted room, with a topic under its name in the header.
pub fn joined_room() -> RoomSummary {
    RoomSummary {
        topic: Some("Weekly sync of the Lattice team, notes in the pinned messages".to_owned()),
        ..room(ROOM_ID, ROOM_NAME, Membership::Joined)
    }
}

/// The room that replaced the joined room: the successor of the `replaced` fixture.
pub fn successor() -> RoomSuccessor {
    RoomSuccessor {
        room: RoomId::from(SUCCESSOR_ID),
        reason: Some("Moving the room to version 11".to_owned()),
    }
}

/// The tombstone an admin posted when the joined room was replaced: the last row of the
/// timeline of the `replaced` fixture.
pub fn tombstone() -> TimelineItem {
    let mut item = message(MESSAGES.len(), "@alice:lattice.test", "Alice", "");
    if let TimelineItemKind::Event(event) = &mut item.kind {
        event.content = TimelineContent::State(StateChange::Tombstone {
            body: "This room has been replaced by an upgrade.".to_owned(),
        });
    }
    item
}

/// The room we are invited to.
pub fn invited_room() -> RoomSummary {
    room(INVITE_ID, "Team Lattice", Membership::Invited)
}

/// The joined room with a very long name, for the `long` fixture.
pub fn long_room() -> RoomSummary {
    room(ROOM_ID, LONG_ROOM_NAME, Membership::Joined)
}

/// A room we left.
pub fn left_room() -> RoomSummary {
    room("!old:lattice.test", "Old project", Membership::Left)
}

/// The joined room with unread messages, whose read marker is not loaded (see
/// [`timeline_without_marker`]).
pub fn unread_room() -> RoomSummary {
    RoomSummary {
        unread_count: UNREAD as u64,
        ..joined_room()
    }
}

/// [`timeline`] without its read marker: the marker is older than the loaded rows.
pub fn timeline_without_marker() -> Vec<TimelineItem> {
    timeline()
        .into_iter()
        .filter(|item| {
            !matches!(
                item.kind,
                TimelineItemKind::Virtual(VirtualItem::ReadMarker)
            )
        })
        .collect()
}

/// The timeline of the joined room: a day divider, the messages, and the read marker
/// before the last few of them.
pub fn timeline() -> Vec<TimelineItem> {
    let mut items = vec![TimelineItem {
        id: TimelineItemId("day".to_owned()),
        kind: TimelineItemKind::Virtual(VirtualItem::DayDivider {
            timestamp_ms: TIMESTAMP_MS,
        }),
    }];
    for (index, (sender, name, body)) in MESSAGES.iter().enumerate() {
        if index + UNREAD == MESSAGES.len() {
            items.push(TimelineItem {
                id: TimelineItemId("read-marker".to_owned()),
                kind: TimelineItemKind::Virtual(VirtualItem::ReadMarker),
            });
        }
        items.push(message(index, sender, name, body));
    }
    items
}

/// The last `count` rows of [`timeline`]: short enough for the typing line to show in the dump.
pub fn timeline_tail(count: usize) -> Vec<TimelineItem> {
    let items = timeline();
    let skip = items.len().saturating_sub(count);
    items.into_iter().skip(skip).collect()
}

/// The users typing in the joined room.
pub fn typing_users() -> Vec<UserId> {
    TYPING.iter().map(|(user, _)| UserId::from(*user)).collect()
}

/// The users typing in the `long` fixture: more than the typing line names.
pub fn many_typers() -> Vec<UserId> {
    MANY_TYPING.iter().map(|user| UserId::from(*user)).collect()
}

/// The preview of the invite to [`INVITE_ID`].
pub fn invite_preview() -> InvitePreview {
    InvitePreview {
        room: RoomId::from(INVITE_ID),
        name: "Team Lattice".to_owned(),
        topic: Some("Weekly sync of the Lattice team".to_owned()),
        avatar: None,
        alias: None,
        is_dm: false,
        member_count: Some(8),
        inviter: Some(Inviter {
            id: UserId::from("@alice:lattice.test"),
            display_name: Some("Alice".to_owned()),
            avatar: None,
        }),
    }
}

/// Timestamp of every event of the fixtures, in milliseconds.
const TIMESTAMP_MS: u64 = 1_800_000_000_000;

fn room(id: &str, name: &str, membership: Membership) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership,
    }
}

fn message(index: usize, sender: &str, name: &str, body: &str) -> TimelineItem {
    let own = sender == "@em:lattice.test";
    TimelineItem {
        id: TimelineItemId(format!("message-{index}")),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(format!("${index}"))),
            sender: UserId::from(sender),
            sender_name: Some(name.to_owned()),
            sender_avatar: None,
            timestamp_ms: TIMESTAMP_MS,
            is_own: own,
            content: TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: None,
            thread_summary: None,
            shield: None,
            can_edit: own,
            can_reply: true,
            redaction_pending: false,
            redaction: None,
        })),
    }
}
