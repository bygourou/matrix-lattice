//! Errors of the session area, and how they map to what the UI can show.

use matrix_sdk::{ClientBuildError, HttpError};

use crate::api::ErrorKind;

/// A failure of a session command.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The homeserver could not be resolved or built.
    #[error("cannot reach homeserver: {0}")]
    Build(#[from] ClientBuildError),
    /// A request to the homeserver failed.
    #[error(transparent)]
    Http(#[from] HttpError),
}

impl SessionError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Build(ClientBuildError::AutoDiscovery(_) | ClientBuildError::Http(_)) => {
                ErrorKind::Network
            }
            Self::Build(_) => ErrorKind::Other(self.to_string()),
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

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
    use matrix_sdk::ruma::api::error::{
        ErrorBody, ErrorKind as MatrixErrorKind, FromHttpResponseError, StandardErrorBody,
    };
    use reqwest::StatusCode;

    use super::*;

    /// A homeserver error response with the given status, as the SDK reports it.
    fn api_error(status: StatusCode) -> SessionError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Unknown,
            "test".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        SessionError::Http(HttpError::Api(Box::new(FromHttpResponseError::Server(
            response,
        ))))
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
    fn invalid_server_name_maps_to_other() {
        let err = SessionError::Build(ClientBuildError::InvalidServerName);
        assert!(matches!(err.kind(), ErrorKind::Other(_)));
    }
}
