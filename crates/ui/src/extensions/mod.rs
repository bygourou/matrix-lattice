//! Extension points (W0.7): registries of entries contributed by other workstreams.
//!
//! W6 screens (room list, timeline, room settings, composer, space bar, user settings)
//! query these registries to render menu items, settings tabs, composer buttons, tile
//! overlays and so on, without knowing who contributed them. Each workstream adds its
//! entries only in its own file, `extensions/<ws>.rs` (`w6`, `w7`, `w8`, `w10`), by
//! registering them in that file's `register` function.
//!
//! Rule for W6 screens: every registry a screen hosts must be rendered through
//! [`Registry::views`], or [`Registry::menu_items`] for the room and message menus. A
//! registry that is never queried silently hides every entry contributed to it.
//!
//! Targets carry IDs only; an entry looks up whatever else it needs in its own state
//! through [`ExtCtx`] (W6 may ask W9 to add fields to a target).

use iced::Element;
use lattice_core::api::rooms::RoomListQuery;
use lattice_core::api::{EventId, RoomId, UserId};

mod w10;
mod w6;
mod w7;
mod w8;

/// Read access to the contributors' own UI state, passed to every entry's `view`.
pub struct ExtCtx<'a> {
    /// State of the native mods screen (W10), updated from its events.
    pub extras: &'a crate::screens::extras::State,
    /// State of the call view (W8).
    pub call: &'a crate::screens::call::State,
}

/// One entry in a registry. Implemented by a contributor, registered in its own file.
pub trait Extension<T> {
    /// Stable unique id of the entry (e.g. the settings tab id). Entries render in registration order.
    fn key(&self) -> &'static str;

    /// Renders the entry for `target`, or returns `None` when it does not apply to it.
    /// Menu registries (room and message menus) use [`Extension::menu_items`] instead.
    fn view<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &T,
    ) -> Option<Element<'a, crate::app::Message>> {
        let _ = (ctx, target);
        None
    }

    /// Menu items this entry adds for `target` (empty when it does not apply). Menus
    /// stay plain data, so hosts render them with `widgets::menu` like their own items.
    fn menu_items(&self, ctx: &ExtCtx<'_>, target: &T) -> Vec<MenuItem> {
        let _ = (ctx, target);
        Vec::new()
    }
}

/// A menu item contributed by an extension.
pub type MenuItem = crate::widgets::menu::Item<crate::app::Message>;

/// Target of the room context menu. Hosted by the room list (one row per room).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomTarget {
    /// The room the menu is opened on.
    pub room: RoomId,
}

/// Target of the message context menu. Hosted by the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct MessageTarget {
    /// Room containing the message.
    pub room: RoomId,
    /// The message the menu is opened on.
    pub event: EventId,
}

/// Target of the space bar slots. Hosted by the space bar; it has no per-item data.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceBarTarget;

/// Target of the user menu and of the own avatar in the space bar. Hosted by the space bar's
/// user menu.
#[derive(Clone, Debug, PartialEq)]
pub struct UserMenuTarget {
    /// The signed-in user the menu is opened for.
    pub user: UserId,
}

/// Target of the settings tabs. Hosted by user settings and room settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsTarget {
    /// Whether the tabs are shown for the user settings or for one room's settings.
    pub scope: SettingsScope,
}

/// Scope of a settings view.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsScope {
    /// The account-wide user settings.
    User,
    /// The settings of one room.
    Room(RoomId),
}

/// Target of the composer buttons and composer decorations. Hosted by the composer.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposerTarget {
    /// Room the composer writes to.
    pub room: RoomId,
    /// Thread root when the composer is in a thread, `None` for the main timeline.
    pub thread: Option<EventId>,
    /// Current text of the composer.
    pub text: String,
}

/// Target of the room list sections. Hosted by the room list, at the end of the filter chips.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomListTarget {
    /// The query the room list shows.
    pub query: RoomListQuery,
}

/// Target of the timeline tile overlays. Hosted by the timeline (one tile per event).
#[derive(Clone, Debug, PartialEq)]
pub struct TileTarget {
    /// Room containing the event.
    pub room: RoomId,
    /// The event the tile shows.
    pub event: EventId,
    /// Whether the event has been redacted.
    pub redacted: bool,
}

