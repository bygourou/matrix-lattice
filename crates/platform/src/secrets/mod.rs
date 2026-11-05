//! Secret storage: the OS keyring (Secret Service, Keychain, Credential Manager) or,
//! when no keyring is usable, an encrypted file protected by a passphrase (see
//! [`encrypted_file`]). Implements the `core` [`SecretStore`] port.

pub mod encrypted_file;

use std::path::PathBuf;
use std::sync::Arc;

use keyring::Entry;
use lattice_core::ports::{PortError, SecretStore};

pub use encrypted_file::{EncryptedFileSecrets, PassphraseProvider};

/// OS keyring implementation of [`SecretStore`].
///
/// Entries are stored under the service `brand::APP_ID` with the caller's key as the
/// user name.
#[derive(Debug, Clone)]
pub struct KeyringSecrets {
    service: String,
}

impl KeyringSecrets {
    /// Creates a store using `brand::APP_ID` as the keyring service name.
    pub fn new() -> Self {
        Self {
            service: brand::APP_ID.to_owned(),
        }
    }
}

impl Default for KeyringSecrets {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringSecrets {
    fn get(&self, key: &str) -> Result<Option<String>, PortError> {
        let entry = Entry::new(&self.service, key).map_err(to_port_error)?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(err) if is_no_entry(&err) => Ok(None),
            Err(err) => Err(to_port_error(err)),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
        let entry = Entry::new(&self.service, key).map_err(to_port_error)?;
        entry.set_password(value).map_err(to_port_error)
    }

    fn delete(&self, key: &str) -> Result<(), PortError> {
        let entry = Entry::new(&self.service, key).map_err(to_port_error)?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(err) if is_no_entry(&err) => Ok(()),
            Err(err) => Err(to_port_error(err)),
        }
    }
}

/// Returns `true` when the keyring has no entry for the key (not a failure for
/// `get` and `delete`).
pub fn is_no_entry(err: &keyring::Error) -> bool {
    matches!(err, keyring::Error::NoEntry)
}

/// Maps a keyring error to a port error: missing or inaccessible backends are
/// `Unavailable`, everything else is `Failed`.
pub fn to_port_error(err: keyring::Error) -> PortError {
    match err {
        keyring::Error::NoStorageAccess(_)
        | keyring::Error::NoDefaultStore
        | keyring::Error::NotSupportedByStore(_) => PortError::Unavailable(err.to_string()),
        other => PortError::Failed(other.to_string()),
    }
}

/// Disabled secret store: every call returns `PortError::Unavailable`.
///
/// [`system_store`] uses it when the OS keyring is unusable; the app then runs without
/// stored secrets. [`system_store_with_fallback`] uses the encrypted file instead.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableSecrets;

impl SecretStore for UnavailableSecrets {
    fn get(&self, _key: &str) -> Result<Option<String>, PortError> {
        Err(PortError::Unavailable("no secret service".into()))
    }

    fn set(&self, _key: &str, _value: &str) -> Result<(), PortError> {
        Err(PortError::Unavailable("no secret service".into()))
    }

    fn delete(&self, _key: &str) -> Result<(), PortError> {
        Err(PortError::Unavailable("no secret service".into()))
    }
}

/// Returns the best secret store for this system: the OS keyring when it is usable,
/// otherwise [`UnavailableSecrets`] (a warning is logged).
pub fn system_store() -> Arc<dyn SecretStore> {
    match Entry::store_status() {
        Ok(()) => Arc::new(KeyringSecrets::new()),
        Err(err) => {
            tracing::warn!("OS keyring unavailable, secrets disabled: {err}");
            Arc::new(UnavailableSecrets)
        }
    }
}

/// Returns the OS keyring when it is usable. Otherwise returns an
/// [`EncryptedFileSecrets`] at `fallback_path`, protected by `passphrase` (a warning is
/// logged).
pub fn system_store_with_fallback(
    fallback_path: PathBuf,
    passphrase: Arc<dyn PassphraseProvider>,
) -> Arc<dyn SecretStore> {
    match Entry::store_status() {
        Ok(()) => Arc::new(KeyringSecrets::new()),
        Err(err) => {
            tracing::warn!(
                "OS keyring unavailable, using encrypted secrets file {}: {err}",
                fallback_path.display()
            );
            Arc::new(EncryptedFileSecrets::new(fallback_path, passphrase))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_secrets_reports_unavailable() {
        let store = UnavailableSecrets;
        let expected = PortError::Unavailable("no secret service".into());
        assert_eq!(store.get("key"), Err(expected.clone()));
        assert_eq!(store.set("key", "value"), Err(expected.clone()));
        assert_eq!(store.delete("key"), Err(expected));
    }

    #[test]
    fn no_entry_is_detected() {
        assert!(is_no_entry(&keyring::Error::NoEntry));
        assert!(!is_no_entry(&keyring::Error::NoDefaultStore));
        assert!(!is_no_entry(&keyring::Error::Invalid(
            "user".into(),
            "empty".into()
        )));
    }

    #[test]
    fn no_storage_access_maps_to_unavailable() {
        let locked = keyring::Error::NoStorageAccess(Box::new(std::io::Error::other("locked")));
        assert!(matches!(to_port_error(locked), PortError::Unavailable(_)));
        assert!(matches!(
            to_port_error(keyring::Error::NoDefaultStore),
            PortError::Unavailable(_)
        ));
        assert!(matches!(
            to_port_error(keyring::Error::NotSupportedByStore("x".into())),
            PortError::Unavailable(_)
        ));
    }

    #[test]
    fn other_errors_map_to_failed() {
        let invalid = keyring::Error::Invalid("user".into(), "empty".into());
        assert!(matches!(to_port_error(invalid), PortError::Failed(_)));
        let bad_store = keyring::Error::BadStoreFormat("corrupt".into());
        assert!(matches!(to_port_error(bad_store), PortError::Failed(_)));
    }
}
