//! Recovery restore (4.3): unlocks secret storage with the recovery key or passphrase and
//! imports the cross-signing and backup keys, so this device becomes verified.

use matrix_sdk::Client;

use crate::api::crypto::SecretString;
use crate::api::{Area, CryptoEvt, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;

use super::CryptoError;
use super::dehydration;
use super::status::{Nudge, after_trust_change};

/// Handles `CryptoCmd::RecoverWithKey`: answers [`CryptoEvt::Recovered`] or an error. The key
/// then starts the dehydrated device in the background, when the setting is on.
pub(super) async fn recover(request: RequestId, key: SecretString, nudge: &Nudge, ctx: &CoreCtx) {
    let key = clean_key(key.expose());
    if key.is_empty() {
        ctx.error(Area::Crypto, Some(request), ErrorKind::Crypto);
        return;
    }
    let Some(client) = ctx.client() else {
        ctx.error(Area::Crypto, Some(request), ErrorKind::Auth);
        return;
    };
    // Plain `recover`: it imports the secrets and leaves the server backup alone.
    // `recover_and_fix_backup` would delete and recreate the backup, which is destructive.
    match client.encryption().recovery().recover(key).await {
        Ok(()) => {
            after_trust_change(&client, nudge).await;
            let evt = if device_is_verified(&client).await {
                CryptoEvt::Recovered { request }
            } else {
                CryptoEvt::RecoveredUnverified { request }
            };
            ctx.emit(Event::Crypto(evt));
            dehydration::start_with_key(ctx, client, SecretString(key.to_owned()));
        }
        Err(err) => {
            let err = CryptoError::from(err);
            tracing::warn!(error = %err, "recovery restore failed");
            ctx.error(Area::Crypto, Some(request), err.kind());
        }
    }
}

/// Removes the whitespace users paste around a key. Inner spaces are part of the
/// recovery-key format and stay.
fn clean_key(raw: &str) -> &str {
    raw.trim()
}

/// Whether this device is cross-signed by the account now. Logs the state of the private keys
/// (never the keys): a device that stays unverified after a key entry means the key storage does
/// not hold the keys of the account's current identity.
async fn device_is_verified(client: &Client) -> bool {
    let encryption = client.encryption();
    let keys = encryption.cross_signing_status().await;
    let (has_master, has_self_signing, has_user_signing) = keys
        .map_or((false, false, false), |k| {
            (k.has_master, k.has_self_signing, k.has_user_signing)
        });
    let cross_signed = match encryption.get_own_device().await {
        Ok(Some(device)) => device.is_cross_signed_by_owner(),
        Ok(None) => false,
        Err(err) => {
            tracing::warn!(error = %err, "could not read this device after recovery");
            false
        }
    };
    if cross_signed {
        tracing::info!(
            has_master,
            has_self_signing,
            has_user_signing,
            cross_signed,
            "recovery: this device is verified"
        );
    } else {
        tracing::warn!(
            has_master,
            has_self_signing,
            has_user_signing,
            cross_signed,
            "recovery: this device is still unverified (key storage without the account's cross-signing keys?)"
        );
    }
    cross_signed
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd};
    use crate::test_util::{self, await_event};

    use super::super::recovery;
    use super::super::test_support::{
        AccountData, ctx_with_client, drain, logged_in, recovery_key_of,
    };

    #[test]
    fn clean_key_trims_surrounding_whitespace_only() {
        assert_eq!(clean_key("  EsTc WDCD ABCD\n"), "EsTc WDCD ABCD");
        assert_eq!(
            clean_key("\tcorrect horse battery\r\n"),
            "correct horse battery"
        );
        assert_eq!(clean_key(" \n "), "");
    }

    #[tokio::test]
    async fn recover_rejects_empty_key() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::RecoverWithKey {
                request,
                key: SecretString::from("  \n "),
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
                kind: ErrorKind::Crypto,
            })
        );
    }

    #[tokio::test]
    async fn recover_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Crypto(CryptoCmd::RecoverWithKey {
                request,
                key: SecretString::from("EsTc WDCD ABCD"),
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
    async fn recover_on_new_device_without_identity_emits_recovered_unverified() {
        let dir = tempfile::tempdir().unwrap();
        // The first device sets up secret storage; the second one restores it from the
        // account data it holds. The mock server answers no key query, so the second device
        // knows no public identity: the SDK imports no cross-signing key and cannot sign the
        // device. The secrets are imported, the device stays unverified.
        let (_source_server, source, source_data) = logged_in(AccountData::default()).await;
        let (source_ctx, mut source_rx) = ctx_with_client(dir.path(), Some(source));
        recovery::enable(RequestId::next(), None, &Nudge::default(), &source_ctx).await;
        let key = recovery_key_of(&drain(&mut source_rx)).unwrap_or_default();
        assert!(!key.is_empty(), "enable gave no key");

        let (_target_server, target, _target_data) =
            logged_in(AccountData::seeded(source_data.snapshot())).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(target));
        let request = RequestId::next();

        recover(request, SecretString(key), &Nudge::default(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::RecoveredUnverified { request })]
        );
    }

    #[tokio::test]
    async fn recover_reports_error_with_wrong_key() {
        let dir = tempfile::tempdir().unwrap();
        let (_source_server, source, source_data) = logged_in(AccountData::default()).await;
        let (source_ctx, mut source_rx) = ctx_with_client(dir.path(), Some(source));
        recovery::enable(RequestId::next(), None, &Nudge::default(), &source_ctx).await;
        drain(&mut source_rx);

        // A valid key, but for another account's secret storage.
        let (_other_server, other, _other_data) = logged_in(AccountData::default()).await;
        let (other_ctx, mut other_rx) = ctx_with_client(dir.path(), Some(other));
        recovery::enable(RequestId::next(), None, &Nudge::default(), &other_ctx).await;
        let wrong_key = recovery_key_of(&drain(&mut other_rx)).unwrap_or_default();
        assert!(!wrong_key.is_empty(), "enable gave no key");

        let (_target_server, target, _target_data) =
            logged_in(AccountData::seeded(source_data.snapshot())).await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(target));
        let request = RequestId::next();

        recover(request, SecretString(wrong_key), &Nudge::default(), &ctx).await;

        assert_eq!(
            drain(&mut rx),
            vec![Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Crypto,
            }]
        );
    }
}
