use super::*;
use chrono::Utc;
use core_api::rooms::{PinnedEvent, RoomSuccessor};
use core_api::timeline::Emoticon;
use core_api::{Area, ErrorKind, EventId, MxcUri, RoomsCmd};

mod context_menu;
mod dates;
mod intents;
mod jumps;
mod lifecycle;
mod picker;
mod popups;
mod position;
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

/// A message menu extension with one "Save message" entry, standing in for the app's (the host
/// tests need an extension entry in the menu, not the app's contributor).
struct TestSaveMessage;

impl crate::model::extensions::Extension<crate::model::extensions::MessageTarget>
    for TestSaveMessage
{
    fn key(&self) -> &'static str {
        "test.save-message"
    }

    fn menu_items(
        &self,
        _ctx: &ExtCtx<'_>,
        _target: &crate::model::extensions::MessageTarget,
    ) -> Vec<crate::model::extensions::MenuItem> {
        vec![crate::widgets::menu::Item::Action {
            label: "Save message".to_owned(),
            icon: None,
            on_select: Some(crate::model::extensions::ExtMessage::new(())),
            destructive: false,
        }]
    }
}

/// The extension registries with a message menu entry (see [`TestSaveMessage`]).
pub(in crate::room) fn ext_with_save_message() -> Extensions {
    let mut ext = Extensions::default();
    ext.message_menu.register(Box::new(TestSaveMessage));
    ext
}
