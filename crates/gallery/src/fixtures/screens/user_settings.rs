//! Fixtures for the user settings dialog (W6, task 6.12a): plain `lattice_core::api` data, no
//! network.

use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::rooms::{AccountNotificationSettings, NotifyMode};
use lattice_core::api::session::{Threepid, ThreepidMedium};
use lattice_core::api::{MxcUri, UserId};
use serde_json::{Value, json};
use ui::screens::user_settings::appearance::{FONT_SCALE_KEY, HIGH_CONTRAST_KEY, THEME_KEY};

/// The own user of the fixtures.
pub const USER_ID: &str = "@alice:example.org";

/// The display name of the own user of the fixtures.
pub const DISPLAY_NAME: &str = "Alice";

/// The email address of the own user of the fixtures.
pub const EMAIL: &str = "alice@example.org";

/// A display name long enough to wrap in the tab (`account_long`).
pub const LONG_DISPLAY_NAME: &str = "Alice Marguerite Wilhelmina Featherstonehaugh-Montgomery";

/// The picture of the own user of the fixtures.
pub fn avatar() -> MxcUri {
    MxcUri::from("mxc://example.org/alice")
}

/// The third-party IDs of the own user of the fixtures: an address and a phone number.
pub fn threepids() -> Vec<Threepid> {
    vec![
        Threepid {
            medium: ThreepidMedium::Email,
            address: EMAIL.to_owned(),
        },
        Threepid {
            medium: ThreepidMedium::Msisdn,
            address: "33612345678".to_owned(),
        },
    ]
}

/// Twelve email addresses of the own user, for the long list of `account_long`.
pub fn many_threepids() -> Vec<Threepid> {
    (1..=12)
        .map(|index| Threepid {
            medium: ThreepidMedium::Email,
            address: format!("alice{index}@example.org"),
        })
        .collect()
}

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

/// The crypto state of the own user: cross-signing set up, with the given device verification,
/// key backup and recovery.
pub fn crypto(
    device: DeviceVerification,
    recovery: RecoveryStatus,
    backup: BackupStatus,
) -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup,
        recovery,
    }
}

/// The crypto state of an account without cross-signing: the device is not verified, and recovery
/// and key backup are off.
pub fn crypto_not_set_up() -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::NotSetUp,
        device: DeviceVerification::Unverified,
        backup: BackupStatus::Disabled,
        recovery: RecoveryStatus::Disabled,
    }
}

/// The users the own user ignores, sorted by user ID, for the Security & Privacy tab.
pub fn ignored_users() -> Vec<UserId> {
    vec![
        UserId::from("@bob:example.org"),
        UserId::from("@carol:example.org"),
        UserId::from("@spam-bot:matrix.example"),
    ]
}

/// Twelve ignored users, for the long list of `security_long`.
pub fn many_ignored_users() -> Vec<UserId> {
    (1..=12)
        .map(|index| UserId::from(format!("@user{index}:example.org")))
        .collect()
}
