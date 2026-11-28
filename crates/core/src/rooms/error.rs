//! Errors of the rooms area, and how they map to what the UI can show.

use matrix_sdk::HttpError;

use crate::api::ErrorKind;

/// A failure of a rooms command.
#[derive(Debug, thiserror::Error)]
pub enum RoomsError {
    /// The room is not known locally.
    #[error("room not found")]
    RoomNotFound,
    /// The action needs a logged-in client.
    #[error("not logged in")]
    NotLoggedIn,
    /// An SDK call failed.
    #[error("{0}")]
    Sdk(String),
    /// A request to the homeserver failed.
    #[error(transparent)]
    Http(#[from] HttpError),
    /// The content or the event type given cannot be used: empty, not JSON, not an object.
    #[error("{0}")]
    InvalidContent(String),
    /// The space of a bulk action is not joined or its children could not be read.
    #[error("space not readable")]
    SpaceUnreadable,
    /// A request of a bulk action did not answer in time.
    #[error("request timed out")]
    Timeout,
    /// A room has unread messages but no known latest event, so no receipt can be sent.
    #[error("no event to mark read")]
    NoReceiptTarget,
    /// The chat export failed: reading the room, writing the file, or the output format.
    #[error("{0}")]
    Export(String),
    /// The chat export was cancelled before it finished.
    #[error("export cancelled")]
    ExportCancelled,
    /// Our power level does not allow editing the space's children.
    #[error("space not editable")]
    NotEditable,
}

impl RoomsError {
    /// Maps an SDK failure: request failures keep their HTTP cause, the rest is text.
    pub fn from_sdk(err: matrix_sdk::Error) -> Self {
        match err {
            matrix_sdk::Error::Http(http) => Self::Http(*http),
            other => Self::Sdk(other.to_string()),
        }
    }

    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::RoomNotFound | Self::SpaceUnreadable => ErrorKind::NotFound,
            Self::NotEditable => ErrorKind::Forbidden,
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::Timeout => ErrorKind::Network,
            Self::NoReceiptTarget | Self::ExportCancelled => ErrorKind::Other(self.to_string()),
            Self::Sdk(message) | Self::InvalidContent(message) | Self::Export(message) => {
                ErrorKind::Other(message.clone())
            }
            Self::Http(err) => http_kind(err),
        }
    }
}

/// Maps a request failure: Matrix errors by status code, transport errors to network.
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
