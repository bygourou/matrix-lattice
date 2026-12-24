//! Custom /commands and their types.

use super::*;

/// The most custom commands an account keeps.
pub const CUSTOM_COMMANDS_MAX: u32 = 100;
/// The longest name of a custom command, in characters (without the slash).
pub const CUSTOM_COMMAND_NAME_MAX_CHARS: u32 = 32;
/// The longest expansion of a custom command, in characters.
pub const CUSTOM_COMMAND_EXPANSION_MAX_CHARS: u32 = 4000;

/// The names of the built-in slash commands. A custom command cannot take one of them.
pub const BUILTIN_COMMAND_NAMES: &[&str] = &[
    "me",
    "shrug",
    "tableflip",
    "unflip",
    "lenny",
    "plain",
    "html",
    "rainbow",
    "rainbowme",
    "confetti",
    "fireworks",
    "rainfall",
    "snowfall",
    "spaceinvaders",
    "hearts",
    "spoiler",
    "join",
    "part",
    "leave",
    "invite",
    "kick",
    "ban",
    "unban",
    "op",
    "deop",
    "nick",
    "topic",
    "roomname",
    "ignore",
    "unignore",
    "help",
    "devtools",
    "myroomnick",
    "roomavatar",
    "converttodm",
    "converttoroom",
];

/// Whether `name` is one of the built-in slash commands (ignoring case and a leading slash).
pub fn is_builtin_command(name: &str) -> bool {
    let name = name.trim().trim_start_matches('/').to_ascii_lowercase();
    BUILTIN_COMMAND_NAMES.contains(&name.as_str())
}

/// The expansion text of a custom command. Its `Debug` prints `<redacted>`, so a logged command
/// or event never shows the text the user wrote.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommandText(pub String);

impl std::fmt::Debug for CommandText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A custom slash command the account defines (CustomCommands). `name` has no slash and is stored
/// in lowercase. The expansion may hold `{args}`, `{room}`, `{me}` and `{date}`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommand {
    /// The command's ID, for the other commands.
    pub id: u64,
    /// The command name, without its slash.
    pub name: String,
    /// The text the command expands to.
    pub expansion: CommandText,
    /// Whether the expansion is sent at once, instead of being inserted in the composer.
    pub send_immediately: bool,
}

impl std::fmt::Debug for CustomCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomCommand")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("expansion_len", &self.expansion.0.chars().count())
            .field("send_immediately", &self.send_immediately)
            .finish()
    }
}

/// A custom command given by the UI, without its ID: for Add, Update and JSON import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommandInput {
    /// The command name, without its slash.
    pub name: String,
    /// The text the command expands to.
    pub expansion: CommandText,
    /// Whether the expansion is sent at once, instead of being inserted in the composer.
    #[serde(default)]
    pub send_immediately: bool,
}
