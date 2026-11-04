//! Own crypto state for the banners (4.1): cross-signing, this device, key backup and recovery.
//! One watcher task per process: a new `WatchStatus` aborts the previous one.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use futures_util::stream::{StreamExt, select_all};
use matrix_sdk::Client;
use matrix_sdk::encryption::backups::BackupState;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::encryption::{CrossSigningStatus as SdkCrossSigning, VerificationState};
use tokio::task::AbortHandle;

use crate::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use crate::api::{CryptoEvt, Event};
use crate::ctx::CoreCtx;

/// Period of the cross-signing re-read (it has no SDK stream).
const CROSS_SIGNING_RECHECK: Duration = Duration::from_secs(30);

/// The running watcher, so that the next `WatchStatus` can stop it.
static WATCHER: OnceLock<Mutex<Option<AbortHandle>>> = OnceLock::new();

/// Handles `CryptoCmd::WatchStatus`: starts the watcher and returns at once.
pub(super) async fn watch(ctx: &CoreCtx) {
    let task = tokio::spawn(run(ctx.clone()));
    let previous = WATCHER
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(task.abort_handle());
    if let Some(previous) = previous {
        previous.abort();
    }
}

/// Waits for a client, watches it until the client is cleared or replaced, then ends.
/// The UI sends `WatchStatus` again after the next login or restore.
async fn run(ctx: CoreCtx) {
    let mut changes = ctx.client_changes();
    let client = loop {
        let current = changes.borrow_and_update().clone();
        if let Some(client) = current {
            break client;
        }
        if changes.changed().await.is_err() {
            return;
        }
    };
    let encryption = client.encryption();
    // Every stream is only a trigger: the status is re-read in full on each signal.
    // A `Lagged` error also triggers a re-read, so no change is lost.
    let mut triggers = select_all([
        encryption.verification_state().map(|_| ()).boxed(),
        encryption.recovery().state_stream().map(|_| ()).boxed(),
        encryption.backups().state_stream().map(|_| ()).boxed(),
    ]);
    // Cross-signing has no stream in matrix-sdk 0.19, so it is also re-read every 30 s.
    // The read is local and the status is emitted only on change, so this is cheap.
    let mut recheck = tokio::time::interval(CROSS_SIGNING_RECHECK);
    // The first tick of an interval completes at once: skip it, the status is emitted above.
    recheck.tick().await;
    let mut last = None;
    emit_if_changed(&ctx, &client, &mut last).await;
    loop {
        tokio::select! {
            _ = changes.changed() => return,
            _ = recheck.tick() => emit_if_changed(&ctx, &client, &mut last).await,
            signal = triggers.next() => {
                if signal.is_none() {
                    return;
                }
                emit_if_changed(&ctx, &client, &mut last).await;
            }
        }
    }
}

/// Reads the full status and emits it, unless it equals the last one emitted.
async fn emit_if_changed(ctx: &CoreCtx, client: &Client, last: &mut Option<CryptoStatus>) {
    let encryption = client.encryption();
    let status = to_vm(
        encryption.verification_state().get(),
        encryption.recovery().state(),
        encryption.backups().state(),
        encryption.cross_signing_status().await,
    );
    if *last != Some(status) {
        *last = Some(status);
        ctx.emit(Event::Crypto(CryptoEvt::Status(status)));
    }
}

/// Builds the view-model from the SDK states.
fn to_vm(
    verification: VerificationState,
    recovery: RecoveryState,
    backup: BackupState,
    cross_signing: Option<SdkCrossSigning>,
) -> CryptoStatus {
    CryptoStatus {
        cross_signing: cross_signing_to_vm(cross_signing),
        device: device_to_vm(verification),
        backup: backup_to_vm(backup),
        recovery: recovery_to_vm(recovery),
    }
}

/// `None` (no olm machine yet) is `Unknown`; all three private keys make it `SetUp`.
fn cross_signing_to_vm(status: Option<SdkCrossSigning>) -> CrossSigningStatus {
    match status {
        None => CrossSigningStatus::Unknown,
        Some(keys) if keys.has_master && keys.has_self_signing && keys.has_user_signing => {
            CrossSigningStatus::SetUp
        }
        Some(_) => CrossSigningStatus::NotSetUp,
    }
}

fn device_to_vm(verification: VerificationState) -> DeviceVerification {
    match verification {
        VerificationState::Unknown => DeviceVerification::Unknown,
        VerificationState::Verified => DeviceVerification::Verified,
        VerificationState::Unverified => DeviceVerification::Unverified,
    }
}

