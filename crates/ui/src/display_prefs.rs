//! Account display settings the timelines and the composers read (the Preferences tab's
//! switches): the timestamp format and visibility, which membership and profile events and
//! redactions are shown, the typing line, the read receipts, and the composer's send key, format,
//! emoji suggestions, trailing colon and typing notices. The values come from the account
//! settings (`SettingLevel::Account`) and are kept by the app, which hands them to the room,
//! thread and composer views.

use std::collections::BTreeMap;

use lattice_core::api::settings::{
    ALWAYS_SHOW_TIMESTAMPS, BoolSetting, CTRL_ENTER_TO_SEND, CTRL_F_FOR_SEARCH,
    INSERT_TRAILING_COLON, SEND_READ_RECEIPTS, SEND_TYPING_NOTIFICATIONS, SHOW_AVATAR_CHANGES,
    SHOW_DISPLAYNAME_CHANGES, SHOW_JOIN_LEAVES, SHOW_READ_RECEIPTS, SHOW_REDACTIONS,
    SHOW_TYPING_NOTIFICATIONS, SUGGEST_EMOJI, TWELVE_HOUR_TIMESTAMPS, USE_MARKDOWN,
};

/// The display and composer switches, one field per account setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayPrefs {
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
}

impl Default for DisplayPrefs {
    /// Each switch at the default of its setting.
    fn default() -> Self {
        Self {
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
        }
    }
}

/// The field of a switch, borrowed mutably from the prefs.
type Field = fn(&mut DisplayPrefs) -> &mut bool;

/// The setting behind each field, by its key.
const SETTINGS: [(BoolSetting, Field); 15] = [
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
];

impl DisplayPrefs {
    /// Reads every switch from the settings of an account. Absent keys take their defaults.
    pub fn from_values(values: &BTreeMap<String, serde_json::Value>) -> Self {
        let mut prefs = Self::default();
        for (setting, field) in SETTINGS {
            *field(&mut prefs) = setting.read(values.get(setting.key));
        }
        prefs
    }

    /// Applies one changed setting. Returns `true` when `key` is one of the switches (the value
    /// read, the default when `value` is absent). Other keys change nothing and return `false`.
    pub fn apply(&mut self, key: &str, value: Option<&serde_json::Value>) -> bool {
        let Some((setting, field)) = SETTINGS.iter().find(|(setting, _)| setting.key == key) else {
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
