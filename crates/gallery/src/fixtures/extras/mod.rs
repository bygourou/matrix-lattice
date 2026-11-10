//! Fixtures (plain `lattice_core::api` data) for the extras pages (W10).

use std::collections::BTreeSet;

use lattice_core::api::extras::HiddenRoom;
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
