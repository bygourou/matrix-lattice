//! Display settings the timelines and the composers read (the Preferences tab's switches): the
//! timestamp format and visibility, which membership and profile events and redactions are shown,
//! the typing line, the read receipts, the composer's send key, format, emoji suggestions, trailing
//! colon and typing notices, and the link previews. Most values come from the account settings
//! (`SettingLevel::Account`); the link previews are device settings (`SettingLevel::Device`). The
//! app keeps them and hands them to the room, thread and composer views.

use std::collections::BTreeMap;

use lattice_core::api::settings::{
    ALWAYS_SHOW_TIMESTAMPS, AUTO_REPLACE_EMOJI, AUTOPLAY_GIFS, AUTOPLAY_VIDEO, BIG_EMOJI,
    BoolSetting, CTRL_ENTER_TO_SEND, CTRL_F_FOR_SEARCH, DEVELOPER_MODE, EXPAND_CODE_BY_DEFAULT,
    INSERT_TRAILING_COLON, PROMPT_BEFORE_INVITE_UNKNOWN, SCROLL_TO_BOTTOM_ON_SEND,
    SEND_READ_RECEIPTS, SEND_TYPING_NOTIFICATIONS, SHOW_AVATAR_CHANGES, SHOW_CHAT_EFFECTS,
    SHOW_CODE_LINE_NUMBERS, SHOW_DISPLAYNAME_CHANGES, SHOW_JOIN_LEAVES, SHOW_NSFW_PUBLIC_ROOMS,
    SHOW_PILL_AVATAR, SHOW_READ_RECEIPTS, SHOW_REDACTIONS, SHOW_TYPING_NOTIFICATIONS,
    SUGGEST_EMOJI, SURROUND_WITH, SYNTAX_HIGHLIGHT_DETECTION, TWELVE_HOUR_TIMESTAMPS, URL_PREVIEWS,
    URL_PREVIEWS_E2EE, USE_COMPACT_LAYOUT, USE_MARKDOWN,
};

/// The account setting that holds the message layout, by its key.
pub const LAYOUT_KEY: &str = "layout";

/// How the messages of a timeline are drawn: the grouped layout (the default), the IRC layout
/// (one line per message, the name in a column) or the bubbles (each message in its own bubble).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageLayout {
    /// Modern: the avatars and the names of the runs of messages.
    #[default]
    Group,
    /// IRC: one line per message, the sender's name in a fixed column.
    Irc,
    /// Message bubbles: each message in a rounded bubble, our own on the right.
    Bubble,
}

impl MessageLayout {
    /// The layout a value of the `layout` setting stands for. Any other value, and an absent one,
    /// is the grouped layout.
    pub fn from_setting(value: Option<&serde_json::Value>) -> Self {
        match value.and_then(serde_json::Value::as_str) {
            Some("irc") => Self::Irc,
            Some("bubble") => Self::Bubble,
            _ => Self::Group,
        }
    }

    /// The value the `layout` setting holds for this layout.
    pub fn key(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Irc => "irc",
            Self::Bubble => "bubble",
        }
    }
}

