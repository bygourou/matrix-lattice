//! Errors of the rooms area, and how they map to what the UI can show.

use matrix_sdk::HttpError;
use matrix_sdk::ruma::api::error::{ErrorBody, StandardErrorBody};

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

    /// The category a failed slash command shows: a request failure by [`http_kind_with_message`],
    /// the rest as [`Self::kind`].
    pub fn command_kind(&self) -> ErrorKind {
        match self {
            Self::Http(err) => http_kind_with_message(err),
            other => other.kind(),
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

/// Like [`http_kind`], for the commands the composer runs: a 403 or 404 that carries the server's
/// own message is `Other(message)`, so the toast says why ("@x is already in the room"). Without a
/// message it is the plain kind.
fn http_kind_with_message(err: &HttpError) -> ErrorKind {
    if let Some(api) = err.as_client_api_error()
        && matches!(api.status_code.as_u16(), 403 | 404)
        && let ErrorBody::Standard(StandardErrorBody { message, .. }) = &api.body
        && !message.trim().is_empty()
    {
        return ErrorKind::Other(message.clone());
    }
    http_kind(err)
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

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
    use matrix_sdk::ruma::api::error::{
        ErrorBody, ErrorKind as MatrixErrorKind, FromHttpResponseError, StandardErrorBody,
    };
    use reqwest::StatusCode;

    use super::*;

    /// A homeserver error response with the given status and server message, as the SDK reports
    /// it.
    fn server_error(status: StatusCode, message: &str) -> RoomsError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Forbidden,
            message.to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        RoomsError::Http(HttpError::Api(Box::new(FromHttpResponseError::Server(
            response,
        ))))
    }

    #[test]
    fn forbidden_with_a_message_carries_the_message() {
        let err = server_error(StatusCode::FORBIDDEN, "@x:s is already in the room");

        assert_eq!(
            err.command_kind(),
            ErrorKind::Other("@x:s is already in the room".to_owned())
        );
    }

    #[test]
    fn forbidden_without_a_message_keeps_the_kind() {
        assert_eq!(
            server_error(StatusCode::FORBIDDEN, "").command_kind(),
            ErrorKind::Forbidden
        );
        assert_eq!(
            server_error(StatusCode::FORBIDDEN, "   ").command_kind(),
            ErrorKind::Forbidden
        );
    }

    #[test]
    fn not_found_with_a_message_carries_the_message() {
        let err = server_error(StatusCode::NOT_FOUND, "no such user");

        assert_eq!(
            err.command_kind(),
            ErrorKind::Other("no such user".to_owned())
        );
    }

    #[test]
    fn other_statuses_and_plain_kind_are_unchanged() {
        assert_eq!(
            server_error(StatusCode::UNAUTHORIZED, "bad token").command_kind(),
            ErrorKind::Auth
        );
        // The non-command path keeps the plain category, whatever the message says.
        assert_eq!(
            server_error(StatusCode::FORBIDDEN, "nope").kind(),
            ErrorKind::Forbidden
        );
    }
}
