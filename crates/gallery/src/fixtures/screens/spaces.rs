//! Fixtures for the space bar and the explore page (W6, task 6.9a; W11 F1b): joined spaces, one of
//! them with a child space, the hierarchy of the explored space, and the joined rooms the picker
//! offers. Plain `lattice_core::api` data, no network.

use lattice_core::api::RoomId;
use lattice_core::api::rooms::{
    Membership, Permissions, PowerDefaults, RoomSummary, SpaceChild, SpaceSummary, ThreadLevel,
    UnreadThreadRoom,
};

/// The top-level space of the fixtures, with the child space `DESIGN_ID` and the rooms of the
/// explore page.
pub const WORK_ID: &str = "!work:example.org";
/// A child space of [`WORK_ID`].
pub const DESIGN_ID: &str = "!design:example.org";
/// A second top-level space.
pub const OPEN_ID: &str = "!open:example.org";
/// A room of [`WORK_ID`], joined.
pub const GENERAL_ID: &str = "!general:example.org";
/// A room of [`WORK_ID`], not joined: the Join button shows on its row.
pub const RANDOM_ID: &str = "!random:example.org";
/// A joined room not in [`WORK_ID`], offered by the picker (`explore_add_existing`).
pub const SYNC_ID: &str = "!design-sync:example.org";
/// A joined space not in [`WORK_ID`], offered by the picker; its add is refused in
/// `explore_add_failed`.
pub const ENGINEERING_ID: &str = "!engineering:example.org";

/// The joined spaces. `with_unread` gives them unread and highlight counts (the badges).
pub fn spaces(with_unread: bool) -> Vec<SpaceSummary> {
    let (unread, highlight) = if with_unread { (4, 1) } else { (0, 0) };
    vec![
        SpaceSummary {
            id: RoomId::from(WORK_ID),
            name: "Work".to_owned(),
            avatar: None,
            topic: Some("Everything for the team".to_owned()),
            parents: Vec::new(),
            children_count: 3,
            unread_count: unread,
            highlight_count: highlight,
            order: None,
            invited: false,
        },
        SpaceSummary {
            id: RoomId::from(DESIGN_ID),
            name: "Design".to_owned(),
            avatar: None,
            topic: None,
            parents: vec![RoomId::from(WORK_ID)],
            children_count: 2,
            unread_count: if with_unread { 2 } else { 0 },
            highlight_count: 0,
            order: None,
            invited: false,
        },
        SpaceSummary {
            id: RoomId::from(OPEN_ID),
            name: "Open source".to_owned(),
            avatar: None,
            topic: None,
            parents: Vec::new(),
            children_count: 2,
            unread_count: 0,
            highlight_count: 0,
            order: None,
            invited: false,
        },
    ]
}

/// Twelve top-level spaces with long names, for the bar with many rows (`bar_long`): the names
/// must be cut or wrapped, and the list scrolls.
pub fn long_spaces() -> Vec<SpaceSummary> {
    (1..=12)
        .map(|number| {
            let id = format!("!long{number}:example.org");
            SpaceSummary {
                id: RoomId::from(id.as_str()),
                name: format!("Engineering platform and infrastructure team number {number}"),
                avatar: None,
                topic: None,
                parents: Vec::new(),
                children_count: 0,
                unread_count: if number % 3 == 0 { 7 } else { 0 },
                highlight_count: 0,
                order: None,
                invited: false,
            }
        })
        .collect()
}

/// The hierarchy of [`WORK_ID`] as the core sends it: the space itself first, then its rooms
/// and its child space.
pub fn work_children() -> Vec<SpaceChild> {
    vec![
        child(WORK_ID, "Work", None, 0, true, None, false),
        child(
            GENERAL_ID,
            "General",
            Some("Company-wide announcements"),
            42,
            false,
            Some(Membership::Joined),
            false,
        ),
        child(
            RANDOM_ID,
            "Random",
            Some("Anything goes"),
            18,
            false,
            None,
            true,
        ),
        child(DESIGN_ID, "Design", None, 0, true, None, false),
    ]
}

/// The power levels of [`WORK_ID`], with our own level `own_level`: the state default (50) is the
/// level that sends the `m.space.child` events, so a level below it cannot add or remove rooms.
pub fn permissions(own_level: i64) -> Permissions {
    Permissions {
        room: RoomId::from(WORK_ID),
        defaults: PowerDefaults {
            users_default: 0,
            events_default: 0,
            state_default: 50,
            ban: 50,
            kick: 50,
            invite: 0,
            redact: 50,
        },
        events: Vec::new(),
        users: Vec::new(),
        own_level,
    }
}

/// The joined rooms the picker of [`WORK_ID`] offers, in no particular order: the explored space
/// and the rooms already in it (`GENERAL_ID`) are left out by the state, not by the fixture.
pub fn rooms() -> Vec<RoomSummary> {
    vec![
        room(WORK_ID, "Work", true),
        room(GENERAL_ID, "General", false),
        room(SYNC_ID, "Design sync", false),
        room(ENGINEERING_ID, "Engineering", true),
        room("!announcements:example.org", "Announcements", false),
        room("!lunch:example.org", "Lunch club", false),
    ]
}

/// A joined room or space named `name`, for the picker.
fn room(id: &str, name: &str, is_space: bool) -> RoomSummary {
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
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space,
        member_count: 2,
        membership: Membership::Joined,
        topic: None,
    }
}

/// A child of the hierarchy, named `name`.
fn child(
    id: &str,
    name: &str,
    topic: Option<&str>,
    members: u64,
    is_space: bool,
    membership: Option<Membership>,
    suggested: bool,
) -> SpaceChild {
    SpaceChild {
        room: RoomId::from(id),
        name: Some(name.to_owned()),
        topic: topic.map(str::to_owned),
        alias: None,
        avatar: None,
        is_space,
        member_count: members,
        membership,
        suggested,
        children_count: 0,
    }
}

/// The rooms with unread threads of the threads centre (W16.3), in the core's order: a highlight
/// (`highlight`) makes the strongest one a mention, else it is a notification, then activity.
pub fn unread_threads(highlight: bool) -> Vec<UnreadThreadRoom> {
    let top = if highlight {
        ThreadLevel::Highlight
    } else {
        ThreadLevel::Notification
    };
    vec![
        UnreadThreadRoom {
            room: RoomId::from(SYNC_ID),
            name: "Design sync".to_owned(),
            avatar: None,
            level: top,
            unread_threads: 2,
        },
        UnreadThreadRoom {
            room: RoomId::from(GENERAL_ID),
            name: "General".to_owned(),
            avatar: None,
            level: ThreadLevel::Activity,
            unread_threads: 1,
        },
    ]
}
