use super::*;
use chrono::Utc;
use lattice_core::api::rooms::{PinnedEvent, RoomSuccessor};
use lattice_core::api::timeline::Emoticon;
use lattice_core::api::{Area, ErrorKind, EventId, MxcUri, RoomsCmd};

mod context_menu;
mod dates;
mod intents;
mod jumps;
mod lifecycle;
mod picker;
mod popups;
mod unread_divider;

use dates::*;
use intents::*;
use jumps::*;

/// Page size of the backwards pagination in the tests.
const PAGE: u16 = PAGE_SIZE;

fn summary(id: &str, membership: Membership) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: "Design review".to_owned(),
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

fn joined(id: &str) -> RoomSummary {
    summary(id, Membership::Joined)
}

fn invited(id: &str) -> RoomSummary {
    summary(id, Membership::Invited)
}
