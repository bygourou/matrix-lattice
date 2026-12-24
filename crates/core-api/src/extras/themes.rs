//! Themes, the status and mod-choice settings, and the bundled theme table.

use super::*;

/// The scope of BlurMedia: every room and direct message.
pub const BLUR_SCOPE_EVERYWHERE: &str = "everywhere";
/// The scope of BlurMedia: every room, but not the direct messages.
pub const BLUR_SCOPE_NON_DM: &str = "non-dm";

/// The stored value of the Light PreloadOnHover level.
pub const PRELOAD_AGGRESSIVENESS_LIGHT: &str = "light";
/// The stored value of the Balanced PreloadOnHover level (the default).
pub const PRELOAD_AGGRESSIVENESS_BALANCED: &str = "balanced";
/// The stored value of the Aggressive PreloadOnHover level.
pub const PRELOAD_AGGRESSIVENESS_AGGRESSIVE: &str = "aggressive";

/// The stored value of the 0.5x playback speed.
pub const PLAYBACK_SPEED_HALF: &str = "0.5";
/// The stored value of the normal (1x) playback speed.
pub const PLAYBACK_SPEED_NORMAL: &str = "1";
/// The stored value of the 1.5x playback speed.
pub const PLAYBACK_SPEED_FAST: &str = "1.5";
/// The stored value of the 2x playback speed.
pub const PLAYBACK_SPEED_DOUBLE: &str = "2";
/// The stored value of the PlaybackSpeed "remember the last speed" setting: off.
pub const PLAYBACK_SPEED_REMEMBER_OFF: &str = "off";
/// The stored value of the PlaybackSpeed "remember the last speed" setting: on.
pub const PLAYBACK_SPEED_REMEMBER_ON: &str = "on";

/// How eagerly the PreloadOnHover mod preloads a room's timeline (W10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PreloadAggressiveness {
    /// Longer hover delay, one room kept, the first page only.
    Light,
    /// The default: today's hover delay, two rooms kept, the first page.
    #[default]
    Balanced,
    /// Immediate preload, also on keyboard selection moves, twice the first page, four rooms kept.
    Aggressive,
}

impl PreloadAggressiveness {
    /// Every level, in the order the UI lists them.
    pub const ALL: [PreloadAggressiveness; 3] = [
        PreloadAggressiveness::Light,
        PreloadAggressiveness::Balanced,
        PreloadAggressiveness::Aggressive,
    ];

    /// The stable key of the level, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Light => PRELOAD_AGGRESSIVENESS_LIGHT,
            Self::Balanced => PRELOAD_AGGRESSIVENESS_BALANCED,
            Self::Aggressive => PRELOAD_AGGRESSIVENESS_AGGRESSIVE,
        }
    }

    /// The level with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.key() == key)
    }
}

/// A choice of a mod that is not a feature: a value among a few, stored per account. The
/// feature the choice belongs to may be off: the value is kept anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ModChoice {
    /// Which images and videos are blurred by the BlurMedia feature: `everywhere` or `non-dm`.
    BlurMediaScope,
    /// How eagerly the PreloadOnHover feature preloads rooms: `light`, `balanced` or `aggressive`.
    PreloadOnHoverAggressiveness,
    /// The default playback speed of the PlaybackSpeed feature: `0.5`, `1`, `1.5` or `2`.
    PlaybackSpeedDefault,
    /// Whether the PlaybackSpeed feature remembers the last speed chosen: `off` or `on`.
    PlaybackSpeedRemember,
    /// The last speed chosen with PlaybackSpeed when remembering it: `0.5`, `1`, `1.5` or `2`.
    PlaybackSpeedLast,
    /// Where the UserNotes feature keeps notes: `synced` (homeserver account data) or `local`.
    UserNotesLocalOnly,
}

impl ModChoice {
    /// Every choice, in the order the UI lists them.
    pub const ALL: [ModChoice; 6] = [
        ModChoice::BlurMediaScope,
        ModChoice::PreloadOnHoverAggressiveness,
        ModChoice::PlaybackSpeedDefault,
        ModChoice::PlaybackSpeedRemember,
        ModChoice::PlaybackSpeedLast,
        ModChoice::UserNotesLocalOnly,
    ];

    /// The stable key of the choice, as stored on disk (under `choice.<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Self::BlurMediaScope => "blur-media-scope",
            Self::PreloadOnHoverAggressiveness => "preload-on-hover-aggressiveness",
            Self::PlaybackSpeedDefault => "playback-speed-default",
            Self::PlaybackSpeedRemember => "playback-speed-remember",
            Self::PlaybackSpeedLast => "playback-speed-last",
            Self::UserNotesLocalOnly => "user-notes-local-only",
        }
    }

    /// The choice with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.key() == key)
    }

    /// The value the choice has when none was stored.
    pub fn default_value(self) -> &'static str {
        match self {
            Self::BlurMediaScope => BLUR_SCOPE_EVERYWHERE,
            Self::PreloadOnHoverAggressiveness => PRELOAD_AGGRESSIVENESS_BALANCED,
            Self::PlaybackSpeedDefault => PLAYBACK_SPEED_NORMAL,
            Self::PlaybackSpeedRemember => PLAYBACK_SPEED_REMEMBER_OFF,
            Self::PlaybackSpeedLast => PLAYBACK_SPEED_NORMAL,
            Self::UserNotesLocalOnly => USER_NOTES_SYNCED,
        }
    }

    /// The values the choice accepts, the default first.
    pub fn values(self) -> &'static [&'static str] {
        match self {
            Self::BlurMediaScope => &[BLUR_SCOPE_EVERYWHERE, BLUR_SCOPE_NON_DM],
            Self::PreloadOnHoverAggressiveness => &[
                PRELOAD_AGGRESSIVENESS_BALANCED,
                PRELOAD_AGGRESSIVENESS_LIGHT,
                PRELOAD_AGGRESSIVENESS_AGGRESSIVE,
            ],
            Self::PlaybackSpeedDefault | Self::PlaybackSpeedLast => &[
                PLAYBACK_SPEED_NORMAL,
                PLAYBACK_SPEED_FAST,
                PLAYBACK_SPEED_DOUBLE,
                PLAYBACK_SPEED_HALF,
            ],
            Self::PlaybackSpeedRemember => {
                &[PLAYBACK_SPEED_REMEMBER_OFF, PLAYBACK_SPEED_REMEMBER_ON]
            }
            Self::UserNotesLocalOnly => &[USER_NOTES_SYNCED, USER_NOTES_LOCAL],
        }
    }
}

