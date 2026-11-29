//! Fixtures for the shell page (W6): plain `lattice_core::api` data, no network.

use lattice_core::api::UserId;
use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::rooms::SyncStatus;
use ui::app::accounts::{AccountKey, AccountSummary};

/// The accounts of the account switcher in the named fixture: `user_menu_accounts` has three, the
/// one shown (checked, no dot), one with unread messages, and one with a highlight. Every other
/// fixture has none.
pub fn accounts(fixture: &str) -> Vec<AccountSummary> {
    if fixture != "user_menu_accounts" {
        return Vec::new();
    }
    let account = |key: u64, user: &str, name: &str, unread: u32, highlight: bool, active: bool| {
        AccountSummary {
            key: AccountKey(key),
            user: Some(UserId::from(user.to_owned())),
            name: Some(name.to_owned()),
            avatar: None,
            unread,
            highlight,
            active,
            switch_allowed: !active,
        }
    };
    vec![
        account(0, "@em:example.org", "Em", 0, false, true),
        account(1, "@bob:example.org", "Bob", 2, false, false),
        account(2, "@work:example.org", "Work", 1, true, false),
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

/// The crypto state of the named fixture. `verify` has this device unverified, `recovery`
/// has recovery disabled, every other fixture is fully set up.
pub fn crypto(fixture: &str) -> CryptoStatus {
    let (device, recovery) = match fixture {
        "verify" => (DeviceVerification::Unverified, RecoveryStatus::Enabled),
        "recovery" => (DeviceVerification::Verified, RecoveryStatus::Disabled),
        _ => (DeviceVerification::Verified, RecoveryStatus::Enabled),
    };
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup: BackupStatus::Enabled,
        recovery,
    }
}
