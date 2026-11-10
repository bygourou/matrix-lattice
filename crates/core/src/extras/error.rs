//! Errors of the extras area, and how they map to what the UI can show.

use crate::api::ErrorKind;

/// A failure of an extras command.
#[derive(Debug, thiserror::Error)]
pub enum ExtrasError {
    /// No account is logged in, so there is no store to open.
    #[error("not logged in")]
    NoAccount,
    /// The keyring failed while reading or creating the store passphrase.
    #[error("keyring: {0}")]
    Keyring(String),
    /// The store file cannot be read with the passphrase (wrong key, corrupt file, or a schema
    /// written by a newer version of the app).
    #[error("extras store unreadable: {0}")]
    Unreadable(String),
    /// The store file exists but its passphrase is gone from the keyring: the store cannot be
    /// unlocked, and a new passphrase would not open it. Nothing is written.
    #[error("the extras store exists but its passphrase is missing from the keyring")]
    KeyMissing,
    /// A query or a migration of the store failed.
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    /// Creating the store directory or reading its file failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A blocking task of the store did not finish.
    #[error("background task failed: {0}")]
    Task(String),
}

impl ExtrasError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NoAccount => ErrorKind::Auth,
            Self::Unreadable(_) | Self::KeyMissing => ErrorKind::Crypto,
            other => ErrorKind::Other(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_account_maps_to_auth() {
        assert_eq!(ExtrasError::NoAccount.kind(), ErrorKind::Auth);
    }

    #[test]
    fn unreadable_store_maps_to_crypto() {
        assert_eq!(
            ExtrasError::Unreadable("file is not a database".into()).kind(),
            ErrorKind::Crypto
        );
    }

    #[test]
    fn missing_key_maps_to_crypto() {
        assert_eq!(ExtrasError::KeyMissing.kind(), ErrorKind::Crypto);
    }

    #[test]
    fn other_failures_map_to_other() {
        let kind = ExtrasError::Task("panicked".into()).kind();
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }
}
