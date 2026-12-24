//! Settings of the Split long messages mod.

use super::*;

/// The shortest message a part may be, in characters.
pub const SPLIT_MAX_CHARS_MIN: u32 = 100;
/// The longest message a part may be, in characters.
pub const SPLIT_MAX_CHARS_MAX: u32 = 10_000;
/// The default part length, in characters.
pub const SPLIT_DEFAULT_MAX_CHARS: u32 = 4000;
/// The Discord preset, in characters.
pub const SPLIT_DISCORD_MAX_CHARS: u32 = 2000;
/// The IRC preset, in characters (its real limit is in bytes).
pub const SPLIT_IRC_MAX_CHARS: u32 = 400;

/// The settings of the Split long messages mod.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitSettings {
    /// The longest part, in characters.
    pub max_chars: u32,
    /// Whether each part keeps the format the message was typed in.
    pub keep_formatting: bool,
    /// Whether each part ends with `(1/3)`.
    pub show_counter: bool,
}

impl Default for SplitSettings {
    fn default() -> Self {
        Self {
            max_chars: SPLIT_DEFAULT_MAX_CHARS,
            keep_formatting: true,
            show_counter: false,
        }
    }
}
