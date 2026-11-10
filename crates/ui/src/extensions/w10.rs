//! Entries contributed by W10. Owned by W10.

use iced::Element;
use lattice_core::api::FeatureId;
use lattice_core::api::rooms::{RoomListFilter, RoomSort};

use super::{
    ExtCtx, Extension, MenuItem, RoomListTarget, RoomTarget, SettingsScope, SettingsTarget,
    SpaceBarTarget,
};
use crate::screens::extras::{Message, pinned_rooms, settings};
use crate::screens::room_list;
use crate::t;
use crate::widgets::menu::Item;

/// Registers the W10 entries in the extension registries.
pub fn register(extensions: &mut super::Extensions) {
    extensions.settings_tabs.register(Box::new(FeaturesTab));
    extensions.room_menu.register(Box::new(HideRoomEntry));
    extensions.room_menu.register(Box::new(PinRoomEntry));
    extensions.space_bar.register(Box::new(PinnedRoomsSlot));
    extensions.room_list_sections.register(Box::new(LatestChip));
}

/// The Features page of the user settings' Extensions tab.
struct FeaturesTab;

impl Extension<SettingsTarget> for FeaturesTab {
    fn key(&self) -> &'static str {
        "w10.features"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &SettingsTarget,
    ) -> Option<Element<'a, crate::app::Message>> {
        match target.scope {
            SettingsScope::User => {
                Some(settings::view(ctx.extras).map(crate::app::Message::Extras))
            }
            SettingsScope::Room(_) => None,
        }
    }
}

/// The Hide room entry of the room context menu, with the HideRoom feature on.
struct HideRoomEntry;

impl Extension<RoomTarget> for HideRoomEntry {
    fn key(&self) -> &'static str {
        "w10.hide-room"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        if !ctx.extras.is_enabled(FeatureId::HideRoom) || ctx.extras.is_room_hidden(&target.room) {
            return Vec::new();
        }
        vec![Item::Action {
            label: t!("w10-hide-room"),
            icon: None,
            on_select: Some(crate::app::Message::Extras(Message::HideRoom(
                target.room.clone(),
            ))),
            destructive: false,
        }]
    }
}

/// The Pin room or Unpin room entry of the room context menu, with the PinRooms feature on.
struct PinRoomEntry;

impl Extension<RoomTarget> for PinRoomEntry {
    fn key(&self) -> &'static str {
        "w10.pin-room"
    }

    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &RoomTarget) -> Vec<MenuItem> {
        if !ctx.extras.is_enabled(FeatureId::PinRooms) {
            return Vec::new();
        }
        let (label, message) = if ctx.extras.is_room_pinned(&target.room) {
            (
                t!("w10-unpin-room"),
                Message::UnpinRoom(target.room.clone()),
            )
        } else {
            (t!("w10-pin-room"), Message::PinRoom(target.room.clone()))
        };
        vec![Item::Action {
            label,
            icon: None,
            on_select: Some(crate::app::Message::Extras(message)),
            destructive: false,
        }]
    }
}

/// The pinned rooms, as buttons of the space bar below the spaces, with the PinRooms feature on.
struct PinnedRoomsSlot;

impl Extension<SpaceBarTarget> for PinnedRoomsSlot {
    fn key(&self) -> &'static str {
        "w10.pinned-rooms"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        _target: &SpaceBarTarget,
    ) -> Option<Element<'a, crate::app::Message>> {
        pinned_rooms::view(ctx.extras).map(|element| element.map(crate::app::Message::Extras))
    }
}

/// The Latest chip at the end of the room list's chips, with the RoomListSections feature on and
/// Latest not hidden. It shows every room, newest first; it is selected while the query is that.
struct LatestChip;

