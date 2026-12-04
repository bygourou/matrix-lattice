//! Fixtures for the room list page (W6): plain `lattice_core::api` data, no network. Times are
//! relative to the moment the fixture is built, so the rows always show the same kind of time.

use lattice_core::api::RoomId;
use lattice_core::api::rooms::{Membership, RoomSummary, SpaceSummary};

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;

/// The rooms of the named fixture: `default` (seven rows of every kind, one with a very long
/// name and preview), `selected` (the same rows; the page selects the second one), `filtered`
/// (the same rows; the page sets the filter), `context_menu` and `leave_confirm` (the same rows;
/// the page opens the menu, or asks to leave, on the first), `long` (500 rows) and `empty` (no
/// rows). Unknown names give `default`.
pub fn rooms(fixture: &str) -> Vec<RoomSummary> {
    let now = now_ms();
    match fixture {
        "long" => (0..500).map(|index| long_room(index, now)).collect(),
        "empty" | "syncing" => Vec::new(),
        _ => default_rooms(now),
    }
}

/// The joined spaces of the "Add to space" dialog: three, the first one being the space the list
/// shows (a move leaves it).
pub fn spaces() -> Vec<SpaceSummary> {
    vec![
        space("!hq:fixture", "Lattice HQ"),
        space("!notes:fixture", "Matrix Notes"),
        space("!garden:fixture", "Garden Club"),
    ]
}

fn space(id: &str, name: &str) -> SpaceSummary {
    SpaceSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        topic: None,
        parents: Vec::new(),
        children_count: 2,
        unread_count: 0,
        highlight_count: 0,
        order: None,
        invited: false,
    }
}

fn default_rooms(now: u64) -> Vec<RoomSummary> {
    vec![
        RoomSummary {
            last_message: Some("Are you coming to the meeting?".to_owned()),
            timestamp_ms: Some(now - 5 * MINUTE_MS),
            unread_count: 2,
            highlight_count: 3,
            is_dm: true,
            is_encrypted: true,
            ..room("!alice:example.org", "Alice Martin")
        },
        RoomSummary {
            last_message: Some("Build is green again, thanks everyone".to_owned()),
            timestamp_ms: Some(now - 2 * HOUR_MS),
            unread_count: 1500,
            ..room("!team:example.org", "Team Lattice")
        },
        RoomSummary {
            last_message: Some("Invitation to the design review".to_owned()),
            timestamp_ms: Some(now - 3 * DAY_MS),
            membership: Membership::Invited,
            ..room("!review:example.org", "Design review")
        },
        RoomSummary {
            last_message: Some("Bring the cables".to_owned()),
            timestamp_ms: Some(now - 2 * DAY_MS),
            is_favourite: true,
            marked_unread: true,
            ..room("!party:example.org", "Weekend plans")
        },
        RoomSummary {
            last_message: None,
            timestamp_ms: None,
            ..room("!empty:example.org", "New room")
        },
        RoomSummary {
            last_message: Some("Released 1.4.2".to_owned()),
            timestamp_ms: Some(now - 40 * DAY_MS),
            ..room("!announce:example.org", "Announcements")
        },
        RoomSummary {
            last_message: Some(
                "A very long preview that keeps going well past the width of the row and must be \
                 clipped instead of pushing the time or the badge out of place"
                    .to_owned(),
            ),
            timestamp_ms: Some(now - 4 * DAY_MS),
            unread_count: 7,
            ..room(
                "!long:example.org",
                "A very long room name that keeps going well past the width of the row",
            )
        },
    ]
}

fn long_room(index: u64, now: u64) -> RoomSummary {
    RoomSummary {
        last_message: Some(format!("Message {index} in a long list")),
        timestamp_ms: Some(now - index * MINUTE_MS),
        unread_count: index % 4,
        ..room(
            &format!("!room{index}:example.org"),
            &format!("Room {index}"),
        )
    }
}

/// A joined room with no activity, identified by `id` and named `name`.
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

/// The current time, milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}
