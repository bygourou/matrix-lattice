//! Extras contract: native mods (W10). Some default on (see [`FeatureId::default_enabled`]).
//!
//! A new mod adds a row in `features.rs` and its commands and events in `mods/<mod>.rs`
//! (`docs/rules/mods.md`); the other files hold the mods older than that shape.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Command, Event, EventId, MxcUri, RequestId, RoomId, UserId};

mod autocorrect;
mod cmd;
mod code_previews;
mod custom_commands;
mod evt;
mod features;
mod lists;
mod mods;
mod sounds;
mod split;
mod themes;
mod user_notes;

pub use autocorrect::*;
pub use cmd::*;
pub use code_previews::*;
pub use custom_commands::*;
pub use evt::*;
pub use features::*;
pub use lists::*;
pub use mods::*;
pub use sounds::*;
pub use split::*;
pub use themes::*;
pub use user_notes::*;

#[cfg(test)]
mod tests;