/// The SDK has no `Disabled` state: it reports `Unknown` both before the first sync and
/// when no backup is active, so `Unknown` maps to `Unknown` (no banner). `Disabled` is
/// never produced from the SDK state alone.
fn backup_to_vm(backup: BackupState) -> BackupStatus {
    match backup {
        BackupState::Unknown => BackupStatus::Unknown,
        BackupState::Creating
        | BackupState::Enabling
        | BackupState::Resuming
        | BackupState::Disabling => BackupStatus::Working,
        BackupState::Enabled => BackupStatus::Enabled,
        BackupState::Downloading => BackupStatus::Downloading,
    }
}

fn recovery_to_vm(recovery: RecoveryState) -> RecoveryStatus {
    match recovery {
        RecoveryState::Unknown => RecoveryStatus::Unknown,
        RecoveryState::Enabled => RecoveryStatus::Enabled,
        RecoveryState::Disabled => RecoveryStatus::Disabled,
        RecoveryState::Incomplete => RecoveryStatus::Incomplete,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{CryptoCmd, Event};
    use crate::crypto::CryptoHandler;
    use crate::ctx::AreaHandler;
    use crate::test_util::{self, await_event};

    /// SDK cross-signing status with the given keys.
    fn keys(master: bool, self_signing: bool, user_signing: bool) -> Option<SdkCrossSigning> {
        Some(SdkCrossSigning {
            has_master: master,
            has_self_signing: self_signing,
            has_user_signing: user_signing,
        })
    }

    /// A status with every field at a value the other tests do not use.
    fn base() -> CryptoStatus {
        to_vm(
            VerificationState::Unknown,
            RecoveryState::Unknown,
            BackupState::Unknown,
            None,
        )
    }

    #[test]
    fn to_vm_maps_verification_state_to_device() {
        let cases = [
            (VerificationState::Unknown, DeviceVerification::Unknown),
            (VerificationState::Verified, DeviceVerification::Verified),
            (
                VerificationState::Unverified,
                DeviceVerification::Unverified,
            ),
        ];
        for (sdk, want) in cases {
            let status = to_vm(sdk, RecoveryState::Unknown, BackupState::Unknown, None);
            assert_eq!(status.device, want, "verification {sdk:?}");
        }
    }

    #[test]
    fn to_vm_maps_recovery_state() {
        let cases = [
            (RecoveryState::Unknown, RecoveryStatus::Unknown),
            (RecoveryState::Enabled, RecoveryStatus::Enabled),
            (RecoveryState::Disabled, RecoveryStatus::Disabled),
            (RecoveryState::Incomplete, RecoveryStatus::Incomplete),
        ];
        for (sdk, want) in cases {
            let status = to_vm(VerificationState::Unknown, sdk, BackupState::Unknown, None);
            assert_eq!(status.recovery, want, "recovery {sdk:?}");
        }
    }

    #[test]
    fn to_vm_maps_backup_state() {
        let cases = [
            (BackupState::Unknown, BackupStatus::Unknown),
            (BackupState::Creating, BackupStatus::Working),
            (BackupState::Enabling, BackupStatus::Working),
            (BackupState::Resuming, BackupStatus::Working),
            (BackupState::Disabling, BackupStatus::Working),
            (BackupState::Enabled, BackupStatus::Enabled),
            (BackupState::Downloading, BackupStatus::Downloading),
        ];
        for (sdk, want) in cases {
            let status = to_vm(
                VerificationState::Unknown,
                RecoveryState::Unknown,
                sdk,
                None,
            );
            assert_eq!(status.backup, want, "backup {sdk:?}");
        }
    }

    #[test]
    fn to_vm_maps_cross_signing_state() {
        let cases = [
            (None, CrossSigningStatus::Unknown),
            (keys(true, true, true), CrossSigningStatus::SetUp),
            (keys(false, false, false), CrossSigningStatus::NotSetUp),
            (keys(false, true, true), CrossSigningStatus::NotSetUp),
            (keys(true, false, true), CrossSigningStatus::NotSetUp),
            (keys(true, true, false), CrossSigningStatus::NotSetUp),
        ];
        for (sdk, want) in cases {
            let status = to_vm(
                VerificationState::Unknown,
                RecoveryState::Unknown,
                BackupState::Unknown,
                sdk.clone(),
            );
            assert_eq!(status.cross_signing, want, "cross-signing {sdk:?}");
        }
    }

    #[test]
    fn to_vm_maps_all_unknown_before_first_sync() {
        assert_eq!(
            base(),
            CryptoStatus {
                cross_signing: CrossSigningStatus::Unknown,
                device: DeviceVerification::Unknown,
                backup: BackupStatus::Unknown,
                recovery: RecoveryStatus::Unknown,
            }
        );
    }

    #[tokio::test]
    async fn watch_status_emits_status_when_client_present() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));

        CryptoHandler.handle(CryptoCmd::WatchStatus, &ctx).await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Crypto(CryptoEvt::Status(_)))
        })
        .await;

        assert!(
            matches!(got, Some(Event::Crypto(CryptoEvt::Status(_)))),
            "no Status event: {got:?}"
        );
    }
}