/// The display and composer switches, one field per account or device setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayPrefs {
    /// How the messages are drawn (an account setting, see [`LAYOUT_KEY`]).
    pub layout: MessageLayout,
    /// The compact Modern layout (a device setting, see [`USE_COMPACT_LAYOUT`]). Only the Modern
    /// layout honours it.
    pub compact_layout: bool,
    /// 12-hour timestamps instead of 24-hour.
    pub twelve_hour_timestamps: bool,
    /// Every message shows its time, not only the first of a run.
    pub always_show_timestamps: bool,
    /// Join and leave events are shown.
    pub show_join_leaves: bool,
    /// Display name changes are shown.
    pub show_displayname_changes: bool,
    /// Avatar changes are shown.
    pub show_avatar_changes: bool,
    /// Removed messages get a placeholder.
    pub show_redactions: bool,
    /// The typing line is shown.
    pub show_typing_notifications: bool,
    /// Other users' read receipts are shown.
    pub show_read_receipts: bool,
    /// Our read receipts are sent (otherwise they are private).
    pub send_read_receipts: bool,
    /// Our typing notifications are sent.
    pub send_typing_notifications: bool,
    /// Ctrl+Enter sends and Enter adds a line (otherwise Enter sends).
    pub ctrl_enter_to_send: bool,
    /// New messages are Markdown (otherwise plain text).
    pub use_markdown: bool,
    /// `:` in the composer suggests emoji.
    pub suggest_emoji: bool,
    /// A mention that starts a message is followed by a colon.
    pub insert_trailing_colon: bool,
    /// Ctrl+F opens the message search of the room (otherwise the key does nothing).
    pub ctrl_f_for_search: bool,
    /// Animated GIFs play whenever they are on screen (otherwise only while hovered).
    pub autoplay_gifs: bool,
    /// Videos of the timeline play inline, muted and looping, while they are on screen (only in a
    /// build with the `video` feature; otherwise they open in the video view as before).
    pub autoplay_video: bool,
    /// Link previews are shown in unencrypted rooms (device level).
    pub url_previews: bool,
    /// Link previews are shown in encrypted rooms (device level).
    pub url_previews_e2ee: bool,
    /// An emoji-only message is drawn big.
    pub big_emoji: bool,
    /// The developer options are offered (the room menu's Developer tools entry).
    pub developer_mode: bool,
    /// A typed emoticon followed by a space or punctuation becomes its emoji (Markdown composer).
    pub auto_replace_emoji: bool,
    /// Typing a bracket, quote or markup character with a selection wraps the selection.
    pub surround_with: bool,
    /// The lines of a code block are numbered.
    pub show_code_line_numbers: bool,
    /// A code block with no language is highlighted when its first line names one (a shebang).
    pub syntax_highlight_detection: bool,
    /// Before a person is invited or messaged, their profile is looked up, and a person whose
    /// profile is not found is asked about first.
    pub prompt_before_invite_unknown: bool,
    /// The timeline jumps to the bottom when a message is sent.
    pub scroll_to_bottom_on_send: bool,
    /// NSFW rooms are listed in the room directory.
    pub show_nsfw_public_rooms: bool,
    /// Code blocks start expanded (otherwise the long ones start collapsed).
    pub expand_code_by_default: bool,
    /// User and room mentions show a small avatar at their start.
    pub show_pill_avatar: bool,
    /// A live message with an effect (confetti, snowfall...) plays it over the timeline.
    pub show_chat_effects: bool,
}

impl Default for DisplayPrefs {
    /// Each switch at the default of its setting.
    fn default() -> Self {
        Self {
            layout: MessageLayout::default(),
            compact_layout: USE_COMPACT_LAYOUT.default,
            twelve_hour_timestamps: TWELVE_HOUR_TIMESTAMPS.default,
            always_show_timestamps: ALWAYS_SHOW_TIMESTAMPS.default,
            show_join_leaves: SHOW_JOIN_LEAVES.default,
            show_displayname_changes: SHOW_DISPLAYNAME_CHANGES.default,
            show_avatar_changes: SHOW_AVATAR_CHANGES.default,
            show_redactions: SHOW_REDACTIONS.default,
            show_typing_notifications: SHOW_TYPING_NOTIFICATIONS.default,
            show_read_receipts: SHOW_READ_RECEIPTS.default,
            send_read_receipts: SEND_READ_RECEIPTS.default,
            send_typing_notifications: SEND_TYPING_NOTIFICATIONS.default,
            ctrl_enter_to_send: CTRL_ENTER_TO_SEND.default,
            use_markdown: USE_MARKDOWN.default,
            suggest_emoji: SUGGEST_EMOJI.default,
            insert_trailing_colon: INSERT_TRAILING_COLON.default,
            ctrl_f_for_search: CTRL_F_FOR_SEARCH.default,
            autoplay_gifs: AUTOPLAY_GIFS.default,
            autoplay_video: AUTOPLAY_VIDEO.default,
            url_previews: URL_PREVIEWS.default,
            url_previews_e2ee: URL_PREVIEWS_E2EE.default,
            big_emoji: BIG_EMOJI.default,
            developer_mode: DEVELOPER_MODE.default,
            auto_replace_emoji: AUTO_REPLACE_EMOJI.default,
            surround_with: SURROUND_WITH.default,
            show_code_line_numbers: SHOW_CODE_LINE_NUMBERS.default,
            syntax_highlight_detection: SYNTAX_HIGHLIGHT_DETECTION.default,
            prompt_before_invite_unknown: PROMPT_BEFORE_INVITE_UNKNOWN.default,
            scroll_to_bottom_on_send: SCROLL_TO_BOTTOM_ON_SEND.default,
            show_nsfw_public_rooms: SHOW_NSFW_PUBLIC_ROOMS.default,
            expand_code_by_default: EXPAND_CODE_BY_DEFAULT.default,
            show_pill_avatar: SHOW_PILL_AVATAR.default,
            show_chat_effects: SHOW_CHAT_EFFECTS.default,
        }
    }
}

