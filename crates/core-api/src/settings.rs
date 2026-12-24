//! Settings contract: config.json and synced account settings (W7). Owned by one workstream; append-only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{RequestId, RoomId};

/// Device-level boolean, default `false`: share room keys only with cross-signed devices
/// (MSC4153). Read when the client is built, so a change applies on the next login or start.
pub const EXCLUDE_INSECURE_DEVICES: &str = "feature_exclude_insecure_devices";

/// Device-level boolean, default `false`: keep an offline dehydrated device on the homeserver
/// (MSC3814) that receives the room keys sent while this client is away. Lattice's own key. The
/// device starts only after a recovery key entry (restore, enable, change of key), never at
/// launch. Turning it off deletes the device; turning it on takes effect at the next key entry.
pub const DEHYDRATED_DEVICES: &str = "feature_dehydrated_devices";

/// Device-level boolean, default `true`: keep a local search index of encrypted rooms (element-web's
/// key). The UI sends `SearchCmd::SetIndexing` with it after each login and on each change.
pub const EVENT_INDEXING: &str = "enableEventIndexing";

/// A boolean setting; each const's doc says its level (Account unless stated). Keys are
/// element-web's, so the account values sync with Element through the `im.vector.web.settings`
/// account data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolSetting {
    /// Setting name.
    pub key: &'static str,
    /// The value while the key is absent.
    pub default: bool,
}

impl BoolSetting {
    /// Reads a stored value; absent or not a boolean → the default.
    pub fn read(self, value: Option<&serde_json::Value>) -> bool {
        value
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self.default)
    }
}