/// The presence mode the user forces from the own avatar (W10 status control). `Automatic` forces
/// nothing: the presence is the client's own. The others force Online, Away, Busy or Offline. Stored
/// per account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusMode {
    /// No forced presence.
    #[default]
    Automatic,
    /// Forced online.
    Online,
    /// Forced away.
    Away,
    /// Forced busy.
    Busy,
    /// Forced offline.
    Offline,
}

impl StatusMode {
    /// Every mode, in the order the UI lists them.
    pub const ALL: [StatusMode; 5] = [
        StatusMode::Automatic,
        StatusMode::Online,
        StatusMode::Away,
        StatusMode::Busy,
        StatusMode::Offline,
    ];

    /// The stable key of the mode, as stored on disk.
    pub fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Online => "online",
            Self::Away => "away",
            Self::Busy => "busy",
            Self::Offline => "offline",
        }
    }

    /// The mode with this key, `None` for an unknown key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.key() == key)
    }
}

/// The bundled themes: their stable IDs and names, in their first order. They are added to the
/// store on the first read of the themes, after the user's themes. They cannot be renamed, edited
/// or deleted; their enabled state and position can change.
pub const THEME_BUNDLED: [(&str, &str); 3] = [
    ("bundled:oled", "OLED"),
    ("bundled:tokyo-night", "Tokyo Night"),
    ("bundled:vibrant-glass", "Vibrant Glass"),
];
/// The largest theme in bytes: the text sent with a command, or the file fetched from a URL.
pub const THEME_MAX_BYTES: usize = 1024 * 1024;
/// The longest theme name, in characters, once trimmed.
pub const THEME_NAME_MAX_CHARS: usize = 100;

/// Whether `id` is the ID of a bundled theme.
pub fn is_bundled_theme(id: &str) -> bool {
    THEME_BUNDLED.iter().any(|(bundled, _)| *bundled == id)
}

/// The text of a theme: its JSON, or a file fetched from a URL. Its `Debug` prints the length
/// only, so a logged command or event never shows the theme.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThemeText(pub String);

impl std::fmt::Debug for ThemeText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeText")
            .field("len", &self.0.len())
            .finish()
    }
}

/// The URL of a theme file. Its `Debug` prints the host only: the path and the query stay out of
/// logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThemeUrl(pub String);

impl std::fmt::Debug for ThemeUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = url::Url::parse(&self.0)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        f.debug_struct("ThemeUrl").field("host", &host).finish()
    }
}

/// The largest background image in bytes, as sent with [`ExtrasCmd::SetThemeBackground`].
pub const THEME_IMAGE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// The format of a theme background image. The core checks that the bytes start with the
/// signature of the format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeImageFormat {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
}

/// A theme background image: the file bytes and their format. Its `Debug` prints the format and
/// the size only, never the bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeImage {
    /// The image file, as it is.
    #[serde(with = "image_bytes")]
    pub bytes: Arc<Vec<u8>>,
    /// The format the bytes are in.
    pub format: ThemeImageFormat,
}

impl std::fmt::Debug for ThemeImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeImage")
            .field("format", &self.format)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// Serde for the shared bytes of a [`ThemeImage`]: a plain byte sequence.
mod image_bytes {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// Writes the bytes as a sequence.
    pub fn serialize<S: Serializer>(
        bytes: &Arc<Vec<u8>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        bytes.as_slice().serialize(serializer)
    }

    /// Reads a sequence of bytes.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<Vec<u8>>, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(Arc::new)
    }
}

/// A theme of the account, in list order.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTheme {
    /// The stable ID: `bundled:<name>` for a bundled theme, a generated one otherwise.
    pub id: String,
    /// The name the user sees.
    pub name: String,
    /// Whether the theme is applied.
    pub enabled: bool,
    /// Whether the theme ships with the app: it cannot be renamed, edited or deleted.
    pub bundled: bool,
    /// The theme text. Empty for a bundled theme, whose content is built into the app.
    pub json: ThemeText,
    /// The absolute path of the background image file, when the theme has one. Its `Debug` does
    /// not show it.
    pub background: Option<PathBuf>,
}

impl std::fmt::Debug for StoredTheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredTheme")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("bundled", &self.bundled)
            .field("json", &self.json)
            .field("has_background", &self.background.is_some())
            .finish()
    }
}