impl Extension<RoomListTarget> for LatestChip {
    fn key(&self) -> &'static str {
        "w10.latest"
    }

    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &RoomListTarget,
    ) -> Option<Element<'a, crate::app::Message>> {
        if !ctx.extras.shows_latest_chip() {
            return None;
        }
        let query = &target.query;
        let selected = query.filter == RoomListFilter::All
            && query.sort == RoomSort::Activity
            && query.text.trim().is_empty();
        Some(room_list::chip(
            &t!("w10-section-latest"),
            selected,
            crate::app::Message::RoomList(room_list::Message::ShowLatest),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::Extensions;
    use crate::screens::{call, extras};
    use lattice_core::api::extras::RoomListSection;
    use lattice_core::api::rooms::RoomListQuery;
    use lattice_core::api::{Event, ExtrasEvt, RoomId};

    #[test]
    fn settings_tab_registered_for_user_scope_only() {
        let extensions = Extensions::new();
        assert!(extensions.settings_tabs.keys().contains(&"w10.features"));

        let extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let user = SettingsTarget {
            scope: SettingsScope::User,
        };
        let room = SettingsTarget {
            scope: SettingsScope::Room(RoomId::from("!room:example.org")),
        };
        let user_views = extensions.settings_tabs.views(&ctx, &user);
        let room_views = extensions.settings_tabs.views(&ctx, &room);
        assert_eq!(user_views.len(), 1);
        assert_eq!(room_views.len(), 0);
    }

    #[test]
    fn room_menu_offers_hide_only_when_enabled() {
        let extensions = Extensions::new();
        assert!(extensions.room_menu.keys().contains(&"w10.hide-room"));
        let target = RoomTarget {
            room: RoomId::from("!room:example.org"),
        };

        let mut extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::HideRoom],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let items = extensions.room_menu.menu_items(&ctx, &target);
        assert_eq!(items.len(), 1);
        match &items[0] {
            Item::Action {
                label,
                on_select,
                destructive,
                ..
            } => {
                assert_eq!(label, "Hide room");
                assert!(on_select.is_some());
                assert!(!destructive);
            }
            _ => panic!("expected an action"),
        }

        extras.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
            request: None,
            rooms: vec![lattice_core::api::extras::HiddenRoom {
                room: RoomId::from("!room:example.org"),
                name: "Room".to_owned(),
            }],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());
    }

    fn pinned(room: &str) -> lattice_core::api::extras::PinnedRoom {
        lattice_core::api::extras::PinnedRoom {
            room: RoomId::from(room),
            name: "Room".to_owned(),
            avatar: None,
            unread_count: 0,
            highlight_count: 0,
        }
    }

    #[test]
    fn room_menu_offers_pin_then_unpin_only_when_enabled() {
        let extensions = Extensions::new();
        assert!(extensions.room_menu.keys().contains(&"w10.pin-room"));
        let target = RoomTarget {
            room: RoomId::from("!room:example.org"),
        };
        let call: call::State = Default::default();
        let mut extras: extras::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.room_menu.menu_items(&ctx, &target).is_empty());

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::PinRooms],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let items = extensions.room_menu.menu_items(&ctx, &target);
        match items.as_slice() {
            [
                Item::Action {
                    label,
                    on_select: Some(crate::app::Message::Extras(Message::PinRoom(room))),
                    destructive: false,
                    ..
                },
            ] => {
                assert_eq!(label, "Pin room");
                assert_eq!(room, &target.room);
            }
            other => panic!("expected a Pin room action, got {}", other.len()),
        }

        extras.on_event(&Event::Extras(ExtrasEvt::PinnedRooms {
            request: None,
            rooms: vec![pinned("!room:example.org")],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let items = extensions.room_menu.menu_items(&ctx, &target);
        match items.as_slice() {
            [
                Item::Action {
                    label,
                    on_select: Some(crate::app::Message::Extras(Message::UnpinRoom(room))),
                    ..
                },
            ] => {
                assert_eq!(label, "Unpin room");
                assert_eq!(room, &target.room);
            }
            other => panic!("expected an Unpin room action, got {}", other.len()),
        }
    }

    #[test]
    fn space_bar_slot_registered_and_shows_pinned_rooms_only_when_enabled() {
        let extensions = Extensions::new();
        assert!(extensions.space_bar.keys().contains(&"w10.pinned-rooms"));
        let call: call::State = Default::default();
        let mut extras: extras::State = Default::default();
        let target = SpaceBarTarget;

        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.space_bar.views(&ctx, &target).is_empty());

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::PinRooms],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.space_bar.views(&ctx, &target).is_empty());

        extras.on_event(&Event::Extras(ExtrasEvt::PinnedRooms {
            request: None,
            rooms: vec![pinned("!a:example.org"), pinned("!b:example.org")],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert_eq!(extensions.space_bar.views(&ctx, &target).len(), 1);

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: Vec::new(),
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(extensions.space_bar.views(&ctx, &target).is_empty());
    }

    #[test]
    fn latest_chip_is_shown_only_when_the_feature_is_on_and_latest_not_hidden() {
        let extensions = Extensions::new();
        assert!(extensions.room_list_sections.keys().contains(&"w10.latest"));
        let call: call::State = Default::default();
        let mut extras: extras::State = Default::default();
        let target = RoomListTarget {
            query: RoomListQuery::default(),
        };

        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(
            extensions
                .room_list_sections
                .views(&ctx, &target)
                .is_empty()
        );

        extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::RoomListSections],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert_eq!(extensions.room_list_sections.views(&ctx, &target).len(), 1);

        extras.on_event(&Event::Extras(ExtrasEvt::RoomListSections {
            request: None,
            hidden: vec![RoomListSection::Latest],
        }));
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        assert!(
            extensions
                .room_list_sections
                .views(&ctx, &target)
                .is_empty()
        );
    }
}
