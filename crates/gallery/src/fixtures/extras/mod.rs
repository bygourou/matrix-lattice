//! Fixtures (plain `lattice_core::api` data) for the extras pages (W10).

use std::collections::BTreeSet;

use lattice_core::api::extras::{HiddenRoom, PinnedRoom, RoomListSection};
use lattice_core::api::{FeatureId, RoomId};

/// No feature on: the account as it is after login.
pub fn none() -> BTreeSet<FeatureId> {
    BTreeSet::new()
}

/// Three features on: hide rooms, pinned rooms and custom themes.
pub fn some_enabled() -> BTreeSet<FeatureId> {
    [FeatureId::HideRoom, FeatureId::PinRooms, FeatureId::Themes]
        .into_iter()
        .collect()
}

/// The features on for the hidden rooms pages: the HideRoom feature, so its page is listed.
pub fn hide_room_on() -> BTreeSet<FeatureId> {
    [FeatureId::HideRoom].into_iter().collect()
}

/// The features on for the room list sections page: the RoomListSections feature, so its page
/// is listed.
pub fn room_list_sections_on() -> BTreeSet<FeatureId> {
    [FeatureId::RoomListSections].into_iter().collect()
}

/// Two room list sections hidden: People and Latest.
pub fn sections_some_hidden() -> BTreeSet<RoomListSection> {
    [RoomListSection::People, RoomListSection::Latest]
        .into_iter()
        .collect()
}

/// No hidden room.
pub fn hidden_none() -> Vec<HiddenRoom> {
    Vec::new()
}

/// Three hidden rooms, in name order.
pub fn hidden_some() -> Vec<HiddenRoom> {
    [
        ("!archive:example.org", "Archive"),
        ("!random:example.org", "Random"),
        ("!team-offsite:example.org", "Team offsite"),
    ]
    .into_iter()
    .map(|(room, name)| hidden(room, name))
    .collect()
}

/// Twenty-five hidden rooms, every fifth one with a very long name.
pub fn hidden_long() -> Vec<HiddenRoom> {
    (1..=25)
        .map(|index| {
            let room = format!("!room{index:02}:example.org");
            let name = if index % 5 == 0 {
                format!(
                    "Quarterly planning with the extended working group, external partners and \
                     the regional sales teams, session {index:02}"
                )
            } else {
                format!("Room {index:02}")
            };
            hidden(&room, &name)
        })
        .collect()
}

fn hidden(room: &str, name: &str) -> HiddenRoom {
    HiddenRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
    }
}

/// The features on for the pinned rooms pages: the PinRooms feature.
pub fn pin_rooms_on() -> BTreeSet<FeatureId> {
    [FeatureId::PinRooms].into_iter().collect()
}

/// No pinned room.
pub fn pinned_none() -> Vec<PinnedRoom> {
    Vec::new()
}

/// Three pinned rooms, in pin order: one without unread messages, one with unread messages, one
/// with mentions (its badge shows the mentions, not the unread count).
pub fn pinned_some() -> Vec<PinnedRoom> {
    vec![
        pinned("!general:example.org", "General", 0, 0),
        pinned("!design:example.org", "Design", 5, 0),
        pinned("!ops:example.org", "Ops alerts", 12, 2),
    ]
}

/// Twelve pinned rooms, "Room 01" to "Room 12"; room 07 has 1500 unread messages (badge 999+).
pub fn pinned_many() -> Vec<PinnedRoom> {
    (1..=12)
        .map(|index| {
            let room = format!("!room{index:02}:example.org");
            let name = format!("Room {index:02}");
            let unread = if index == 7 { 1500 } else { 0 };
            pinned(&room, &name, unread, 0)
        })
        .collect()
}

fn pinned(room: &str, name: &str, unread_count: u64, highlight_count: u64) -> PinnedRoom {
    PinnedRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
        avatar: None,
        unread_count,
        highlight_count,
    }
}
