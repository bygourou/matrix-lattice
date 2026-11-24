//! Own crypto state for the banners (4.1): cross-signing, this device, key backup and recovery.
//! One watcher task per `Core`: a new `WatchStatus` aborts the previous one.

use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{StreamExt, select_all};
use matrix_sdk::Client;
use matrix_sdk::encryption::backups::BackupState;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::encryption::{CrossSigningStatus as SdkCrossSigning, VerificationState};
use tokio::sync::Notify;

use crate::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use crate::api::{CryptoEvt, Event};
use crate::ctx::CoreCtx;

/// Period of the cross-signing re-read (it has no SDK stream).
const CROSS_SIGNING_RECHECK: Duration = Duration::from_secs(30);

/// Asks the status watcher to read the status again now, without waiting for a stream or the
/// recheck. Cheap to clone: every clone wakes the same watcher. A wake sent while the watcher
/// is busy is kept for its next wait.
#[derive(Debug, Default, Clone)]
pub(super) struct Nudge(Arc<Notify>);

impl Nudge {
    /// Wakes the watcher.
    pub(super) fn wake(&self) {
        self.0.notify_one();
    }
}

/// Handles `CryptoCmd::WatchStatus`: starts the watcher and returns at once.
/// The task is registered in the core task registry: a new one replaces (aborts) the previous
/// one. It ends by itself when the client is cleared or replaced.
pub(super) async fn watch(ctx: &CoreCtx, nudge: &Nudge) {
    let task = tokio::spawn(run(ctx.clone(), nudge.clone()));
    ctx.replace_task("crypto.status", task.abort_handle());
}

/// Waits for a client, watches it until the client is cleared or replaced, then ends.
/// The UI sends `WatchStatus` again after the next login or restore.
async fn run(ctx: CoreCtx, nudge: Nudge) {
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
            () = nudge.0.notified() => emit_if_changed(&ctx, &client, &mut last).await,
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
    let mut status = to_vm(
        encryption.verification_state().get(),
        encryption.recovery().state(),
        encryption.backups().state(),
        encryption.cross_signing_status().await,
    );
    // The SDK status says whether this device holds the private keys. A new device of an account
    // that already has an identity holds none: the account is still set up, and the UI must offer
    // to verify or enter the recovery key, not to set up recovery again (that fails: the server
    // already has a backup).
    if status.cross_signing == CrossSigningStatus::NotSetUp && own_identity_known(client).await {
        status.cross_signing = CrossSigningStatus::SetUp;
    }
    if *last != Some(status) {
        *last = Some(status);
        ctx.emit(Event::Crypto(CryptoEvt::Status(status)));
    }
}

/// Makes this device verified after a command that changes the account's trust (recovery key
/// entry or change, identity reset), then wakes the watcher. Best effort: a failed step is
/// logged, and the status then shows what the SDK knows.
pub(super) async fn after_trust_change(client: &Client, nudge: &Nudge) {
    sign_own_device(client).await;
    if let Some(user_id) = client.user_id() {
        // A keys query of our own user: the SDK reads our device signatures from its answer
        // and updates the verification state. The signature upload alone does not.
        if let Err(err) = client.encryption().request_user_identity(user_id).await {
            tracing::warn!(error = %err, "own keys query failed after a trust change");
        }
    }
    nudge.wake();
}

