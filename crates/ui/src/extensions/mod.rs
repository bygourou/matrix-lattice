//! Extension points (W0.7): registries of entries contributed by other workstreams.
//!
//! The host API (targets, [`Registry`], [`Extensions`], [`ExtCtx`], [`ExtMessage`]) lives in
//! `ui_kit::model::extensions`, so the screens host the registries without naming the app; it is
//! re-exported here. Each workstream adds its entries only in its own file,
//! `extensions/<ws>.rs` (`w6`, `w7`, `w8`, `w10`), by registering them in that file's `register`
//! function; a new mod adds them in `extensions/mods/<mod>.rs`. [`new`] builds the registries with every workstream's entries.

pub use ui_kit::model::extensions::*;

mod mods;
mod w10;
mod w6;
mod w7;
mod w8;

/// Creates the registries and fills them with every workstream's entries.
pub fn new() -> Extensions {
    let mut extensions = Extensions::default();
    w6::register(&mut extensions);
    w7::register(&mut extensions);
    w8::register(&mut extensions);
    w10::register(&mut extensions);
    mods::register(&mut extensions);
    extensions
}

#[cfg(test)]
mod tests {
    use iced::widget::Column;

    use super::*;
    use core_api::rooms::RoomListQuery;
    use core_api::{EventId, RoomId, UserId};
    use iced::Element;

    /// Dummy entry that always applies.
    struct Dummy;

    impl Dummy {
        const KEY: &'static str = "test.dummy";
    }

    impl<T> Extension<T> for Dummy {
        fn key(&self) -> &'static str {
            Self::KEY
        }

        fn view<'a>(&'a self, _ctx: &ExtCtx<'a>, _target: &T) -> Option<Element<'a, ExtMessage>> {
            Some(Column::new().into())
        }
    }

    /// Dummy entry that never applies.
    struct Hidden;

    impl<T> Extension<T> for Hidden {
        fn key(&self) -> &'static str {
            "test.hidden"
        }

        fn view<'a>(&'a self, _ctx: &ExtCtx<'a>, _target: &T) -> Option<Element<'a, ExtMessage>> {
            None
        }
    }

    /// Registers a dummy entry in one registry, then checks that it renders once and
    /// that its key is listed.
    macro_rules! registry_test {
        ($name:ident, $field:ident, $target:expr) => {
            #[test]
            fn $name() {
                let mut extensions = Extensions::default();
                extensions.$field.register(Box::new(Dummy));
                let ctx = ExtCtx::new(&());
                let target = $target;
                let views = extensions.$field.views(&ctx, &target);
                assert_eq!(views.len(), 1);
                assert!(extensions.$field.keys().contains(&Dummy::KEY));
            }
        };
    }

    registry_test!(
        room_menu_renders_entry,
        room_menu,
        RoomTarget {
            room: RoomId::from("!room:example.org")
        }
    );
    registry_test!(
        message_menu_renders_entry,
        message_menu,
        MessageTarget {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$event"),
            text: None
        }
    );
    registry_test!(space_bar_renders_entry, space_bar, SpaceBarTarget);
    registry_test!(
        user_avatar_renders_entry,
        user_avatar,
        UserMenuTarget {
            user: UserId::from("@me:example.org")
        }
    );
    registry_test!(
        settings_tabs_renders_entry,
        settings_tabs,
        SettingsTarget {
            scope: SettingsScope::User
        }
    );
    registry_test!(
        composer_buttons_renders_entry,
        composer_buttons,
        ComposerTarget {
            room: RoomId::from("!room:example.org"),
            thread: None,
            text: String::new()
        }
    );
    registry_test!(
        composer_decorations_renders_entry,
        composer_decorations,
        ComposerTarget {
            room: RoomId::from("!room:example.org"),
            thread: None,
            text: String::new()
        }
    );
    registry_test!(
        room_list_sections_renders_entry,
        room_list_sections,
        RoomListTarget {
            query: RoomListQuery::default()
        }
    );
    registry_test!(
        tile_overlays_renders_entry,
        tile_overlays,
        TileTarget {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$event"),
            redacted: true
        }
    );

    #[test]
    fn entry_returning_none_is_skipped() {
        let mut registry: Registry<SpaceBarTarget> = Registry::default();
        registry.register(Box::new(Hidden));
        registry.register(Box::new(Dummy));
        let ctx = ExtCtx::new(&());
        assert_eq!(registry.views(&ctx, &SpaceBarTarget).len(), 1);
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.keys(), vec!["test.hidden", Dummy::KEY]);
    }

    /// Dummy menu entry: one item, no view.
    struct MenuEntry;

    impl<T> Extension<T> for MenuEntry {
        fn key(&self) -> &'static str {
            "test.menu"
        }

        fn menu_items(&self, _ctx: &ExtCtx<'_>, _target: &T) -> Vec<MenuItem> {
            vec![crate::widgets::menu::Item::Action {
                label: "Extra".to_owned(),
                icon: None,
                on_select: None,
                destructive: false,
            }]
        }
    }

    #[test]
    fn menu_items_are_collected_in_order_and_views_default_to_none() {
        let mut registry: Registry<RoomTarget> = Registry::default();
        registry.register(Box::new(MenuEntry));
        registry.register(Box::new(Dummy));
        registry.register(Box::new(MenuEntry));
        let ctx = ExtCtx::new(&());
        let target = RoomTarget {
            room: RoomId::from("!room:example.org"),
        };
        assert_eq!(registry.menu_items(&ctx, &target).len(), 2);
        assert_eq!(registry.views(&ctx, &target).len(), 1);
    }

    #[test]
    fn user_menu_returns_the_menu_items_and_the_view_of_its_entries() {
        let mut extensions = Extensions::default();
        extensions.user_menu.register(Box::new(MenuEntry));
        extensions.user_menu.register(Box::new(Dummy));
        let ctx = ExtCtx::new(&());
        let target = UserMenuTarget {
            user: UserId::from("@me:example.org"),
        };
        assert_eq!(extensions.user_menu.menu_items(&ctx, &target).len(), 1);
        assert_eq!(extensions.user_menu.views(&ctx, &target).len(), 1);
        assert_eq!(extensions.user_menu.keys(), vec!["test.menu", Dummy::KEY]);
    }
}
