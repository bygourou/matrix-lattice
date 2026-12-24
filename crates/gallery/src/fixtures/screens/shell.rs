//! Fixtures for the shell page (W6): plain `core_api` data, no network.

use core_api::UserId;
use core_api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use core_api::rooms::SyncStatus;
use ui::app::accounts::{AccountKey, AccountSummary};

/// The very long user ID of the `user_menu_long` fixture (the own user and the first account).
pub const LONG_USER_ID: &str = "@someone-with-a-very-long-local-part:examples.co.uk:8448";
/// A long server name shown as a user ID of the `user_menu_long` fixture.
pub const LONG_SERVER_ID: &str =
    "@another-account-with-an-even-longer-user-id:very-long-homeserver-subdomain.example.org";
/// The very long display name of the `user_menu_long` fixture: it has to wrap.
pub const LONG_NAME: &str = "Jérémy with a very long display name that has to wrap inside the account menu without ever running past its right edge";
/// A long descriptive label like a menu status entry: it has to wrap too.
pub const LONG_STATUS: &str =
    "Invisibility off — click to turn it on and hide your read receipts and typing notices";

/// The own user and display name of the named fixture: `user_menu_long` has the very long ones.
pub fn own(fixture: &str) -> (&'static str, Option<&'static str>) {
    if fixture == "user_menu_long" {
        (LONG_USER_ID, Some(LONG_NAME))
    } else {
        ("@em:example.org", Some("Em"))
    }
}

/// The accounts of the account switcher in the named fixture: `user_menu_accounts` has three, the
/// one shown (checked, no dot), one with unread messages, and one with a highlight;
/// `user_menu_long` has very long user IDs and display names (and one account without a display
/// name, whose user ID is the label). Every other fixture has none.
pub fn accounts(fixture: &str) -> Vec<AccountSummary> {
    if fixture != "user_menu_accounts" && fixture != "user_menu_long" {
        return Vec::new();
    }
    let account =
        |key: u64, user: &str, name: Option<&str>, unread: u32, highlight: bool, active: bool| {
            AccountSummary {
                key: AccountKey(key),
                user: Some(UserId::from(user.to_owned())),
                name: name.map(str::to_owned),
                avatar: None,
                unread,
                highlight,
                active,
                switch_allowed: !active,
            }
        };
    if fixture == "user_menu_long" {
        return vec![
            account(0, LONG_USER_ID, Some(LONG_NAME), 0, false, true),
            account(1, LONG_SERVER_ID, Some("Bob"), 2, false, false),
            account(2, LONG_SERVER_ID, None, 1, true, false),
        ];
    }
    vec![
        account(0, "@em:example.org", Some("Em"), 0, false, true),
        account(1, "@bob:example.org", Some("Bob"), 2, false, false),
        account(2, "@work:example.org", Some("Work"), 1, true, false),
    ]
}

/// The sync state of the named fixture: `offline` is offline, `error` failed and is retried,
/// `stalled` runs but the server stopped answering, `connecting` waits for the first answer,
/// every other fixture is running.
pub fn sync(fixture: &str) -> SyncStatus {
    match fixture {
        "offline" => SyncStatus::Offline,
        "stalled" => SyncStatus::Stalled,
        "connecting" => SyncStatus::Connecting,
        "error" => SyncStatus::Error {
            message: "sync failed: 500 from the server".to_owned(),
            retry_in_ms: Some(5_000),
        },
        _ => SyncStatus::Running,
    }
}

/// The crypto state of the named fixture. `verify` and `verify_toasts` have this device
/// unverified, `recovery` has recovery disabled, `enter_key` has recovery incomplete, every other
/// fixture is fully set up.
pub fn crypto(fixture: &str) -> CryptoStatus {
    let (device, recovery) = match fixture {
        "verify" | "verify_toasts" => (DeviceVerification::Unverified, RecoveryStatus::Enabled),
        "recovery" => (DeviceVerification::Verified, RecoveryStatus::Disabled),
        "enter_key" => (DeviceVerification::Verified, RecoveryStatus::Incomplete),
        _ => (DeviceVerification::Verified, RecoveryStatus::Enabled),
    };
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup: BackupStatus::Enabled,
        recovery,
    }
}