/// The field of a switch, borrowed mutably from the prefs.
type Field = fn(&mut DisplayPrefs) -> &mut bool;

/// The account setting behind each field, by its key.
const SETTINGS: [(BoolSetting, Field); 29] = [
    (AUTOPLAY_GIFS, |p| &mut p.autoplay_gifs),
    (AUTOPLAY_VIDEO, |p| &mut p.autoplay_video),
    (TWELVE_HOUR_TIMESTAMPS, |p| &mut p.twelve_hour_timestamps),
    (ALWAYS_SHOW_TIMESTAMPS, |p| &mut p.always_show_timestamps),
    (SHOW_JOIN_LEAVES, |p| &mut p.show_join_leaves),
    (SHOW_DISPLAYNAME_CHANGES, |p| {
        &mut p.show_displayname_changes
    }),
    (SHOW_AVATAR_CHANGES, |p| &mut p.show_avatar_changes),
    (SHOW_REDACTIONS, |p| &mut p.show_redactions),
    (SHOW_TYPING_NOTIFICATIONS, |p| {
        &mut p.show_typing_notifications
    }),
    (SHOW_READ_RECEIPTS, |p| &mut p.show_read_receipts),
    (SEND_READ_RECEIPTS, |p| &mut p.send_read_receipts),
    (SEND_TYPING_NOTIFICATIONS, |p| {
        &mut p.send_typing_notifications
    }),
    (CTRL_ENTER_TO_SEND, |p| &mut p.ctrl_enter_to_send),
    (USE_MARKDOWN, |p| &mut p.use_markdown),
    (SUGGEST_EMOJI, |p| &mut p.suggest_emoji),
    (INSERT_TRAILING_COLON, |p| &mut p.insert_trailing_colon),
    (CTRL_F_FOR_SEARCH, |p| &mut p.ctrl_f_for_search),
    (BIG_EMOJI, |p| &mut p.big_emoji),
    (DEVELOPER_MODE, |p| &mut p.developer_mode),
    (AUTO_REPLACE_EMOJI, |p| &mut p.auto_replace_emoji),
    (SURROUND_WITH, |p| &mut p.surround_with),
    (SHOW_CODE_LINE_NUMBERS, |p| &mut p.show_code_line_numbers),
    (SYNTAX_HIGHLIGHT_DETECTION, |p| {
        &mut p.syntax_highlight_detection
    }),
    (PROMPT_BEFORE_INVITE_UNKNOWN, |p| {
        &mut p.prompt_before_invite_unknown
    }),
    (SCROLL_TO_BOTTOM_ON_SEND, |p| {
        &mut p.scroll_to_bottom_on_send
    }),
    (SHOW_NSFW_PUBLIC_ROOMS, |p| &mut p.show_nsfw_public_rooms),
    (EXPAND_CODE_BY_DEFAULT, |p| &mut p.expand_code_by_default),
    (SHOW_PILL_AVATAR, |p| &mut p.show_pill_avatar),
    (SHOW_CHAT_EFFECTS, |p| &mut p.show_chat_effects),
];

/// The device setting behind each field, by its key.
const DEVICE_SETTINGS: [(BoolSetting, Field); 3] = [
    (URL_PREVIEWS, |p| &mut p.url_previews),
    (URL_PREVIEWS_E2EE, |p| &mut p.url_previews_e2ee),
    (USE_COMPACT_LAYOUT, |p| &mut p.compact_layout),
];

impl DisplayPrefs {
    /// Reads every account switch from the settings of an account, on the defaults of the other
    /// fields. Absent keys take their defaults.
    pub fn from_values(values: &BTreeMap<String, serde_json::Value>) -> Self {
        let mut prefs = Self::default();
        prefs.set_account_values(values);
        prefs
    }

    /// Reads every account switch from the settings of an account. Absent keys take their defaults.
    /// The device fields (the link previews) are not touched.
    pub fn set_account_values(&mut self, values: &BTreeMap<String, serde_json::Value>) {
        for (setting, field) in SETTINGS {
            *field(self) = setting.read(values.get(setting.key));
        }
        self.layout = MessageLayout::from_setting(values.get(LAYOUT_KEY));
    }

