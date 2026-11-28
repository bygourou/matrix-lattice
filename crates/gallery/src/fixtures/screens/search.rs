//! Fixtures for the message search page (W11, task F16): plain `lattice_core::api` data, no
//! network. The open room is the team room; the joined rooms are the ones the all rooms scope
//! groups its hits by. Three messages mention lunch, two in the team room and one in the design
//! room.

use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::search::{HitSource, SearchHit, SearchLine};
use lattice_core::api::{EventId, RoomId, UserId};

/// The open room, the anchor of the room scope.
pub const TEAM: &str = "!team:example.org";
/// The other joined room, with a hit of its own in the all rooms scope.
pub const DESIGN: &str = "!design:example.org";

/// The open room's ID.
pub fn team() -> RoomId {
    RoomId::from(TEAM)
}

/// The joined rooms, in the order of the room list.
pub fn rooms() -> Vec<RoomSummary> {
    vec![
        room(TEAM, "Team Lattice"),
        room(DESIGN, "Design review"),
        room("!weekend:example.org", "Weekend plans"),
    ]
}

/// Every message the local index knows, in display order: the search filters them by scope and
/// by query.
pub fn messages() -> Vec<SearchHit> {
    vec![
        SearchHit {
            room: RoomId::from(TEAM),
            event: EventId::from("$lunch:example.org"),
            sender: UserId::from("@alina:example.org"),
            ts_ms: 1_767_960_000_000,
            body: "Lunch at the usual place?".to_owned(),
            sender_name: None,
            score: None,
            source: HitSource::Local,
            before: vec![line("@bob:example.org", "Anyone hungry?")],
            after: vec![line("@bob:example.org", "Noon works for me.")],
        },
        SearchHit {
            room: RoomId::from(TEAM),
            event: EventId::from("$moved:example.org"),
            sender: UserId::from("@bob:example.org"),
            ts_ms: 1_767_963_600_000,
            body: "Lunch moved to 13:00".to_owned(),
            sender_name: None,
            score: None,
            source: HitSource::Local,
            before: Vec::new(),
            after: Vec::new(),
        },
        SearchHit {
            room: RoomId::from(DESIGN),
            event: EventId::from("$review:example.org"),
            sender: UserId::from("@carol:example.org"),
            ts_ms: 1_767_967_200_000,
            body: "Lunch break before the design review".to_owned(),
            sender_name: None,
            score: None,
            source: HitSource::Local,
            before: Vec::new(),
            after: Vec::new(),
        },
    ]
}

/// A context line: a message around a hit.
fn line(sender: &str, body: &str) -> SearchLine {
    SearchLine {
        sender: UserId::from(sender),
        sender_name: None,
        body: body.to_owned(),
    }
}

/// A joined room with the given ID and name, and nothing else set.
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
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}
