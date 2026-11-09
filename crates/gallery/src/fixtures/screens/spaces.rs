//! Fixtures for the space bar and the explore page (W6, task 6.9a): joined spaces, one of them
//! with a child space, and the hierarchy of the explored space. Plain `lattice_core::api` data,
//! no network.

use lattice_core::api::RoomId;
use lattice_core::api::rooms::{Membership, SpaceChild, SpaceSummary};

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
