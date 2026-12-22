//! Unable-to-decrypt classification (4.8).

use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::unable_to_decrypt_hook::{UnableToDecryptHook, UnableToDecryptInfo};

use crate::api::crypto::UtdReason;
use crate::api::{CryptoEvt, Event, EventId};
use crate::ctx::CoreCtx;

/// Reports undecryptable events as `CryptoEvt::UnableToDecrypt`.
///
/// W3 wraps it in `UtdHookManager::new(Arc::new(UtdHook::new(ctx.clone())), client)` when
/// building a timeline.
#[derive(Debug)]
pub struct UtdHook {
    ctx: CoreCtx,
}

impl UtdHook {
    /// Builds the hook that emits on `ctx`'s event channel.
    pub fn new(ctx: CoreCtx) -> Self {
        Self { ctx }
    }
}

impl UnableToDecryptHook for UtdHook {
    fn on_utd(&self, info: UnableToDecryptInfo) {
        // Runs on the timeline path: `emit` is a non-blocking broadcast send, nothing else.
        self.ctx.emit(Event::Crypto(CryptoEvt::UnableToDecrypt {
            event: EventId(info.event_id.to_string()),
            reason: classify(&info.cause),
        }));
    }
}

/// Maps the SDK cause to the reason the UI words.
pub fn classify(cause: &UtdCause) -> UtdReason {
    match cause {
        // A malformed event (new in matrix-sdk 0.20) has no dedicated wording.
        UtdCause::Unknown | UtdCause::Malformed => UtdReason::Unknown,
        UtdCause::SentBeforeWeJoined => UtdReason::SentBeforeJoined,
        UtdCause::VerificationViolation => UtdReason::SenderIdentityChanged,
        UtdCause::UnsignedDevice => UtdReason::SenderDeviceUnsigned,
        UtdCause::UnknownDevice => UtdReason::SenderDeviceUnknown,
        UtdCause::HistoricalMessageAndBackupIsDisabled => UtdReason::HistoricalNoBackup,
        UtdCause::WithheldForUnverifiedOrInsecureDevice => UtdReason::WithheldUnverifiedDevice,
        UtdCause::WithheldBySender => UtdReason::WithheldBySender,
        UtdCause::HistoricalMessageAndDeviceIsUnverified => UtdReason::HistoricalUnverifiedDevice,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::{OwnedEventId, OwnedServerName};
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{await_event, test_config};

    #[test]
    fn classify_maps_every_cause() {
        let table = [
            (UtdCause::Unknown, UtdReason::Unknown),
            (UtdCause::SentBeforeWeJoined, UtdReason::SentBeforeJoined),
            (
                UtdCause::VerificationViolation,
                UtdReason::SenderIdentityChanged,
            ),
            (UtdCause::UnsignedDevice, UtdReason::SenderDeviceUnsigned),
            (UtdCause::UnknownDevice, UtdReason::SenderDeviceUnknown),
            (
                UtdCause::HistoricalMessageAndBackupIsDisabled,
                UtdReason::HistoricalNoBackup,
            ),
            (
                UtdCause::WithheldForUnverifiedOrInsecureDevice,
                UtdReason::WithheldUnverifiedDevice,
            ),
            (UtdCause::WithheldBySender, UtdReason::WithheldBySender),
            (
                UtdCause::HistoricalMessageAndDeviceIsUnverified,
                UtdReason::HistoricalUnverifiedDevice,
            ),
        ];
        for (cause, reason) in table {
            assert_eq!(classify(&cause), reason, "{cause:?}");
        }
    }

    #[tokio::test]
    async fn on_utd_emits_event() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(8);
        let ctx = CoreCtx::new(test_config(dir.path()), tx);
        let hook = UtdHook::new(ctx);

        let event_id: OwnedEventId = "$undecryptable:example.org".try_into().unwrap();
        hook.on_utd(UnableToDecryptInfo {
            event_id,
            time_to_decrypt: None,
            cause: UtdCause::SentBeforeWeJoined,
            event_local_age_millis: 0,
            user_trusts_own_identity: false,
            sender_homeserver: OwnedServerName::try_from("example.org").unwrap(),
            own_homeserver: None,
        });

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Crypto(CryptoEvt::UnableToDecrypt { .. }))
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Crypto(CryptoEvt::UnableToDecrypt {
                event: EventId("$undecryptable:example.org".to_owned()),
                reason: UtdReason::SentBeforeJoined,
            }))
        );
    }
}
