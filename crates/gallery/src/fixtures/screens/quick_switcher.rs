//! Fixtures for the quick switcher page (W6, task 6.3b): plain `core_api` data, no
//! network. The room list is what the switcher searches; the people and the public rooms are
//! what the fake core answers to the searches, filtered by the term as a server does.

use core_api::rooms::{DirectoryRoom, Membership, RoomSummary, UserHit};
use core_api::{RoomId, UserId};

/// The local room list: three rooms, a direct message, an invite and a space (which the
/// switcher leaves out). "Design review" is also a public room, so it is not listed twice.
pub fn rooms() -> Vec<RoomSummary> {
    vec![
        RoomSummary {
            is_dm: true,
            ..room("!alice:example.org", "Alice Martin")
        },
        RoomSummary {
            unread_count: 1500,
            ..room("!team:example.org", "Team Lattice")
        },
        RoomSummary {
            membership: Membership::Invited,
            ..room("!review:example.org", "Design review")
        },
        RoomSummary {
            is_favourite: true,
            ..room("!weekend:example.org", "Weekend plans")
        },
        RoomSummary {
            is_space: true,
            ..room("!space:example.org", "Design space")
        },
    ]
}

/// The people whose display name or ID contains `term` (case-insensitive).
pub fn users(term: &str) -> Vec<UserHit> {
    let term = term.to_lowercase();
    all_users()
        .into_iter()
        .filter(|user| {
            user.display_name
                .as_deref()
                .unwrap_or_default()
                .to_lowercase()
                .contains(&term)
                || user.id.as_str().to_lowercase().contains(&term)
        })
        .collect()
}

/// The public rooms whose name, alias or ID contains `term` (case-insensitive).
pub fn public_rooms(term: &str) -> Vec<DirectoryRoom> {
    let term = term.to_lowercase();
    all_public_rooms()
        .into_iter()
        .filter(|room| {
            room.name
                .as_deref()
                .unwrap_or_default()
                .to_lowercase()
                .contains(&term)
                || room
                    .alias
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&term)
                || room.room.as_str().to_lowercase().contains(&term)
        })
        .collect()
}

/// Every person the fake core knows.
fn all_users() -> Vec<UserHit> {
    vec![
        UserHit {
            id: UserId::from("@alina:example.org"),
            display_name: Some("Alina Roux".to_owned()),
            avatar: None,
        },
        UserHit {
            id: UserId::from("@alan:example.org"),
            display_name: None,
            avatar: None,
        },
        UserHit {
            id: UserId::from("@bob:example.org"),
            display_name: Some("Bob Hart".to_owned()),
            avatar: None,
        },
    ]
}

/// The rooms of the long-names fixture: more rooms than the switcher shows, with names too
/// long for one line. Numbered, so the cut-off is visible.
pub fn long_rooms() -> Vec<RoomSummary> {
    (1..=10)
        .map(|i| {
            room(
                &format!("!long{i:02}:example.org"),
                &format!(
                    "Lattice release planning and cross-team working group notes, part {i:02}"
                ),
            )
        })
        .collect()
}

/// Every public room the fake core knows: one named by its alias only, one the local list
/// already has, one that is the space of the room list (never suggested), and one with a name
/// and an alias.
fn all_public_rooms() -> Vec<DirectoryRoom> {
    vec![
        DirectoryRoom {
            room: RoomId::from("!space:example.org"),
            name: Some("Design space".to_owned()),
            topic: None,
            alias: Some("#design-space:example.org".to_owned()),
            avatar: None,
            member_count: 5,
            guest_can_join: false,
            world_readable: true,
            room_type: Some("m.space".to_owned()),
        },
        DirectoryRoom {
            room: RoomId::from("!lattice:example.org"),
            name: None,
            topic: None,
            alias: Some("#lattice-alumni:example.org".to_owned()),
            avatar: None,
            member_count: 42,
            guest_can_join: false,
            world_readable: true,
            room_type: None,
        },
        DirectoryRoom {
            room: RoomId::from("!review:example.org"),
            name: Some("Design review".to_owned()),
            topic: Some("Weekly design review".to_owned()),
            alias: Some("#design:example.org".to_owned()),
            avatar: None,
            member_count: 9,
            guest_can_join: false,
            world_readable: true,
            room_type: None,
        },
        DirectoryRoom {
            room: RoomId::from("!alps:example.org"),
            name: Some("Alpine club".to_owned()),
            topic: None,
            alias: Some("#alpine:example.org".to_owned()),
            avatar: None,
            member_count: 120,
            guest_can_join: true,
            world_readable: true,
            room_type: None,
        },
    ]
}

/// A room with the given ID and name, joined, with nothing else set.
fn room(id: &str, name: &str) -> RoomSummary {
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
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}

/// The rooms shown in the "Recently viewed" row of the empty-query fixture, newest first.
pub fn recently_viewed() -> Vec<RoomSummary> {
    vec![
        RoomSummary {
            is_dm: true,
            ..room("!alice:example.org", "Alice Martin")
        },
        RoomSummary {
            is_favourite: true,
            ..room("!weekend:example.org", "Weekend plans")
        },
        RoomSummary {
            ..room("!book:example.org", "Book club")
        },
        RoomSummary {
            ..room(
                "!long-recent:example.org",
                "A very long recently viewed room name that must be cut",
            )
        },
    ]
}

/// The rooms shown in the "Recent searches" list of the empty-query fixture, newest first.
pub fn recent_searches() -> Vec<RoomSummary> {
    vec![
        RoomSummary {
            is_dm: true,
            ..room("!alice:example.org", "Alice Martin")
        },
        RoomSummary {
            unread_count: 1500,
            ..room("!team:example.org", "Team Lattice")
        },
    ]
}
