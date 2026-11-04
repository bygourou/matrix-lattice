//! Errors of the crypto area, and how they map to what the UI can show.

use matrix_sdk::encryption::recovery::RecoveryError;

use crate::api::ErrorKind;

/// A failure of a crypto command.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// No account is logged in.
    #[error("not logged in")]
    NoClient,
    /// A recovery (secret storage) operation failed.
    #[error("recovery failed: {0}")]
    Recovery(#[from] RecoveryError),
    /// Any other SDK failure.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
}

impl CryptoError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NoClient => ErrorKind::Auth,
            Self::Recovery(RecoveryError::Sdk(matrix_sdk::Error::Http(_))) => ErrorKind::Network,
            Self::Recovery(_) => ErrorKind::Crypto,
            Self::Sdk(err) => match err {
                matrix_sdk::Error::Http(_) => ErrorKind::Network,
                _ => ErrorKind::Crypto,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_client_maps_to_auth() {
        assert_eq!(CryptoError::NoClient.kind(), ErrorKind::Auth);
    }

    #[test]
    fn backup_exists_maps_to_crypto() {
        let err = CryptoError::Recovery(RecoveryError::BackupExistsOnServer);
        assert_eq!(err.kind(), ErrorKind::Crypto);
    }
}
