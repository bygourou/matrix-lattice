//! Errors of the timeline area, and how they map to what the UI can show.

use matrix_sdk::HttpError;
use matrix_sdk_ui::timeline::Error as TimelineSdkError;

use crate::api::ErrorKind;

/// A failure of a timeline command.
#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    /// No client: not logged in.
    #[error("not logged in")]
    NotLoggedIn,
    /// The client does not know this room.
    #[error("room not found")]
    RoomNotFound,
    /// The id is not a valid event id.
    #[error("invalid event id")]
    InvalidEventId,
    /// The timestamp is out of the range the protocol accepts.
    #[error("invalid timestamp")]
    InvalidTimestamp,
    /// The homeserver does not know the endpoint (`M_UNRECOGNIZED`). It is not a missing room
    /// or event, so it is not reported as not found.
    #[error("endpoint not recognized by the homeserver")]
    Unrecognized,
    /// The message body is blank.
    #[error("empty message")]
    EmptyMessage,
    /// The attachment's file name is blank.
    #[error("empty file name")]
    EmptyFileName,
    /// The attachment has no bytes.
    #[error("empty file")]
    EmptyFile,
    /// The attachment's MIME type does not parse.
    #[error("invalid mime type")]
    InvalidMimeType,
    /// The attachment is bigger than the homeserver takes.
    #[error("file too large: the server takes at most {max} bytes")]
    FileTooLarge {
        /// The upload limit of the homeserver, in bytes.
        max: u64,
    },
    /// The room is known but not joined: its events are not read.
    #[error("room not joined")]
    NotJoined,
    /// The event is encrypted and the account cannot decrypt it.
    #[error("event is encrypted and cannot be decrypted")]
    Encrypted,
    /// The event has no text to show (not a text message, or redacted).
    #[error("event has no text")]
    NoText,
    /// The sender of the event is ignored by the account, so its text is not shown.
    #[error("sender is ignored")]
    Ignored,
    /// The event is in an encrypted room, and the room showing the quote is not encrypted.
    #[error("event is in an encrypted room")]
    EncryptedRoom,
    /// The timeline refused the operation.
    #[error(transparent)]
    Timeline(#[from] TimelineSdkError),
    /// A request to the homeserver failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
}

impl TimelineError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::RoomNotFound | Self::NotJoined | Self::Ignored => ErrorKind::NotFound,
            Self::EncryptedRoom => ErrorKind::Forbidden,
            Self::Encrypted => ErrorKind::Crypto,
            Self::NoText
            | Self::InvalidEventId
            | Self::InvalidTimestamp
            | Self::Unrecognized
            | Self::EmptyMessage
            | Self::EmptyFileName
            | Self::EmptyFile
            | Self::InvalidMimeType
            | Self::FileTooLarge { .. } => ErrorKind::Other(self.to_string()),
            Self::Timeline(TimelineSdkError::EventNotInTimeline(_)) => ErrorKind::NotFound,
            Self::Timeline(TimelineSdkError::Sdk(err)) => sdk_kind(err),
            Self::Timeline(_) => ErrorKind::Other(self.to_string()),
            Self::Sdk(err) => sdk_kind(err),
        }
    }
}

/// Maps an SDK failure: a homeserver refusal keeps its status, a missing login is `Auth`.
fn sdk_kind(err: &matrix_sdk::Error) -> ErrorKind {
    match err {
        matrix_sdk::Error::Http(http) => http_kind(http),
        matrix_sdk::Error::AuthenticationRequired => ErrorKind::Auth,
        _ => ErrorKind::Other(err.to_string()),
    }
}

/// Same mapping as `session::error` (kept private there): status codes, then network.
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
    use matrix_sdk::HttpError;
    use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
    use matrix_sdk::ruma::api::error::{
        ErrorBody, ErrorKind as MatrixErrorKind, FromHttpResponseError, StandardErrorBody,
    };
    use matrix_sdk::ruma::event_id;
    use matrix_sdk_ui::timeline::TimelineEventItemId;
    use reqwest::StatusCode;

    use super::*;

    /// A homeserver error response with the given status, as the SDK reports it.
    fn api_error(status: StatusCode) -> TimelineError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Unknown,
            "test".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        let http = HttpError::Api(Box::new(FromHttpResponseError::Server(response)));
        TimelineError::Sdk(matrix_sdk::Error::Http(Box::new(http)))
    }

    #[test]
    fn status_codes_map_to_kinds() {
        assert_eq!(api_error(StatusCode::UNAUTHORIZED).kind(), ErrorKind::Auth);
        assert_eq!(
            api_error(StatusCode::FORBIDDEN).kind(),
            ErrorKind::Forbidden
        );
        assert_eq!(api_error(StatusCode::NOT_FOUND).kind(), ErrorKind::NotFound);
        assert_eq!(
            api_error(StatusCode::TOO_MANY_REQUESTS).kind(),
            ErrorKind::RateLimited {
                retry_after_ms: None
            }
        );
    }

    #[test]
    fn other_status_maps_to_other() {
        let kind = api_error(StatusCode::INTERNAL_SERVER_ERROR).kind();
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[test]
    fn not_logged_in_and_unknown_room() {
        assert_eq!(TimelineError::NotLoggedIn.kind(), ErrorKind::Auth);
        assert_eq!(TimelineError::RoomNotFound.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn missing_authentication_maps_to_auth() {
        let err = TimelineError::Sdk(matrix_sdk::Error::AuthenticationRequired);
        assert_eq!(err.kind(), ErrorKind::Auth);
    }

    #[test]
    fn validation_errors_keep_their_messages() {
        let cases = [
            (TimelineError::InvalidEventId, "invalid event id"),
            (TimelineError::InvalidTimestamp, "invalid timestamp"),
            (TimelineError::EmptyMessage, "empty message"),
            (TimelineError::EmptyFileName, "empty file name"),
            (TimelineError::EmptyFile, "empty file"),
            (TimelineError::InvalidMimeType, "invalid mime type"),
            (
                TimelineError::FileTooLarge { max: 3 },
                "file too large: the server takes at most 3 bytes",
            ),
        ];
        for (err, message) in cases {
            assert_eq!(err.kind(), ErrorKind::Other(message.to_owned()));
        }
    }

    #[test]
    fn event_not_in_timeline_maps_to_not_found() {
        let id = TimelineEventItemId::EventId(event_id!("$gone:localhost").to_owned());
        let err = TimelineError::Timeline(TimelineSdkError::EventNotInTimeline(id));
        assert_eq!(err.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn quote_refusals_map_to_their_kinds() {
        assert_eq!(TimelineError::NotJoined.kind(), ErrorKind::NotFound);
        assert_eq!(TimelineError::Ignored.kind(), ErrorKind::NotFound);
        assert_eq!(TimelineError::Encrypted.kind(), ErrorKind::Crypto);
        assert_eq!(TimelineError::EncryptedRoom.kind(), ErrorKind::Forbidden);
        assert_eq!(
            TimelineError::NoText.kind(),
            ErrorKind::Other(TimelineError::NoText.to_string())
        );
    }
}
