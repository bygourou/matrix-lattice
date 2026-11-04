//! Recovery restore (4.3): unlocks secret storage with the recovery key or passphrase and
//! imports the cross-signing and backup keys, so this device becomes verified.

use crate::api::crypto::SecretString;
use crate::api::{Area, CryptoEvt, ErrorKind, Event, RequestId};
use crate::ctx::CoreCtx;

use super::CryptoError;

/// Handles `CryptoCmd::RecoverWithKey`: answers [`CryptoEvt::Recovered`] or an error.
pub(super) async fn recover(request: RequestId, key: SecretString, ctx: &CoreCtx) {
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
        Ok(()) => ctx.emit(Event::Crypto(CryptoEvt::Recovered { request })),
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::Core;
    use crate::api::{Command, CryptoCmd};
    use crate::test_util::{self, await_event};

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
}
