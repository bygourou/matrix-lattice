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
    /// The event is not a message with text, so it cannot be saved.
    #[error("the event is not a message with text")]
    NotAMessage,
    /// The room or the event ID is unknown to the client, so the message cannot be found.
    #[error("event unavailable: {0}")]
    EventUnavailable(String),
    /// The event is still encrypted: it could not be decrypted, so its text is unknown.
    #[error("the event is encrypted and could not be decrypted")]
    NotDecrypted,
    /// Loading the event from the client or the server failed.
    #[error(transparent)]
    Sdk(matrix_sdk::Error),
}

impl ExtrasError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NoAccount => ErrorKind::Auth,
            Self::Unreadable(_) | Self::KeyMissing | Self::NotDecrypted => ErrorKind::Crypto,
            Self::EventUnavailable(_) => ErrorKind::NotFound,
            Self::Sdk(err) => sdk_kind(err),
            other => ErrorKind::Other(other.to_string()),
        }
    }
}

/// Maps a load failure: Matrix errors by status code, transport errors to network. Same rules as
/// the search and session areas.
fn sdk_kind(err: &matrix_sdk::Error) -> ErrorKind {
    match err {
        matrix_sdk::Error::Http(err) => http_kind(err),
        other => ErrorKind::Other(other.to_string()),
    }
}

/// Maps a request failure: Matrix errors by status code, transport errors to network.
fn http_kind(err: &matrix_sdk::HttpError) -> ErrorKind {
    if let Some(api) = err.as_client_api_error() {
        return match api.status_code.as_u16() {
            401 => ErrorKind::Auth,
            403 => ErrorKind::Forbidden,
            404 => ErrorKind::NotFound,
            429 => ErrorKind::RateLimited {
                retry_after_ms: None,
            },
            _ => ErrorKind::Other(err.to_string()),
        };
    }
    ErrorKind::Network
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
    fn unavailable_event_maps_to_not_found() {
        assert_eq!(
            ExtrasError::EventUnavailable("not found".into()).kind(),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn other_failures_map_to_other() {
        let kind = ExtrasError::Task("panicked".into()).kind();
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }
}
