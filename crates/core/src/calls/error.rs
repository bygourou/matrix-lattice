//! Errors of the calls area, and how they map to what the UI can show.

use matrix_sdk::HttpError;

use crate::api::ErrorKind;

/// A failure of a calls command.
#[derive(Debug, thiserror::Error)]
pub enum CallsError {
    /// A request to the homeserver failed.
    #[error(transparent)]
    Http(#[from] HttpError),
    /// Another SDK call failed (OpenID token, state event).
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// The homeserver advertises no LiveKit service, so the call cannot connect.
    #[error("the homeserver advertises no LiveKit service")]
    NoLiveKitTransport,
    /// The LiveKit JWT service answered with an error status.
    #[error("the LiveKit JWT service refused the request (HTTP {status})")]
    GrantRejected {
        /// The HTTP status of the refusal.
        status: u16,
    },
    /// The LiveKit JWT service could not be reached.
    #[error("cannot reach the LiveKit JWT service: {0}")]
    Transport(String),
    /// The LiveKit JWT service answered with something that is not a grant.
    #[error("the LiveKit JWT service sent an invalid grant")]
    InvalidGrant,
    /// A user, room or device ID is not valid.
    #[error("invalid identifier: {0}")]
    InvalidId(String),
    /// The HTTP client of the grant requests could not be built, or the proxy setting is not usable.
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
    /// A JSON body could not be built or read.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A step of the join before the membership did not answer in time.
    #[error("no answer in time: {0}")]
    Timeout(&'static str),
    /// The LiveKit room could not be connected.
    #[error("cannot connect to the LiveKit room: {0}")]
    Live(String),
    /// No account is logged in, so there is no user or device to join with.
    #[error("no account is logged in")]
    NotLoggedIn,
    /// The room of the call is not known to the client.
    #[error("the room is not known to the client")]
    NoRoom,
    /// This device is not in the call of the room.
    #[error("this device is not in the call")]
    NotJoined,
    /// No camera can be used: none is configured, or it cannot start.
    #[error("no camera is available")]
    CameraUnavailable,
    /// The call keys cannot be made, installed or sent.
    #[error("call encryption failed: {0}")]
    Encryption(String),
    /// No screen can be shared: none is configured, or the source cannot start.
    #[error("no screen can be shared")]
    ScreenUnavailable,
}

impl CallsError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Http(err) => http_kind(err),
            Self::Sdk(err) => sdk_kind(err),
            Self::GrantRejected { status } => grant_kind(*status),
            Self::Transport(_) | Self::Timeout(_) => ErrorKind::Network,
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::NoRoom => ErrorKind::NotFound,
            Self::NoLiveKitTransport
            | Self::InvalidGrant
            | Self::InvalidId(_)
            | Self::Client(_)
            | Self::Json(_)
            | Self::Live(_)
            | Self::NotJoined
            | Self::CameraUnavailable
            | Self::ScreenUnavailable
            | Self::Encryption(_) => ErrorKind::Other(self.to_string()),
        }
    }
}

/// Maps a matrix-sdk failure: HTTP failures by [`http_kind`], the rest to `Other`.
fn sdk_kind(err: &matrix_sdk::Error) -> ErrorKind {
    match err {
        matrix_sdk::Error::Http(err) => http_kind(err),
        other => ErrorKind::Other(other.to_string()),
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

/// Maps a status of the LiveKit JWT service: the same rule as the homeserver's errors.
fn grant_kind(status: u16) -> ErrorKind {
    match status {
        401 => ErrorKind::Auth,
        403 => ErrorKind::Forbidden,
        404 => ErrorKind::NotFound,
        429 => ErrorKind::RateLimited {
            retry_after_ms: None,
        },
        _ => ErrorKind::Other(format!("LiveKit JWT service: HTTP {status}")),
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
    fn api_http(status: StatusCode) -> HttpError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Unknown,
            "test".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        HttpError::Api(Box::new(FromHttpResponseError::Server(response)))
    }

    #[test]
    fn homeserver_status_codes_map_to_kinds() {
        let kind = |status| CallsError::Http(api_http(status)).kind();

        assert_eq!(kind(StatusCode::UNAUTHORIZED), ErrorKind::Auth);
        assert_eq!(kind(StatusCode::FORBIDDEN), ErrorKind::Forbidden);
        assert_eq!(kind(StatusCode::NOT_FOUND), ErrorKind::NotFound);
        assert_eq!(
            kind(StatusCode::TOO_MANY_REQUESTS),
            ErrorKind::RateLimited {
                retry_after_ms: None
            }
        );
    }

    #[test]
    fn other_homeserver_status_maps_to_other() {
        let kind = CallsError::Http(api_http(StatusCode::INTERNAL_SERVER_ERROR)).kind();
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[test]
    fn grant_refusal_maps_by_status() {
        let kind = |status| CallsError::GrantRejected { status }.kind();

        assert_eq!(kind(401), ErrorKind::Auth);
        assert_eq!(kind(404), ErrorKind::NotFound);
        assert!(matches!(kind(500), ErrorKind::Other(_)));
    }

    #[test]
    fn unreachable_jwt_service_maps_to_network() {
        let err = CallsError::Transport("connection refused".to_owned());
        assert_eq!(err.kind(), ErrorKind::Network);
    }

    #[test]
    fn missing_transport_maps_to_other() {
        assert!(matches!(
            CallsError::NoLiveKitTransport.kind(),
            ErrorKind::Other(_)
        ));
    }
}