    /// Reads the device switches (the link previews) from the settings of this device. Absent keys
    /// take their defaults. The account fields are not touched.
    pub fn from_device_values(&mut self, values: &BTreeMap<String, serde_json::Value>) {
        for (setting, field) in DEVICE_SETTINGS {
            *field(self) = setting.read(values.get(setting.key));
        }
    }

    /// Applies one changed account setting. Returns `true` when `key` is one of the account
    /// switches (the value read, the default when `value` is absent). The layout key is one of them.
    /// Other keys, the device ones included, change nothing and return `false`.
    pub fn apply(&mut self, key: &str, value: Option<&serde_json::Value>) -> bool {
        if key == LAYOUT_KEY {
            self.layout = MessageLayout::from_setting(value);
            return true;
        }
        let Some((setting, field)) = SETTINGS.iter().find(|(setting, _)| setting.key == key) else {
            return false;
        };
        *field(self) = setting.read(value);
        true
    }

    /// Applies one changed device setting. Returns `true` when `key` is one of the device switches.
    /// Other keys, the account ones included, change nothing and return `false`.
    pub fn apply_device(&mut self, key: &str, value: Option<&serde_json::Value>) -> bool {
        let Some((setting, field)) = DEVICE_SETTINGS
            .iter()
            .find(|(setting, _)| setting.key == key)
        else {
            return false;
        };
        *field(self) = setting.read(value);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_changes_field_and_reports_change() {
        let mut prefs = DisplayPrefs::default();
        assert!(prefs.apply("showJoinLeaves", Some(&serde_json::json!(false))));
        assert!(!prefs.show_join_leaves);
        assert!(prefs.apply("showJoinLeaves", None));
        assert!(prefs.show_join_leaves);
    }

    #[test]
    fn apply_ignores_unknown_key() {
        let mut prefs = DisplayPrefs::default();
        let before = prefs;
        assert!(!prefs.apply("theme", Some(&serde_json::json!("dark"))));
        assert_eq!(prefs, before);
    }

    #[test]
    fn from_values_reads_defaults_when_absent() {
        let mut values = BTreeMap::new();
        values.insert(
            "showTwelveHourTimestamps".to_owned(),
            serde_json::json!(true),
        );
        values.insert("sendReadReceipts".to_owned(), serde_json::json!(false));
        let prefs = DisplayPrefs::from_values(&values);
        assert!(prefs.twelve_hour_timestamps);
        assert!(!prefs.send_read_receipts);
        assert_eq!(prefs.show_redactions, SHOW_REDACTIONS.default);
        assert_eq!(
            prefs.send_typing_notifications,
            SEND_TYPING_NOTIFICATIONS.default
        );
        assert_eq!(prefs.always_show_timestamps, ALWAYS_SHOW_TIMESTAMPS.default);
    }

    #[test]
    fn composer_defaults_are_the_settings_defaults() {
        let prefs = DisplayPrefs::default();
        assert!(!prefs.ctrl_enter_to_send);
        assert!(prefs.use_markdown);
        assert!(prefs.suggest_emoji);
        assert!(prefs.insert_trailing_colon);
    }

    #[test]
    fn apply_changes_composer_fields() {
        let mut prefs = DisplayPrefs::default();
        assert!(prefs.apply(
            "MessageComposerInput.ctrlEnterToSend",
            Some(&serde_json::json!(true))
        ));
        assert!(prefs.ctrl_enter_to_send);
        assert!(prefs.apply(
            "MessageComposerInput.useMarkdown",
            Some(&serde_json::json!(false))
        ));
        assert!(!prefs.use_markdown);
        assert!(prefs.apply(
            "MessageComposerInput.suggestEmoji",
            Some(&serde_json::json!(false))
        ));
        assert!(!prefs.suggest_emoji);
        assert!(prefs.apply(
            "MessageComposerInput.insertTrailingColon",
            Some(&serde_json::json!(false))
        ));
        assert!(!prefs.insert_trailing_colon);
        assert!(prefs.apply("MessageComposerInput.suggestEmoji", None));
        assert!(prefs.suggest_emoji);
    }

    #[test]
    fn ctrl_f_pref_is_read_and_applied() {
        let mut prefs = DisplayPrefs::default();
        assert_eq!(prefs.ctrl_f_for_search, CTRL_F_FOR_SEARCH.default);
        assert!(prefs.apply("ctrlFForSearch", Some(&serde_json::json!(true))));
        assert!(prefs.ctrl_f_for_search);
        let mut values = BTreeMap::new();
        values.insert("ctrlFForSearch".to_owned(), serde_json::json!(false));
        assert!(!DisplayPrefs::from_values(&values).ctrl_f_for_search);
    }

    #[test]
    fn device_prefs_apply_only_url_keys() {
        let mut prefs = DisplayPrefs::default();
        assert!(prefs.apply_device("urlPreviewsEnabled", Some(&serde_json::json!(false))));
        assert!(!prefs.url_previews);
        assert!(prefs.apply_device("urlPreviewsEnabled_e2ee", Some(&serde_json::json!(true))));
        assert!(prefs.url_previews_e2ee);
        assert!(prefs.apply_device("urlPreviewsEnabled", None));
        assert!(prefs.url_previews);

        let before = prefs;
        assert!(!prefs.apply_device("showJoinLeaves", Some(&serde_json::json!(false))));
        assert!(!prefs.apply_device("enableEventIndexing", Some(&serde_json::json!(false))));
        assert_eq!(prefs, before);

        // The account keys are not device keys.
        assert!(!prefs.apply("urlPreviewsEnabled", Some(&serde_json::json!(false))));
        assert_eq!(prefs, before);
    }

    #[test]
    fn compact_layout_is_a_device_switch() {
        let mut prefs = DisplayPrefs::default();
        assert!(!prefs.compact_layout);
        assert!(prefs.apply_device(USE_COMPACT_LAYOUT.key, Some(&serde_json::json!(true))));
        assert!(prefs.compact_layout);
        assert!(prefs.apply_device(USE_COMPACT_LAYOUT.key, None));
        assert!(!prefs.compact_layout);

        // Not an account key: the account values leave it alone.
        prefs.compact_layout = true;
        assert!(!prefs.apply(USE_COMPACT_LAYOUT.key, Some(&serde_json::json!(false))));
        let mut values = BTreeMap::new();
        values.insert(USE_COMPACT_LAYOUT.key.to_owned(), serde_json::json!(false));
        prefs.set_account_values(&values);
        assert!(prefs.compact_layout);

        // The device values set it.
        let mut device = BTreeMap::new();
        device.insert(USE_COMPACT_LAYOUT.key.to_owned(), serde_json::json!(true));
        let mut fresh = DisplayPrefs::default();
        fresh.from_device_values(&device);
        assert!(fresh.compact_layout);
    }

    #[test]
    fn account_values_keep_device_fields() {
        let mut prefs = DisplayPrefs::default();
        prefs.apply_device("urlPreviewsEnabled", Some(&serde_json::json!(false)));
        prefs.apply_device("urlPreviewsEnabled_e2ee", Some(&serde_json::json!(true)));

        let mut values = BTreeMap::new();
        values.insert("showJoinLeaves".to_owned(), serde_json::json!(false));
        prefs.set_account_values(&values);
        assert!(!prefs.show_join_leaves);
        assert!(!prefs.url_previews);
        assert!(prefs.url_previews_e2ee);

        // A fresh read from the account has the device defaults, the app keeps its own.
        let read = DisplayPrefs::from_values(&values);
        assert_eq!(read.url_previews, URL_PREVIEWS.default);
        assert!(!read.show_join_leaves);

        // Device values set only the device fields.
        let mut device = BTreeMap::new();
        device.insert("urlPreviewsEnabled".to_owned(), serde_json::json!(false));
        let mut prefs = DisplayPrefs::default();
        prefs.from_device_values(&device);
        assert!(!prefs.url_previews);
        assert_eq!(prefs.url_previews_e2ee, URL_PREVIEWS_E2EE.default);
        assert_eq!(prefs.show_join_leaves, SHOW_JOIN_LEAVES.default);
    }

    #[test]
    fn new_switches_default_to_their_settings_and_apply() {
        let mut prefs = DisplayPrefs::default();
        assert_eq!(prefs.big_emoji, BIG_EMOJI.default);
        assert_eq!(prefs.developer_mode, DEVELOPER_MODE.default);
        assert_eq!(prefs.auto_replace_emoji, AUTO_REPLACE_EMOJI.default);
        assert_eq!(prefs.surround_with, SURROUND_WITH.default);
        assert_eq!(prefs.show_code_line_numbers, SHOW_CODE_LINE_NUMBERS.default);
        assert_eq!(
            prefs.scroll_to_bottom_on_send,
            SCROLL_TO_BOTTOM_ON_SEND.default
        );
        assert_eq!(prefs.show_nsfw_public_rooms, SHOW_NSFW_PUBLIC_ROOMS.default);
        assert!(prefs.apply(BIG_EMOJI.key, Some(&serde_json::json!(false))));
        assert!(!prefs.big_emoji);
        assert!(prefs.apply(DEVELOPER_MODE.key, Some(&serde_json::json!(true))));
        assert!(prefs.developer_mode);
        assert!(prefs.apply(SHOW_CODE_LINE_NUMBERS.key, Some(&serde_json::json!(false))));
        assert!(!prefs.show_code_line_numbers);
        assert!(prefs.apply(
            SCROLL_TO_BOTTOM_ON_SEND.key,
            Some(&serde_json::json!(false))
        ));
        assert!(!prefs.scroll_to_bottom_on_send);
        assert!(prefs.apply(SHOW_NSFW_PUBLIC_ROOMS.key, Some(&serde_json::json!(true))));
        assert!(prefs.show_nsfw_public_rooms);
        assert!(prefs.apply(SURROUND_WITH.key, Some(&serde_json::json!(true))));
        assert!(prefs.surround_with);
        assert!(prefs.apply(AUTO_REPLACE_EMOJI.key, Some(&serde_json::json!(true))));
        assert!(prefs.auto_replace_emoji);
    }

    #[test]
    fn syntax_detection_switch_is_read_and_applied() {
        let mut prefs = DisplayPrefs::default();
        assert_eq!(
            prefs.syntax_highlight_detection,
            SYNTAX_HIGHLIGHT_DETECTION.default
        );
        assert!(prefs.apply(
            SYNTAX_HIGHLIGHT_DETECTION.key,
            Some(&serde_json::json!(true))
        ));
        assert!(prefs.syntax_highlight_detection);
        let mut values = BTreeMap::new();
        values.insert(
            SYNTAX_HIGHLIGHT_DETECTION.key.to_owned(),
            serde_json::json!(false),
        );
        assert!(!DisplayPrefs::from_values(&values).syntax_highlight_detection);
    }

    #[test]
    fn invite_prompt_switch_defaults_on_and_is_read_and_applied() {
        let mut prefs = DisplayPrefs::default();
        assert!(prefs.prompt_before_invite_unknown);
        assert!(prefs.apply(
            PROMPT_BEFORE_INVITE_UNKNOWN.key,
            Some(&serde_json::json!(false))
        ));
        assert!(!prefs.prompt_before_invite_unknown);
        let mut values = BTreeMap::new();
        values.insert(
            PROMPT_BEFORE_INVITE_UNKNOWN.key.to_owned(),
            serde_json::json!(false),
        );
        assert!(!DisplayPrefs::from_values(&values).prompt_before_invite_unknown);
        assert!(DisplayPrefs::from_values(&BTreeMap::new()).prompt_before_invite_unknown);
    }

    #[test]
    fn code_and_pill_avatar_switches_are_read_and_applied() {
        let mut prefs = DisplayPrefs::default();
        assert!(!prefs.expand_code_by_default);
        assert!(prefs.show_pill_avatar);
        assert!(prefs.apply(EXPAND_CODE_BY_DEFAULT.key, Some(&serde_json::json!(true))));
        assert!(prefs.expand_code_by_default);
        assert!(prefs.apply(SHOW_PILL_AVATAR.key, Some(&serde_json::json!(false))));
        assert!(!prefs.show_pill_avatar);
        assert!(prefs.apply(SHOW_PILL_AVATAR.key, None));
        assert!(prefs.show_pill_avatar);

        let mut values = BTreeMap::new();
        values.insert(
            EXPAND_CODE_BY_DEFAULT.key.to_owned(),
            serde_json::json!(true),
        );
        values.insert(SHOW_PILL_AVATAR.key.to_owned(), serde_json::json!(false));
        let read = DisplayPrefs::from_values(&values);
        assert!(read.expand_code_by_default);
        assert!(!read.show_pill_avatar);
    }

    #[test]
    fn chat_effects_switch_is_read_and_applied() {
        let mut prefs = DisplayPrefs::default();
        assert_eq!(prefs.show_chat_effects, SHOW_CHAT_EFFECTS.default);
        assert!(prefs.apply(SHOW_CHAT_EFFECTS.key, Some(&serde_json::json!(false))));
        assert!(!prefs.show_chat_effects);
        assert!(prefs.apply(SHOW_CHAT_EFFECTS.key, None));
        assert_eq!(prefs.show_chat_effects, SHOW_CHAT_EFFECTS.default);
        let mut values = BTreeMap::new();
        values.insert(SHOW_CHAT_EFFECTS.key.to_owned(), serde_json::json!(false));
        assert!(!DisplayPrefs::from_values(&values).show_chat_effects);
    }

    #[test]
    fn message_layout_parses_the_three_values() {
        assert_eq!(
            MessageLayout::from_setting(Some(&serde_json::json!("group"))),
            MessageLayout::Group
        );
        assert_eq!(
            MessageLayout::from_setting(Some(&serde_json::json!("irc"))),
            MessageLayout::Irc
        );
        assert_eq!(
            MessageLayout::from_setting(Some(&serde_json::json!("bubble"))),
            MessageLayout::Bubble
        );
    }

    #[test]
    fn message_layout_unknown_or_absent_is_group() {
        assert_eq!(MessageLayout::from_setting(None), MessageLayout::Group);
        assert_eq!(
            MessageLayout::from_setting(Some(&serde_json::json!("compact"))),
            MessageLayout::Group
        );
        assert_eq!(
            MessageLayout::from_setting(Some(&serde_json::json!(true))),
            MessageLayout::Group
        );
        assert_eq!(MessageLayout::default(), MessageLayout::Group);
    }

    #[test]
    fn message_layout_key_round_trips_through_from_setting() {
        for layout in [
            MessageLayout::Group,
            MessageLayout::Irc,
            MessageLayout::Bubble,
        ] {
            let value = serde_json::json!(layout.key());
            assert_eq!(MessageLayout::from_setting(Some(&value)), layout);
        }
    }

    #[test]
    fn layout_is_read_from_the_account_and_applied() {
        let mut values = BTreeMap::new();
        values.insert(LAYOUT_KEY.to_owned(), serde_json::json!("irc"));
        assert_eq!(
            DisplayPrefs::from_values(&values).layout,
            MessageLayout::Irc
        );
        assert_eq!(
            DisplayPrefs::from_values(&BTreeMap::new()).layout,
            MessageLayout::Group
        );

        let mut prefs = DisplayPrefs::default();
        assert!(prefs.apply(LAYOUT_KEY, Some(&serde_json::json!("bubble"))));
        assert_eq!(prefs.layout, MessageLayout::Bubble);
        assert!(prefs.apply(LAYOUT_KEY, None));
        assert_eq!(prefs.layout, MessageLayout::Group);

        // The layout is an account key, not a device one.
        assert!(!prefs.apply_device(LAYOUT_KEY, Some(&serde_json::json!("irc"))));
        assert_eq!(prefs.layout, MessageLayout::Group);
    }

    #[test]
    fn account_values_set_the_layout() {
        let mut prefs = DisplayPrefs::default();
        let mut values = BTreeMap::new();
        values.insert(LAYOUT_KEY.to_owned(), serde_json::json!("bubble"));
        prefs.set_account_values(&values);
        assert_eq!(prefs.layout, MessageLayout::Bubble);
        prefs.set_account_values(&BTreeMap::new());
        assert_eq!(prefs.layout, MessageLayout::Group);
    }

    #[test]
    fn from_values_reads_composer_fields() {
        let mut values = BTreeMap::new();
        values.insert(
            "MessageComposerInput.ctrlEnterToSend".to_owned(),
            serde_json::json!(true),
        );
        values.insert(
            "MessageComposerInput.useMarkdown".to_owned(),
            serde_json::json!(false),
        );
        let prefs = DisplayPrefs::from_values(&values);
        assert!(prefs.ctrl_enter_to_send);
        assert!(!prefs.use_markdown);
        assert_eq!(prefs.suggest_emoji, SUGGEST_EMOJI.default);
        assert_eq!(prefs.insert_trailing_colon, INSERT_TRAILING_COLON.default);
    }
}
