//! Errors of the settings area, and how they map to what the UI can show.

use matrix_sdk::HttpError;

use crate::api::ErrorKind;

/// A failure of a settings command.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The local settings file could not be read or written.
    #[error("settings file I/O failed: {0}")]
    Io(String),
    /// The local settings file exists but is not a JSON object. It is left untouched.
    #[error("settings file is corrupt: {0}")]
    Corrupt(String),
    /// The account settings could not be read from or written to the server.
    #[error("account settings request failed: {0}")]
    Server(#[from] matrix_sdk::Error),
    /// The account settings on the server, or the value to send, is not a JSON object.
    #[error("account settings are malformed: {0}")]
    Malformed(String),
    /// No account is logged in, so there is no account data to read or write.
    #[error("not logged in")]
    NoSession,
    /// The server supports none of the invite rules this client writes.
    #[error("the server supports no invite rule")]
    Unsupported,
}

impl SettingsError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Server(matrix_sdk::Error::Http(err)) => http_kind(err),
            Self::NoSession => ErrorKind::Auth,
            _ => ErrorKind::Other(self.to_string()),
        }
    }
}

/// Maps a request failure: Matrix errors by status code, transport errors to network.
/// Duplicates `session/error.rs` `http_kind` (not ours to edit): keep the two in step.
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

    #[test]
    fn errors_map_to_other_with_message() {
        let kind = SettingsError::Io("disk full".to_owned()).kind();

        assert_eq!(
            kind,
            ErrorKind::Other("settings file I/O failed: disk full".to_owned())
        );
    }

    /// A homeserver error response with the given status, as the SDK reports it.
    fn server_error(status: StatusCode) -> SettingsError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Unknown,
            "test".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        SettingsError::Server(matrix_sdk::Error::Http(Box::new(HttpError::Api(Box::new(
            FromHttpResponseError::Server(response),
        )))))
    }

    #[test]
    fn server_status_codes_map_like_session_errors() {
        assert_eq!(
            server_error(StatusCode::UNAUTHORIZED).kind(),
            ErrorKind::Auth
        );
        assert_eq!(
            server_error(StatusCode::FORBIDDEN).kind(),
            ErrorKind::Forbidden
        );
        assert_eq!(
            server_error(StatusCode::NOT_FOUND).kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            server_error(StatusCode::TOO_MANY_REQUESTS).kind(),
            ErrorKind::RateLimited {
                retry_after_ms: None
            }
        );
        assert!(matches!(
            server_error(StatusCode::INTERNAL_SERVER_ERROR).kind(),
            ErrorKind::Other(_)
        ));
    }

    #[test]
    fn malformed_maps_to_other() {
        let kind = SettingsError::Malformed("not an object".to_owned()).kind();
        assert!(matches!(kind, ErrorKind::Other(_)));
    }
}
