//! The mods with one file each (`mods/<mod>.rs`), and how the extras screen drives them.
//!
//! A mod is added by its `mod` line and its line in [`mod_table!`]: the table keeps its state,
//! gives it its messages and the core's events, resets it at logout, sends its commands, and shows
//! its settings page and its dialog. What a mod does in each case is in [`UiMod`].

use std::collections::BTreeSet;
use std::fmt::Debug;

use core_api::{Command, Event, FeatureId};
use iced::widget::space;
use iced::{Element, Task};

use super::Intent;
use crate::i18n::tr;
use crate::theme::Tokens;

pub mod image_editor;
pub mod message_reminders;
pub mod room_folders;
pub mod text_replace;
pub mod translate;

/// The state of a mod: `State` in its file.
pub trait UiMod: Default + Debug {
    /// The mod's own messages.
    type Message;

    /// The feature that switches the mod.
    const FEATURE: FeatureId;

    /// Whether the mod has a settings page: a tab named after the feature, shown while it is on.
    const SETTINGS_PAGE: bool = false;

    /// The feature was switched, or read for the first time in the session. Off is the state after
    /// a reset, so this is called with `true` first.
    fn feature_changed(&mut self, on: bool);

    /// Any event of the core, the errors included: the mod keeps its own (its `ModEvt`, and an
    /// `Event::Error` whose request it awaits). Called whether the feature is on or not.
    fn on_event(&mut self, event: &Event);

    /// Handles a message of the mod.
    fn update(&mut self, message: Self::Message) -> Task<Self::Message>;

    /// Takes the commands to send to the core.
    fn take_outbox(&mut self) -> Vec<Command>;

    /// Takes what the mod asks the app to do.
    fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// Forgets the session, at logout and when the shell is entered: nothing of the previous
    /// account stays. Override it only to keep something that is not the account's.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// The settings page.
    fn settings_view(&self, _tokens: &Tokens) -> Element<'_, Self::Message> {
        space().into()
    }

    /// The title of the mod's dialog, opened by [`Intent::OpenModDialog`].
    fn dialog_title(&self) -> String {
        tr(Self::FEATURE.name_key())
    }

    /// The body of the mod's dialog.
    fn dialog_view(&self, _tokens: &Tokens) -> Element<'_, Self::Message> {
        space().into()
    }

    /// The extras dialog was closed, whatever it showed.
    fn dialog_closed(&mut self) {}
}

/// Generates [`Mods`], [`Message`] and [`Page`] from the rows.
macro_rules! mod_table {
    ($($module:ident: $variant:ident;)*) => {
        /// The state of every mod.
        #[derive(Debug, Default)]
        pub struct Mods {
            /// The features the mods were told are on.
            told_on: BTreeSet<FeatureId>,
            $(
                #[doc = concat!("The ", stringify!($variant), " mod.")]
                pub $module: $module::State,
            )*
        }

        /// A message of one of the mods.
        #[derive(Clone, Debug)]
        pub enum Message {
            $(
                #[doc = concat!("For the ", stringify!($variant), " mod.")]
                $variant($module::Message),
            )*
        }

        $(
            impl From<$module::Message> for super::Message {
                fn from(message: $module::Message) -> Self {
                    Self::Mod(Message::$variant(message))
                }
            }
        )*

        /// Names a mod, for its settings page and its dialog.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Page {
            $(
                #[doc = concat!("The ", stringify!($variant), " mod.")]
                $variant,
            )*
        }

        impl Page {
            /// The feature of the mod.
            pub fn feature(self) -> FeatureId {
                match self {
                    $(Self::$variant => <$module::State as UiMod>::FEATURE,)*
                }
            }
        }

        impl Mods {
            /// Handles a message of a mod.
            pub(super) fn update(&mut self, message: Message) -> Task<Message> {
                match message {
                    $(Message::$variant(message) => {
                        UiMod::update(&mut self.$module, message).map(Message::$variant)
                    })*
                }
            }

            /// Gives an event of the core to every mod.
            pub(super) fn on_event(&mut self, event: &Event) {
                $(UiMod::on_event(&mut self.$module, event);)*
            }

            /// Tells the mods whose feature switched since the last call. `features` are the ones
            /// that are on, `None` while they are not known.
            pub(super) fn sync_features(&mut self, features: Option<&BTreeSet<FeatureId>>) {
                $({
                    let feature = <$module::State as UiMod>::FEATURE;
                    let on = features.is_some_and(|features| features.contains(&feature));
                    let changed = if on {
                        self.told_on.insert(feature)
                    } else {
                        self.told_on.remove(&feature)
                    };
                    if changed {
                        UiMod::feature_changed(&mut self.$module, on);
                    }
                })*
            }

            /// Resets every mod: the session ended, or another one starts.
            pub(super) fn reset(&mut self) {
                self.told_on.clear();
                $(UiMod::reset(&mut self.$module);)*
            }

            /// Takes the commands of every mod.
            pub(super) fn take_outbox(&mut self) -> Vec<Command> {
                let mut commands = Vec::new();
                $(commands.append(&mut UiMod::take_outbox(&mut self.$module));)*
                commands
            }

            /// Takes the intents of every mod.
            pub(super) fn take_intents(&mut self) -> Vec<Intent> {
                let mut intents = Vec::new();
                $(intents.append(&mut UiMod::take_intents(&mut self.$module));)*
                intents
            }

            /// The settings pages of the mods, in the order of the table. Shown while their
            /// feature is on.
            pub(super) fn settings_pages(&self) -> Vec<Page> {
                let mut pages = Vec::new();
                $(if <$module::State as UiMod>::SETTINGS_PAGE {
                    pages.push(Page::$variant);
                })*
                pages
            }

            /// The settings page of a mod.
            pub(super) fn settings_view(&self, page: Page, tokens: &Tokens) -> Element<'_, Message> {
                match page {
                    $(Page::$variant => {
                        UiMod::settings_view(&self.$module, tokens).map(Message::$variant)
                    })*
                }
            }

            /// The title of the dialog of a mod.
            pub(super) fn dialog_title(&self, page: Page) -> String {
                match page {
                    $(Page::$variant => UiMod::dialog_title(&self.$module),)*
                }
            }

            /// The body of the dialog of a mod.
            pub(super) fn dialog_view(&self, page: Page, tokens: &Tokens) -> Element<'_, Message> {
                match page {
                    $(Page::$variant => {
                        UiMod::dialog_view(&self.$module, tokens).map(Message::$variant)
                    })*
                }
            }

            /// Tells every mod that the extras dialog was closed.
            pub(super) fn dialog_closed(&mut self) {
                $(UiMod::dialog_closed(&mut self.$module);)*
            }
        }
    };
}

// One row per mod, in one line: `module: Variant;`, with the variant of its `FeatureId`.
mod_table! {
    text_replace: TextReplace;
    message_reminders: MessageReminders;
    translate: Translate;
    image_editor: ImageEditor;
    room_folders: RoomFolders;
}
