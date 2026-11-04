//! Errors of the media area, and how they map to what the UI can show.

use matrix_sdk::HttpError;

use crate::api::ErrorKind;

/// A failure of a media command.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// No session: downloads need a logged-in client.
    #[error("not logged in")]
    NotLoggedIn,
    /// The `source_json` of a media reference is not an SDK media source.
    #[error("invalid media source: {0}")]
    BadSource(#[from] serde_json::Error),
    /// The SDK failed to download or decrypt the media.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// The disk cache could not be read or written.
    #[error("media cache: {0}")]
    Io(#[from] std::io::Error),
    /// The blurhash is invalid, or the size asked for is out of bounds.
    #[error("blurhash: {0}")]
    Blurhash(String),
    /// The cache file name for this URI would be longer than the limit; not cached.
    #[error("media key too long: {0} bytes")]
    KeyTooLong(usize),
    /// The ciphertext could not be decrypted: wrong keys, or the hash does not match.
    #[error("media decryption: {0}")]
    Decrypt(String),
}

impl MediaError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::Decrypt(_) => ErrorKind::Crypto,
            Self::BadSource(_) | Self::Io(_) | Self::Blurhash(_) | Self::KeyTooLong(_) => {
                ErrorKind::Other(self.to_string())
            }
            Self::Sdk(err) => sdk_kind(err),
        }
    }
}

/// Maps an SDK failure: HTTP failures by status code or transport, the rest to other.
fn sdk_kind(err: &matrix_sdk::Error) -> ErrorKind {
    match err {
        matrix_sdk::Error::Http(http) => http_kind(http),
        _ => ErrorKind::Other(err.to_string()),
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
    fn api_error(status: StatusCode) -> MediaError {
        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::Unknown,
            "test".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(status, body);
        let response = UiaaResponse::MatrixError(matrix);
        MediaError::Sdk(matrix_sdk::Error::Http(Box::new(HttpError::Api(Box::new(
            FromHttpResponseError::Server(response),
        )))))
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
    fn local_failures_map_to_other_or_auth() {
        assert_eq!(MediaError::NotLoggedIn.kind(), ErrorKind::Auth);
        let blurhash = MediaError::Blurhash("bad".to_owned()).kind();
        assert!(matches!(blurhash, ErrorKind::Other(_)), "{blurhash:?}");
    }
}
