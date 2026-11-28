//! Recovery setup (4.2): enable recovery, change the recovery key, turn recovery off.
//! Secret storage and key backup come from the SDK's `Recovery` subsystem.

use std::future::IntoFuture;
use std::pin::pin;

use futures_util::{FutureExt, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::encryption::recovery::{EnableProgress, RecoveryError};
use matrix_sdk_base::crypto::store::types::RoomKeyCounts;

use crate::api::crypto::{CryptoEvt, RecoveryStep, SecretString};
use crate::api::{Area, Event, RequestId};
use crate::ctx::CoreCtx;

use super::CryptoError;
use super::dehydration;
use super::status::{Nudge, after_trust_change};

/// Handles `CryptoCmd::EnableRecovery`: answers with the new key, streams progress before. The
/// key then starts the dehydrated device in the background, when the setting is on.
pub(super) async fn enable(
    request: RequestId,
    passphrase: Option<SecretString>,
    nudge: &Nudge,
    ctx: &CoreCtx,
) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let recovery = client.encryption().recovery();
    let mut enable = recovery.enable();
    if let Some(passphrase) = &passphrase {
        enable = enable.with_passphrase(passphrase.expose());
    }
    let mut progress = pin!(enable.subscribe_to_progress());
    let mut done = pin!(enable.into_future());
    let outcome = loop {
        tokio::select! {
            result = &mut done => break result,
            Some(Ok(item)) = progress.next() => forward_progress(request, &item, ctx),
        }
    };
    // Ticks queued before the future finished must not be lost (e.g. the last BackingUp).
    while let Some(Some(Ok(item))) = progress.next().now_or_never() {
        forward_progress(request, &item, ctx);
    }
    match outcome {
        Ok(key) => {
            after_trust_change(&client, nudge).await;
            emit_key(request, &key, ctx);
            dehydration::start_with_key(ctx, client, SecretString(key));
        }
        // Set up elsewhere (another client or an earlier session): the existing key must be entered.
        Err(RecoveryError::BackupExistsOnServer) => {
            tracing::info!("recovery not enabled: a key backup already exists on the server");
            ctx.emit(Event::Crypto(CryptoEvt::RecoveryExists { request }));
        }
        Err(err) => report(request, ctx, CryptoError::from(err)),
    }
}

/// Handles `CryptoCmd::ChangeRecoveryKey`: replaces the key and answers with the new one.
pub(super) async fn change_key(
    request: RequestId,
    passphrase: Option<SecretString>,
    nudge: &Nudge,
    ctx: &CoreCtx,
) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let recovery = client.encryption().recovery();
    let mut reset = recovery.reset_key();
    if let Some(passphrase) = &passphrase {
        reset = reset.with_passphrase(passphrase.expose());
    }
    match reset.await {
        Ok(key) => {
            after_trust_change(&client, nudge).await;
            emit_key(request, &key, ctx);
            dehydration::start_with_key(ctx, client, SecretString(key));
        }
        Err(err) => report(request, ctx, CryptoError::from(err)),
    }
}

/// Handles `CryptoCmd::DisableRecovery`: deletes the secret storage.
pub(super) async fn disable(request: RequestId, ctx: &CoreCtx) {
    let Some(client) = client_or_report(request, ctx) else {
        return;
    };
    let recovery = client.encryption().recovery();
    match recovery.disable().await {
        Ok(()) => ctx.emit(Event::Crypto(CryptoEvt::RecoveryDisabled { request })),
        Err(err) => report(request, ctx, CryptoError::from(err)),
    }
}

/// The logged-in client, or an error event for `request` when there is none.
fn client_or_report(request: RequestId, ctx: &CoreCtx) -> Option<Client> {
    let client = ctx.client();
    if client.is_none() {
        ctx.error(Area::Crypto, Some(request), CryptoError::NoClient.kind());
    }
    client
}

/// Emits one progress tick as a `RecoveryProgress` event when it has a UI step.
fn forward_progress(request: RequestId, item: &EnableProgress, ctx: &CoreCtx) {
    if let Some(step) = step_to_vm(item) {
        ctx.emit(Event::Crypto(CryptoEvt::RecoveryProgress { request, step }));
    }
}

/// Emits the new recovery key. The key is shown once and never logged.
fn emit_key(request: RequestId, key: &str, ctx: &CoreCtx) {
    ctx.emit(Event::Crypto(CryptoEvt::RecoveryKey {
        request,
        key: SecretString(key.to_owned()),
    }));
}

/// Logs a failed command (the error text never holds a key) and tells the UI.
fn report(request: RequestId, ctx: &CoreCtx, err: CryptoError) {
    tracing::warn!(error = %err, "recovery command failed");
    ctx.error(Area::Crypto, Some(request), err.kind());
}

