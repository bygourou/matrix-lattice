//! Host API of the extension registries (W0.7): what a screen needs to render the entries other
//! workstreams contribute (menu items, settings tabs, composer buttons, tile overlays...),
//! without knowing who contributed them, the contributors' state, or the app's message type.
//!
//! The registries themselves are filled by `ui::extensions`. Each entry reads its own state from
//! the [`ExtCtx`] the app passes down, and emits [`ExtMessage`]s: opaque to the screens, which
//! carry them in their own `Message` (an `Ext(ExtMessage)` variant) up to the app, which reads
//! them back (see [`ExtMessage::downcast`]).
//!
//! Rule for the host screens: every registry a screen hosts must be rendered through
//! [`Registry::views`], or [`Registry::menu_items`] for the room and message menus. A registry
//! that is never queried silently hides every entry contributed to it.
//!
//! Targets carry IDs only, but for the text of a message menu (built for the open menu only); an
//! entry looks up whatever else it needs in its own state through [`ExtCtx`].

use std::any::Any;
use std::fmt;

use core_api::rooms::RoomListQuery;
use core_api::{EventId, RoomId, UserId};
use iced::Element;

/// Read access to the contributors' own UI state, passed to every entry's `view`. The app fills
/// it; the host screens only pass it on, so it names no screen state: an entry finds its own with
/// [`ExtCtx::get`].
#[derive(Clone, Copy)]
pub struct ExtCtx<'a> {
    state: &'a dyn Any,
}

impl<'a> ExtCtx<'a> {
    /// A context holding `state`, the contributors' state the app keeps.
    pub fn new(state: &'a dyn Any) -> Self {
        Self { state }
    }

    /// The contributors' state, when it is a `T`.
    pub fn get<T: Any>(&self) -> Option<&'a T> {
        self.state.downcast_ref::<T>()
    }
}

impl fmt::Debug for ExtCtx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtCtx").finish_non_exhaustive()
    }
}

/// The part of [`ExtMessage`] that keeps the message's type.
trait Erased: Any + fmt::Debug + Send + Sync {
    fn clone_box(&self) -> Box<dyn Erased>;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
    fn as_any(&self) -> &dyn Any;
}

impl<T: Any + fmt::Debug + Clone + Send + Sync> Erased for T {
    fn clone_box(&self) -> Box<dyn Erased> {
        Box::new(self.clone())
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A message an extension entry emits: built by the contributor from the app's message, carried
/// unread by the host screen, and read back by the app with [`ExtMessage::downcast`].
pub struct ExtMessage(Box<dyn Erased>);

impl ExtMessage {
    /// Wraps `message`, a message of the app.
    pub fn new<T: Any + fmt::Debug + Clone + Send + Sync>(message: T) -> Self {
        Self(Box::new(message))
    }

    /// The wrapped message when it is a `T`; else the message back, unchanged.
    pub fn downcast<T: Any>(self) -> Result<T, Self> {
        if self.0.as_any().is::<T>() {
            match self.0.into_any().downcast::<T>() {
                Ok(message) => Ok(*message),
                // Unreachable: the type was checked above, but the box is gone either way.
                Err(_) => Err(Self::new(())),
            }
        } else {
            Err(self)
        }
    }

    /// The wrapped message when it is a `T`.
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.0.as_any().downcast_ref::<T>()
    }
}

impl Clone for ExtMessage {
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl fmt::Debug for ExtMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ExtMessage").field(&self.0).finish()
    }
}

/// One entry in a registry. Implemented by a contributor, registered in its own file.
pub trait Extension<T> {
    /// Stable unique id of the entry (e.g. the settings tab id). Entries render in registration order.
    fn key(&self) -> &'static str;

    /// Renders the entry for `target`, or returns `None` when it does not apply to it.
    /// Menu registries (room and message menus) use [`Extension::menu_items`] instead.
    fn view<'a>(&'a self, ctx: &ExtCtx<'a>, target: &T) -> Option<Element<'a, ExtMessage>> {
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
pub type MenuItem = crate::widgets::menu::Item<ExtMessage>;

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
    /// The text of the message as it shows now, for a text message only (not a file's name).
    pub text: Option<MessageText>,
}

/// The text of a message, for an entry that works on it. Its `Debug` prints `<redacted>`: targets
/// and messages can be logged.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageText(pub String);

impl fmt::Debug for MessageText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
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
    /// The Appearance tab of the user settings, after the theme choice.
    Appearance,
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
    pub fn views<'a>(&'a self, ctx: &ExtCtx<'a>, target: &T) -> Vec<Element<'a, ExtMessage>> {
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
    /// Entries drawn in the room settings Notifications tab, under the notification mode.
    pub room_notifications: Registry<SettingsTarget>,
}
