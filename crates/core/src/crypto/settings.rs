//! Client-builder settings derived from the "exclude insecure devices" setting (4.7b).
//! Both values are builder-only in matrix-sdk: a change needs a client rebuild.

use matrix_sdk_base::crypto::{CollectStrategy, DecryptionSettings, TrustRequirement};

/// What W1 passes to the client builder.
#[derive(Clone, Debug)]
pub struct SharingSettings {
    /// For `ClientBuilder::with_room_key_recipient_strategy`.
    pub room_key_recipient_strategy: CollectStrategy,
    /// For `ClientBuilder::with_decryption_settings`.
    pub decryption: DecryptionSettings,
}

/// The builder settings for the global "exclude insecure devices" setting.
///
/// Off (default): room keys go to every device and events from any device are decrypted.
/// On (MSC4153, as Element's "exclude insecure devices"): room keys go only to devices signed
/// by their owner, and only events from cross-signed devices (or legacy sessions) decrypt.
pub fn sharing_settings(exclude_insecure_devices: bool) -> SharingSettings {
    if exclude_insecure_devices {
        SharingSettings {
            room_key_recipient_strategy: CollectStrategy::IdentityBasedStrategy,
            decryption: DecryptionSettings {
                sender_device_trust_requirement: TrustRequirement::CrossSignedOrLegacy,
            },
        }
    } else {
        SharingSettings {
            room_key_recipient_strategy: CollectStrategy::AllDevices,
            decryption: DecryptionSettings {
                sender_device_trust_requirement: TrustRequirement::Untrusted,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_settings_default_off_shares_with_all_devices() {
        let settings = sharing_settings(false);

        assert_eq!(
            settings.room_key_recipient_strategy,
            CollectStrategy::AllDevices
        );
        assert!(matches!(
            settings.decryption.sender_device_trust_requirement,
            TrustRequirement::Untrusted
        ));
    }

    #[test]
    fn sharing_settings_exclude_insecure_uses_identity_based_sharing() {
        let settings = sharing_settings(true);

        assert_eq!(
            settings.room_key_recipient_strategy,
            CollectStrategy::IdentityBasedStrategy
        );
        assert!(matches!(
            settings.decryption.sender_device_trust_requirement,
            TrustRequirement::CrossSignedOrLegacy
        ));
    }
}
