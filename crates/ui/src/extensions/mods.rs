//! The entries of the mods with one file each (`mods/<mod>.rs`) in the menus, the composer bar, the
//! tiles and the other registries of [`Extensions`]. A mod is added by its `mod` line and its
//! line in [`register`]; a mod without an entry has no file here.

use super::{ExtMessage, Extensions};
use crate::screens::extras;

mod gif;
mod message_reminders;
mod room_folders;
mod translate;

/// Registers the entries of every mod, in this order.
pub fn register(extensions: &mut Extensions) {
    gif::register(extensions);
    message_reminders::register(extensions);
    room_folders::register(extensions);
    translate::register(extensions);
}

/// Wraps a message of the extras screen, or of one of its mods, as a message of an entry.
pub(super) fn ext(message: impl Into<extras::Message>) -> ExtMessage {
    ExtMessage::new(crate::app::Message::Extras(message.into()))
}