/// Builds a [`BoolSetting`] constant.
macro_rules! bool_settings {
    ($($(#[$doc:meta])* $name:ident = $key:literal, $default:literal;)*) => {
        $($(#[$doc])* pub const $name: BoolSetting = BoolSetting { key: $key, default: $default };)*
    };
}

bool_settings! {
    /// Home shows every room, also those in a space.
    ALL_ROOMS_IN_HOME = "Spaces.allRoomsInHome", false;
    /// Ctrl+F searches the room timeline.
    CTRL_F_FOR_SEARCH = "ctrlFForSearch", false;
    /// Send read receipts.
    SEND_READ_RECEIPTS = "sendReadReceipts", true;
    /// Send typing notifications.
    SEND_TYPING_NOTIFICATIONS = "sendTypingNotifications", true;
    /// Replace plain-text emoticons with emoji.
    AUTO_REPLACE_EMOJI = "MessageComposerInput.autoReplaceEmoji", false;
    /// Format messages as Markdown.
    USE_MARKDOWN = "MessageComposerInput.useMarkdown", true;
    /// Suggest emoji while typing.
    SUGGEST_EMOJI = "MessageComposerInput.suggestEmoji", true;
    /// Ctrl+Enter sends, Enter adds a line.
    CTRL_ENTER_TO_SEND = "MessageComposerInput.ctrlEnterToSend", false;
    /// Typing a bracket or quote with a selection surrounds it.
    SURROUND_WITH = "MessageComposerInput.surroundWith", false;
    /// Show the stickers button.
    SHOW_STICKERS_BUTTON = "MessageComposerInput.showStickersButton", true;
    /// Add a colon after a mention at the start of a message.
    INSERT_TRAILING_COLON = "MessageComposerInput.insertTrailingColon", true;
    /// 12-hour timestamps (2:30pm).
    TWELVE_HOUR_TIMESTAMPS = "showTwelveHourTimestamps", false;
    /// Show every message's timestamp, not only on hover.
    ALWAYS_SHOW_TIMESTAMPS = "alwaysShowTimestamps", false;
    /// Detect the language of code blocks for highlighting.
    SYNTAX_HIGHLIGHT_DETECTION = "enableSyntaxHighlightLanguageDetection", false;
    /// Expand code blocks by default.
    EXPAND_CODE_BY_DEFAULT = "expandCodeByDefault", false;
    /// Show line numbers in code blocks.
    SHOW_CODE_LINE_NUMBERS = "showCodeLineNumbers", true;
    /// Autoplay GIFs.
    AUTOPLAY_GIFS = "autoplayGifs", false;
    /// Autoplay videos.
    AUTOPLAY_VIDEO = "autoplayVideo", false;
    /// Show who is typing.
    SHOW_TYPING_NOTIFICATIONS = "showTypingNotifications", true;
    /// Show a placeholder for removed messages.
    SHOW_REDACTIONS = "showRedactions", true;
    /// Show other users' read receipts.
    SHOW_READ_RECEIPTS = "showReadReceipts", true;
    /// Show join and leave events.
    SHOW_JOIN_LEAVES = "showJoinLeaves", true;
    /// Show display name changes.
    SHOW_DISPLAYNAME_CHANGES = "showDisplaynameChanges", true;
    /// Show chat effects (confetti…).
    SHOW_CHAT_EFFECTS = "showChatEffects", true;
    /// Show avatar changes.
    SHOW_AVATAR_CHANGES = "showAvatarChanges", true;
    /// Show avatars in mention pills.
    SHOW_PILL_AVATAR = "Pill.shouldShowPillAvatar", true;
    /// Show emoji-only messages big.
    BIG_EMOJI = "TextualBody.enableBigEmoji", true;
    /// Jump to the bottom of the timeline after sending.
    SCROLL_TO_BOTTOM_ON_SEND = "scrollToBottomOnMessageSent", true;
    /// Show senders with their current name and avatar, not those at the time.
    USE_ONLY_CURRENT_PROFILES = "useOnlyCurrentProfiles", true;
    /// Show NSFW rooms in the room directory.
    SHOW_NSFW_PUBLIC_ROOMS = "SpotlightSearch.showNsfwPublicRooms", false;
    /// Ask before inviting user IDs that look invalid.
    PROMPT_BEFORE_INVITE_UNKNOWN = "promptBeforeInviteUnknownUsers", true;
    /// Developer mode: the developer options of the app (the Labs tab).
    DEVELOPER_MODE = "developerMode", false;
    /// Device level: show the hidden events in the timeline (the Labs tab's "Show hidden events in
    /// timeline", element-web's key).
    SHOW_HIDDEN_EVENTS = "showHiddenEventsInTimeline", false;
    /// Device level, as in Element: show link previews in unencrypted rooms.
    URL_PREVIEWS = "urlPreviewsEnabled", true;
    /// Device level, as in Element: show link previews in encrypted rooms.
    URL_PREVIEWS_E2EE = "urlPreviewsEnabled_e2ee", false;
    /// Device level: start with the window hidden. Lattice's own key (Element Desktop only has the
    /// `--hidden` argument). Read before the window opens, so a change applies on the next start.
    START_MINIMISED = "Lattice.startMinimised", false;
    /// Device level, Element's key: the compact Modern layout (tighter rows, smaller avatars, the
    /// time on the name line). Only the Modern layout uses it.
    USE_COMPACT_LAYOUT = "useCompactLayout", false;
    /// Device level, Element's key: render the whole app with the system font named by
    /// [`SYSTEM_FONT`]. Read before the window opens, so a change applies on the next start.
    USE_SYSTEM_FONT = "useSystemFont", false;
    /// Device level, Element's key: show the tray icon and hide the window to it on close.
    MINIMISE_TO_TRAY = "Electron.showTrayIcon", true;
    /// Device level, Element's key: render with the GPU. Read before the window opens, so a change
    /// applies on the next start.
    HARDWARE_ACCELERATION = "Electron.enableHardwareAcceleration", true;
    /// Device level: underline the misspelled words in the composer. Lattice's own key (Element
    /// keeps it in Electron's session).
    SPELL_CHECK = "Lattice.spellCheck", true;
    /// Device level: list Lattice in the desktop's app menu (Linux, raw binary or AppImage only:
    /// packages ship their own entry). Lattice's own key. Off removes the entry it wrote.
    APP_MENU_ENTRY = "Lattice.appMenuEntry", true;
}

/// Device-level array of dictionary tags (`["en_US", "fr_FR"]`): the spellcheck languages.
/// Lattice's own key; absent means the languages of the system locale.
pub const SPELL_CHECK_LANGUAGES: &str = "Lattice.spellCheckLanguages";

/// Device-level strings, element-web's keys: the chosen microphone, speaker and camera (the
/// device ID the OS layer listed). Absent or empty means the system default.
pub const AUDIO_INPUT_DEVICE: &str = "webrtc_audioinput";
/// See [`AUDIO_INPUT_DEVICE`].
pub const AUDIO_OUTPUT_DEVICE: &str = "webrtc_audiooutput";
/// See [`AUDIO_INPUT_DEVICE`].
pub const VIDEO_INPUT_DEVICE: &str = "webrtc_videoinput";

/// Device-level string: the proxy URL every Matrix connection goes through (`http://`,
/// `https://`, `socks5://` or `socks5h://`). Lattice's own key. Absent or empty means no proxy. Applied at start, restart to
/// change.
pub const PROXY_URL: &str = "Lattice.proxyUrl";

/// Device-level string, element-web's key: the system font family the app renders with when
/// [`USE_SYSTEM_FONT`] is on. Absent or empty means the bundled font. Read before the window opens.
pub const SYSTEM_FONT: &str = "systemFont";

/// Device-level string, element-web's key: the UI language (a BCP-47 tag such as "fr", "pt-BR").
/// Absent means the system language.
pub const LANGUAGE: &str = "language";

/// A proxy setting that cannot be used. The messages never show the URL: it may hold a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProxyError {
    /// The text is not a URL.
    #[error("the proxy is not a valid URL")]
    Invalid,
    /// The scheme is not one this build supports.
    #[error("the proxy scheme `{0}` is not supported, use http, https, socks5 or socks5h")]
    Scheme(String),
}

/// The pure part of the proxy rule, shared by core and the settings screen. `http`, `https`,
/// `socks5` (host names resolved locally) and `socks5h` (resolved by the proxy) are accepted: the
/// workspace reqwest has the `socks` feature, and matrix-sdk shares that reqwest. Core also runs
/// the SDK's own parser on top of this check before it uses the proxy.
pub fn check_proxy_url(url: &str) -> Result<(), ProxyError> {
    let parsed = url::Url::parse(url).map_err(|_| ProxyError::Invalid)?;
    match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => Ok(()),
        other => Err(ProxyError::Scheme(other.to_owned())),
    }
}

/// Where a setting is stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingLevel {
    /// This device only, persisted in the local settings file.
    Device,
    /// The account, synced through the `im.vector.web.settings` account data.
    Account,
    /// One room, identified by its ID.
    Room(RoomId),
}

/// Commands for the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsCmd {
    /// Health check: the area handler answers [`SettingsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Reads one setting: answers [`SettingsEvt::Value`].
    Get {
        /// Echoed back in the answer.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to read from.
        level: SettingLevel,
    },
    /// Writes one setting. Emits [`SettingsEvt::Changed`] when the value changes, then
    /// [`SettingsEvt::Done`] with the same request, even when nothing changed. A failure
    /// emits `Event::Error` with the request instead of `Done`.
    Set {
        /// Correlates the command with its errors.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to write to.
        level: SettingLevel,
        /// New value.
        value: serde_json::Value,
    },
    /// Removes one setting. Emits [`SettingsEvt::Changed`] when it was present, then
    /// [`SettingsEvt::Done`] with the same request, even when the key was absent. A failure
    /// emits `Event::Error` with the request instead of `Done`.
    Unset {
        /// Correlates the command with its errors.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level to remove from.
        level: SettingLevel,
    },
    /// Reads every setting of a level: answers [`SettingsEvt::All`].
    GetAll {
        /// Echoed back in the answer.
        request: RequestId,
        /// Level to read from.
        level: SettingLevel,
    },
    /// Reads Element's invite rules ("who can invite me"): answers [`SettingsEvt::InviteRules`].
    GetInviteRules {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Blocks every invite (`block: true`) or allows them again. Emits
    /// [`SettingsEvt::InviteRulesChanged`] when the state changes, then [`SettingsEvt::Done`]
    /// with the same request, even when nothing changed. Fails with `Event::Error` when the
    /// server supports no invite rule.
    SetInviteRulesBlockAll {
        /// Correlates the command with its errors.
        request: RequestId,
        /// Whether every invite is blocked.
        block: bool,
    },
    /// Reads the recently viewed rooms (`im.vector.setting.breadcrumbs`, Element's Spotlight
    /// breadcrumbs), newest first, at most 20. Answers [`SettingsEvt::Breadcrumbs`]; a failed
    /// read answers `Event::Error`.
    GetBreadcrumbs {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Records a room as the most recently viewed. The core writes the account data
    /// `im.vector.setting.breadcrumbs` after a debounce, at most once per interval, keeping the
    /// 20 newest room IDs and skipping writes when the list does not change.
    RecordRecentlyViewed {
        /// The room the user opened.
        room: RoomId,
    },
}

/// Events from the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsEvt {
    /// Answer to [`SettingsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`SettingsCmd::Get`].
    Value {
        /// The request being answered.
        request: RequestId,
        /// Setting name.
        key: String,
        /// Level it was read from.
        level: SettingLevel,
        /// The value, or `None` when the key is absent.
        value: Option<serde_json::Value>,
    },
    /// Answer to [`SettingsCmd::GetAll`].
    All {
        /// The request being answered.
        request: RequestId,
        /// Level it was read from.
        level: SettingLevel,
        /// Every setting of that level, by name.
        values: BTreeMap<String, serde_json::Value>,
    },
    /// A setting changed, after a [`SettingsCmd::Set`] or [`SettingsCmd::Unset`], before
    /// their [`SettingsEvt::Done`]. Never sent for a write that changes nothing.
    Changed {
        /// Setting name.
        key: String,
        /// Level it changed on.
        level: SettingLevel,
        /// The new value, or `None` when the setting was removed.
        value: Option<serde_json::Value>,
    },
    /// Answer to [`SettingsCmd::Set`], [`SettingsCmd::Unset`] and
    /// [`SettingsCmd::SetInviteRulesBlockAll`], sent after any `Changed`.
    /// Sent also when nothing changed.
    Done {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`SettingsCmd::GetInviteRules`].
    InviteRules {
        /// The request being answered.
        request: RequestId,
        /// Whether the server supports an invite rule. When `false`, the switch is disabled.
        supported: bool,
        /// Whether every invite is blocked.
        block_all: bool,
    },
    /// Every invite was blocked or allowed: by a write, or by another device (sync). Never sent
    /// for a value the UI already has.
    InviteRulesChanged {
        /// Whether every invite is blocked now.
        block_all: bool,
    },
    /// Answer to [`SettingsCmd::GetBreadcrumbs`].
    Breadcrumbs {
        /// The request being answered.
        request: RequestId,
        /// The recently viewed room IDs, newest first.
        rooms: Vec<RoomId>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_setting_reads_value_or_default() {
        assert!(SEND_READ_RECEIPTS.read(None));
        assert!(!SEND_READ_RECEIPTS.read(Some(&serde_json::json!(false))));
        assert!(ALL_ROOMS_IN_HOME.read(Some(&serde_json::json!(true))));
        assert!(!ALL_ROOMS_IN_HOME.read(Some(&serde_json::json!("yes"))));
    }

    #[test]
    fn system_font_is_elements_device_keys_off_and_empty_by_default() {
        assert_eq!(USE_SYSTEM_FONT.key, "useSystemFont");
        assert!(!USE_SYSTEM_FONT.read(None));
        assert!(USE_SYSTEM_FONT.read(Some(&serde_json::json!(true))));
        assert_eq!(SYSTEM_FONT, "systemFont");
    }

    #[test]
    fn compact_layout_is_elements_device_key_off_by_default() {
        assert_eq!(USE_COMPACT_LAYOUT.key, "useCompactLayout");
        assert!(!USE_COMPACT_LAYOUT.read(None));
        assert!(USE_COMPACT_LAYOUT.read(Some(&serde_json::json!(true))));
        assert!(!USE_COMPACT_LAYOUT.read(Some(&serde_json::json!("yes"))));
    }
}
