//! Fixtures for the right panel (W6, task 6.7a): plain `lattice_core::api` data, no network.

use lattice_core::api::rooms::{Member, MemberState, Membership, PinnedEvent, RoomSummary};
use lattice_core::api::{EventId, RoomId, UserId};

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
