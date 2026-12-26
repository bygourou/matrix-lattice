//! The Room folders & labels mod: its entry in the room menu. The room list draws the folders
//! itself (`room_list/folders.rs`).

use core_api::FeatureId;

use super::super::{ExtCtx, Extension, Extensions, MenuItem, RoomTarget};
use super::ext;
use crate::screens::extras;
use crate::screens::extras::mods::room_folders::Message;
use crate::t;
use crate::widgets::menu::Item;

/// Registers the entry of the mod.
pub(super) fn register(extensions: &mut Extensions) {
    extensions.room_menu.register(Box::new(RoomEntry));
}

/// "Folders and labels…" in the room menu.
struct RoomEntry;

impl Extension<RoomTarget> for RoomEntry {
    fn key(&self) -> &'static str {
        "mod.room-folders"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        let on = ctx
            .get::<extras::State>()
            .is_some_and(|extras| extras.is_enabled(FeatureId::RoomFolders));
        if !on {
            return Vec::new();
        }
        vec![Item::Action {
            label: t!("mod-room-folders-entry"),
            icon: None,
            on_select: Some(ext(Message::OpenRoom(target.room.clone()))),
            destructive: false,
        }]
    }
}

#[cfg(test)]
mod tests {
    use core_api::{Event, ExtrasEvt, RoomId};

    use super::*;

    #[test]
    fn the_entry_follows_the_feature() {
        let mut extras = extras::State::default();
        let target = RoomTarget {
            room: RoomId::from("!room:example.org"),
        };
        let entries = |extras: &extras::State| {
            let ctx = ExtCtx::new(extras);
            RoomEntry.menu_items(&ctx, &target).len()
        };
        assert_eq!(entries(&extras), 0);
        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::RoomFolders],
        }));
        assert_eq!(entries(&extras), 1);
    }
}