/// A list of entries for one target type, in registration order.
pub struct Registry<T> {
    entries: Vec<Box<dyn Extension<T>>>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> Registry<T> {
    /// Adds an entry at the end of the registry.
    pub fn register(&mut self, entry: Box<dyn Extension<T>>) {
        self.entries.push(entry);
    }

    /// Number of registered entries, whether or not they apply to a target.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no entry is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Keys of all registered entries, in registration order.
    pub fn keys(&self) -> Vec<&'static str> {
        self.entries.iter().map(|entry| entry.key()).collect()
    }

    /// Renders every entry that applies to `target`, in registration order.
    /// Entries returning `None` are skipped.
    pub fn views<'a>(
        &'a self,
        ctx: &ExtCtx<'a>,
        target: &T,
    ) -> Vec<Element<'a, crate::app::Message>> {
        self.entries
            .iter()
            .filter_map(|entry| entry.view(ctx, target))
            .collect()
    }

    /// Menu items of every entry for `target`, in registration order. Hosts of a menu
    /// registry append these to their own items (after a separator when not empty).
    pub fn menu_items(&self, ctx: &ExtCtx<'_>, target: &T) -> Vec<MenuItem> {
        self.entries
            .iter()
            .flat_map(|entry| entry.menu_items(ctx, target))
            .collect()
    }
}

/// All extension registries hosted by W6 screens.
#[derive(Default)]
pub struct Extensions {
    /// Items of the room context menu.
    pub room_menu: Registry<RoomTarget>,
    /// Items of the message context menu.
    pub message_menu: Registry<MessageTarget>,
    /// Slots of the space bar.
    pub space_bar: Registry<SpaceBarTarget>,
    /// Items of the user menu, after the built-in entries.
    pub user_menu: Registry<UserMenuTarget>,
    /// Views drawn over the own avatar of the user menu, bottom right, in registration order
    /// (e.g. a presence dot).
    pub user_avatar: Registry<UserMenuTarget>,
    /// Tabs of the user and room settings.
    pub settings_tabs: Registry<SettingsTarget>,
    /// Buttons of the composer toolbar.
    pub composer_buttons: Registry<ComposerTarget>,
    /// Decorations drawn around the composer, e.g. a hint for the typed text.
    pub composer_decorations: Registry<ComposerTarget>,
    /// Sections and filters of the room list.
    pub room_list_sections: Registry<RoomListTarget>,
    /// Content drawn over a timeline tile, e.g. the content of a redacted message.
    pub tile_overlays: Registry<TileTarget>,
}

impl Extensions {
    /// Creates the registries and fills them with every workstream's entries.
    pub fn new() -> Self {
        let mut extensions = Self::default();
        w6::register(&mut extensions);
        w7::register(&mut extensions);
        w8::register(&mut extensions);
        w10::register(&mut extensions);
        extensions
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::Column;

    use super::*;
    use crate::screens::{call, extras};

    /// Dummy entry that always applies.
    struct Dummy;

    impl Dummy {
        const KEY: &'static str = "test.dummy";
    }

    impl<T> Extension<T> for Dummy {
        fn key(&self) -> &'static str {
            Self::KEY
        }

        fn view<'a>(
            &'a self,
            _ctx: &ExtCtx<'a>,
            _target: &T,
        ) -> Option<Element<'a, crate::app::Message>> {
            Some(Column::new().into())
        }
    }

    /// Dummy entry that never applies.
    struct Hidden;

    impl<T> Extension<T> for Hidden {
        fn key(&self) -> &'static str {
            "test.hidden"
        }

        fn view<'a>(
            &'a self,
            _ctx: &ExtCtx<'a>,
            _target: &T,
        ) -> Option<Element<'a, crate::app::Message>> {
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
                let extras: extras::State = Default::default();
                let call: call::State = Default::default();
                let ctx = ExtCtx {
                    extras: &extras,
                    call: &call,
                };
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
            event: EventId::from("$event")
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
        let extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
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
        let extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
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
        let extras: extras::State = Default::default();
        let call: call::State = Default::default();
        let ctx = ExtCtx {
            extras: &extras,
            call: &call,
        };
        let target = UserMenuTarget {
            user: UserId::from("@me:example.org"),
        };
        assert_eq!(extensions.user_menu.menu_items(&ctx, &target).len(), 1);
        assert_eq!(extensions.user_menu.views(&ctx, &target).len(), 1);
        assert_eq!(extensions.user_menu.keys(), vec!["test.menu", Dummy::KEY]);
    }
}
