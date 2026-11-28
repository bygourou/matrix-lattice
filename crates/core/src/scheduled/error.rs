//! Errors of the scheduled area, and how they map to what the UI can show.

use matrix_sdk::HttpError;

use crate::api::ErrorKind;

/// A failure of a scheduled-send command or of a due send.
#[derive(Debug, thiserror::Error)]
pub enum ScheduledError {
    /// No account is logged in, so there is no client to send with.
    #[error("not logged in")]
    NotLoggedIn,
    /// The room is not known to the client.
    #[error("room not found: {0}")]
    RoomNotFound(String),
    /// No scheduled message has this ID.
    #[error("scheduled message not found")]
    NotFound,
    /// The scheduled-messages file could not be read or written.
    #[error("scheduled messages file I/O failed: {0}")]
    Io(String),
    /// The scheduled-messages file exists but is not a list of messages. It is left untouched.
    #[error("scheduled messages file is corrupt: {0}")]
    Corrupt(String),
    /// The time is not in the future: the message would be due at once, so it is refused.
    #[error("the time is not in the future")]
    NotInFuture,
    /// The message is being sent now: it cannot be cancelled or sent again until that ends.
    #[error("the message is being sent")]
    InFlight,
    /// A homeserver request failed.
    #[error("request failed: {0}")]
    Http(#[from] HttpError),
    /// An SDK call failed (sending a message).
    #[error("send failed: {0}")]
    Sdk(#[from] matrix_sdk::Error),
    /// The message could not be encoded as JSON.
    #[error("cannot encode the message: {0}")]
    Encode(#[from] serde_json::Error),
}

impl ScheduledError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::RoomNotFound(_) | Self::NotFound => ErrorKind::NotFound,
            Self::Http(err) => http_kind(err),
            Self::Sdk(matrix_sdk::Error::Http(err)) => http_kind(err),
            _ => ErrorKind::Other(self.to_string()),
        }
    }
}

/// Maps a request failure: Matrix errors by status code, transport errors to network.
/// Mirrors `settings/error.rs` `http_kind`: keep the two in step.
fn http_kind(err: &HttpError) -> ErrorKind {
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
    match err {
        HttpError::Reqwest(_) => ErrorKind::Network,
        _ => ErrorKind::Other(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_logged_in_is_an_auth_error() {
        assert_eq!(ScheduledError::NotLoggedIn.kind(), ErrorKind::Auth);
    }

    #[test]
    fn unknown_message_is_not_found() {
        assert_eq!(ScheduledError::NotFound.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn io_failure_is_other_with_its_message() {
        let kind = ScheduledError::Io("disk full".to_owned()).kind();
        assert!(matches!(kind, ErrorKind::Other(text) if text.contains("disk full")));
    }
}