/// Signs this device with the self-signing key, when we hold it and the device is not signed yet.
async fn sign_own_device(client: &Client) {
    let encryption = client.encryption();
    let has_self_signing = encryption
        .cross_signing_status()
        .await
        .is_some_and(|keys| keys.has_self_signing);
    if !has_self_signing {
        tracing::warn!("not signing this device: no self-signing key in the local store");
        return;
    }
    match encryption.get_own_device().await {
        Ok(Some(device)) if !device.is_cross_signed_by_owner() => {
            if let Err(err) = device.verify().await {
                tracing::warn!(error = %err, "could not sign this device with the self-signing key");
            }
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(error = %err, "could not read this device"),
    }
}

/// Whether the local store knows the account's own cross-signing identity (filled by the keys
/// query of the first syncs). A store error counts as unknown identity.
async fn own_identity_known(client: &Client) -> bool {
    let Some(user_id) = client.user_id() else {
        return false;
    };
    matches!(
        client.encryption().get_user_identity(user_id).await,
        Ok(Some(_))
    )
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
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast::{self, error::RecvError};

    use super::*;
    use crate::api::{CryptoCmd, Event};
    use crate::crypto::CryptoHandler;
    use crate::ctx::AreaHandler;
    use crate::test_util::{self, await_event};

    /// A core without client, and the receiver of its events.
    fn new_core(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(test_util::test_config(dir), events), rx)
    }

    /// Counts the `Status` events received during `window`.
    async fn count_statuses(rx: &mut broadcast::Receiver<Event>, window: Duration) -> usize {
        let mut count = 0;
        let _ = tokio::time::timeout(window, async {
            loop {
                match rx.recv().await {
                    Ok(Event::Crypto(CryptoEvt::Status(_))) => count += 1,
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
            }
        })
        .await;
        count
    }

    /// Waits for the first `Status` event.
    async fn await_status(rx: &mut broadcast::Receiver<Event>) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Crypto(CryptoEvt::Status(_)))
        })
        .await
    }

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

        CryptoHandler::default()
            .handle(CryptoCmd::WatchStatus, &ctx)
            .await;
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Crypto(CryptoEvt::Status(_)))
        })
        .await;

        assert!(
            matches!(got, Some(Event::Crypto(CryptoEvt::Status(_)))),
            "no Status event: {got:?}"
        );
    }

    #[tokio::test]
    async fn watch_status_second_watch_replaces_first() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));

        // Both calls run before any watcher task is polled (current-thread runtime), so the
        // first task is aborted before it emits: only the second watcher emits its Status.
        watch(&ctx, &Nudge::default()).await;
        watch(&ctx, &Nudge::default()).await;
        let statuses = count_statuses(&mut rx, Duration::from_millis(300)).await;

        assert_eq!(statuses, 1, "the replaced watcher must not emit");
    }

    #[tokio::test]
    async fn watch_status_task_ends_after_logout() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        let task = tokio::spawn(run(ctx.clone(), Nudge::default()));
        // The first Status proves the watcher has subscribed to the client changes.
        assert!(await_status(&mut rx).await.is_some(), "no first Status");

        ctx.set_client(None);
        let done = tokio::time::timeout(Duration::from_secs(5), task).await;

        assert!(
            matches!(&done, Ok(Ok(()))),
            "watcher still running after logout: {done:?}"
        );
    }

    #[tokio::test]
    async fn watch_status_no_reemit_when_unchanged() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        ctx.set_client(Some(server.client_builder().build().await));
        watch(&ctx, &Nudge::default()).await;
        assert!(await_status(&mut rx).await.is_some(), "no first Status");

        // The state streams fire on subscribe and the recheck is 30 s away: nothing new.
        let again = count_statuses(&mut rx, Duration::from_millis(300)).await;

        assert_eq!(again, 0, "unchanged status was emitted again");
    }

    #[tokio::test]
    async fn emit_if_changed_skips_unchanged_status() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = new_core(dir.path());
        let mut last = None;

        emit_if_changed(&ctx, &client, &mut last).await;
        emit_if_changed(&ctx, &client, &mut last).await;

        assert!(last.is_some(), "the first read must be remembered");
        let statuses = crate::crypto::test_support::drain(&mut rx)
            .iter()
            .filter(|evt| matches!(evt, Event::Crypto(CryptoEvt::Status(_))))
            .count();
        assert_eq!(statuses, 1, "the same status must be emitted once");
    }
}
