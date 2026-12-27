//! The mods with one file each (`mods/<mod>.rs`): their commands and events, and the types these
//! carry. A mod is added by its three lines below; nothing else of the contract changes.

use super::*;

mod image_editor;
mod message_reminders;
mod room_folders;
mod room_tabs;
mod text_replace;
mod translate;

pub use image_editor::*;
pub use message_reminders::*;
pub use room_folders::*;
pub use room_tabs::*;
pub use text_replace::*;
pub use translate::*;

/// Generates [`ModCmd`] and [`ModEvt`] from the rows, and the conversions up to [`Command`] and
/// [`Event`], so a mod writes `Command::from(TextReplaceCmd::List { request })`.
macro_rules! mod_table {
    ($($variant:ident($cmd:ident, $evt:ident);)*) => {
        /// A command of one of the mods.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        pub enum ModCmd {
            $(
                #[doc = concat!("For the ", stringify!($variant), " mod.")]
                $variant($cmd),
            )*
        }

        /// An event of one of the mods.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        pub enum ModEvt {
            $(
                #[doc = concat!("From the ", stringify!($variant), " mod.")]
                $variant($evt),
            )*
        }

        $(
            impl From<$cmd> for Command {
                fn from(cmd: $cmd) -> Self {
                    Self::Extras(ExtrasCmd::Mod(ModCmd::$variant(cmd)))
                }
            }

            impl From<$evt> for Event {
                fn from(evt: $evt) -> Self {
                    Self::Extras(ExtrasEvt::Mod(ModEvt::$variant(evt)))
                }
            }
        )*
    };
}

// One row per mod, in one line: `Variant(Commands, Events);`, with the variant of its `FeatureId`.
mod_table! {
    TextReplace(TextReplaceCmd, TextReplaceEvt);
    MessageReminders(MessageRemindersCmd, MessageRemindersEvt);
    Translate(TranslateCmd, TranslateEvt);
    ImageEditor(ImageEditorCmd, ImageEditorEvt);
    RoomFolders(RoomFoldersCmd, RoomFoldersEvt);
    RoomTabs(RoomTabsCmd, RoomTabsEvt);
}
