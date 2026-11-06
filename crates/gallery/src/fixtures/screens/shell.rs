//! Fixtures for the shell page (W6): plain `lattice_core::api` data, no network.

use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::rooms::SyncStatus;

/// The sync state of the named fixture: `offline` is offline, `error` failed and is retried,
/// every other fixture is running.
pub fn sync(fixture: &str) -> SyncStatus {
    match fixture {
        "offline" => SyncStatus::Offline,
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
