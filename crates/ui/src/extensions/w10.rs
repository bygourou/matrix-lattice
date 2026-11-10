//! Entries contributed by W10. Owned by W10.

use iced::Element;
use lattice_core::api::FeatureId;

use super::{ExtCtx, Extension, MenuItem, RoomTarget, SettingsScope, SettingsTarget};
use crate::screens::extras::{Message, settings};
use crate::t;
use crate::widgets::menu::Item;

/// Registers the W10 entries in the extension registries.
pub fn register(extensions: &mut super::Extensions) {
    extensions.settings_tabs.register(Box::new(FeaturesTab));
    extensions.room_menu.register(Box::new(HideRoomEntry));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::Extensions;
    use crate::screens::{call, extras};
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
}
