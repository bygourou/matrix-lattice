//! Fixtures for the user settings dialog (W6, task 6.12a): plain `lattice_core::api` data, no
//! network.

use lattice_core::api::UserId;
use lattice_core::api::rooms::{AccountNotificationSettings, NotifyMode};
use serde_json::{Value, json};
use ui::screens::user_settings::appearance::{FONT_SCALE_KEY, HIGH_CONTRAST_KEY, THEME_KEY};

/// The own user of the fixtures.
pub const USER_ID: &str = "@alice:example.org";

/// The stored appearance settings of the fixtures, by key: the defaults, or with `dark` the dark
/// look of `appearance_dark` (dark theme, high contrast, text at 125 %).
pub fn appearance_values(dark: bool) -> [(&'static str, Value); 3] {
    if dark {
        [
            (THEME_KEY, json!("dark")),
            (HIGH_CONTRAST_KEY, json!(true)),
            (FONT_SCALE_KEY, json!(1.25)),
        ]
    } else {
        [
            (THEME_KEY, json!("system")),
            (HIGH_CONTRAST_KEY, json!(false)),
            (FONT_SCALE_KEY, json!(1.0)),
        ]
    }
}

/// The own user of the fixtures.
pub fn own_user() -> UserId {
    UserId::from(USER_ID)
}

/// The account notification settings of the fixtures: every kind of setting, two keywords and
/// one address that gets email notifications.
pub fn notification_settings() -> AccountNotificationSettings {
    AccountNotificationSettings {
        direct_messages: NotifyMode::AllMessages,
        group_chats: NotifyMode::MentionsOnly,
        user_mentions: true,
        room_mentions: false,
        invites: true,
        calls: false,
        keywords: vec!["lattice".to_owned(), "release".to_owned()],
        email_addresses: vec!["alice@example.org".to_owned()],
    }
}

/// The settings of [`notification_settings`], with no address that gets email notifications.
pub fn notification_settings_no_email() -> AccountNotificationSettings {
    AccountNotificationSettings {
        email_addresses: Vec::new(),
        ..notification_settings()
    }
}