/// Maps one SDK enable progress to the step the UI shows. `Done` and upload errors have no step.
fn step_to_vm(progress: &EnableProgress) -> Option<RecoveryStep> {
    match progress {
        EnableProgress::Starting => Some(RecoveryStep::Starting),
        EnableProgress::CreatingBackup => Some(RecoveryStep::CreatingBackup),
        EnableProgress::CreatingRecoveryKey => Some(RecoveryStep::CreatingRecoveryKey),
        EnableProgress::BackingUp(counts) => Some(backing_up(counts)),
        EnableProgress::RoomKeyUploadError | EnableProgress::Done { .. } => None,
    }
}

/// The upload step for the room key counts of the store.
fn backing_up(counts: &RoomKeyCounts) -> RecoveryStep {
    RecoveryStep::BackingUp {
        uploaded: counts.backed_up as u64,
        total: counts.total as u64,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd, ErrorKind};
    use crate::test_util::{self, await_event};

    use super::super::test_support::{
        AccountData, ctx_with_client, drain, logged_in, logged_in_with_backup, recovery_key_of,
    };

    #[test]
    fn step_to_vm_maps_each_progress() {
        let counts = RoomKeyCounts {
            total: 10,
            backed_up: 4,
        };
        let cases = [
            (EnableProgress::Starting, Some(RecoveryStep::Starting)),
            (
                EnableProgress::CreatingBackup,
                Some(RecoveryStep::CreatingBackup),
            ),
            (
                EnableProgress::CreatingRecoveryKey,
                Some(RecoveryStep::CreatingRecoveryKey),
            ),
            (
                EnableProgress::BackingUp(counts),
                Some(RecoveryStep::BackingUp {
                    uploaded: 4,
                    total: 10,
                }),
            ),
            (EnableProgress::RoomKeyUploadError, None),
            (
                EnableProgress::Done {
                    recovery_key: "secret".to_owned(),
                },
                None,
            ),
        ];

        for (progress, expected) in cases {
            assert_eq!(step_to_vm(&progress), expected, "{progress:?}");
        }
    }

    #[test]
    fn step_to_vm_reports_zero_backed_up_keys_at_start() {
        let counts = RoomKeyCounts {
            total: 3,
            backed_up: 0,
        };

        assert_eq!(
            step_to_vm(&EnableProgress::BackingUp(counts)),
            Some(RecoveryStep::BackingUp {
                uploaded: 0,
                total: 3,
            })
        );
    }

    #[tokio::test]
    async fn enable_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::EnableRecovery {
                request,
                passphrase: None,
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn change_key_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::ChangeRecoveryKey {
                request,
                passphrase: None,
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn disable_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::DisableRecovery { request }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Crypto, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn enable_emits_recovery_key_when_secret_storage_is_set_up() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        enable(request, None, &Nudge::default(), &ctx).await;

        let events = drain(&mut rx);
        let key = recovery_key_of(&events).unwrap_or_default();
        assert!(!key.is_empty(), "no recovery key in {events:?}");
        assert!(
            events.iter().any(|evt| matches!(
                evt,
                Event::Crypto(CryptoEvt::RecoveryProgress { request: got, .. }) if *got == request
            )),
            "no progress before the key: {events:?}"
        );
        assert!(
            matches!(
                events.last(),
                Some(Event::Crypto(CryptoEvt::RecoveryKey { request: got, .. })) if *got == request
            ),
            "the key must be the last event: {events:?}"
        );
    }

    #[tokio::test]
    async fn enable_answers_recovery_exists_when_a_backup_is_on_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in_with_backup(AccountData::default(), true).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        let request = RequestId::next();

        enable(request, None, &Nudge::default(), &ctx).await;

        let events = drain(&mut rx);
        assert!(
            events.contains(&Event::Crypto(CryptoEvt::RecoveryExists { request })),
            "expected RecoveryExists: {events:?}"
        );
        assert!(
            recovery_key_of(&events).is_none(),
            "no key may be made over an existing backup"
        );
    }

    #[tokio::test]
    async fn change_key_after_enable_emits_new_key() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
        enable(RequestId::next(), None, &Nudge::default(), &ctx).await;
        let first = recovery_key_of(&drain(&mut rx)).unwrap_or_default();
        let request = RequestId::next();

        change_key(request, None, &Nudge::default(), &ctx).await;

        let events = drain(&mut rx);
        let second = recovery_key_of(&events).unwrap_or_default();
        assert!(!first.is_empty(), "enable gave no key");
        assert!(!second.is_empty(), "no new key in {events:?}");
        assert!(first != second, "the key must change");
        assert!(
            matches!(
                events.last(),
                Some(Event::Crypto(CryptoEvt::RecoveryKey { request: got, .. })) if *got == request
            ),
            "the key must be the last event: {events:?}"
        );
    }

    #[tokio::test]
    async fn disable_after_enable_emits_recovery_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _data) = logged_in(AccountData::default()).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        enable(RequestId::next(), None, &Nudge::default(), &ctx).await;
        drain(&mut rx);
        let request = RequestId::next();

        disable(request, &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RecoveryDisabled { request })]
        );
        assert!(!client.encryption().backups().are_enabled().await);
    }
}
