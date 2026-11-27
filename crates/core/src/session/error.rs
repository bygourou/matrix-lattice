//! Errors of the session area, and how they map to what the UI can show.

use matrix_sdk::authentication::oauth::OAuthError;
use matrix_sdk::{ClientBuildError, HttpError};

use crate::api::ErrorKind;
use crate::ports::PortError;

/// A failure of a session command.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The homeserver could not be resolved or built.
    #[error("cannot reach homeserver: {0}")]
    Build(#[from] ClientBuildError),
    /// A request to the homeserver failed.
    #[error(transparent)]
    Http(#[from] HttpError),
    /// The login request failed. A 403 here means wrong credentials.
    #[error("login failed: {0}")]
    Login(matrix_sdk::Error),
    /// Another SDK call failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// A login was requested while a session is already active.
    #[error("already logged in")]
    AlreadyLoggedIn,
    /// The account is open in another core of this process: its store is in use, so it is not
    /// opened or erased again.
    #[error("account already open")]
    AccountOpen,
    /// The browser login was not finished in time.
    #[error("login timed out")]
    LoginTimedOut,
    /// There is no session to save or log out of.
    #[error("not logged in")]
    NotLoggedIn,
    /// The session is of a type this build does not store.
    #[error("unsupported session type")]
    UnsupportedSession,
    /// The redirect of a browser login does not carry the state of that login.
    #[error("the login response does not match this login")]
    OidcStateMismatch,
    /// The user or the provider refused the OIDC login (the redirect carries an `error`).
    #[error("the login was refused: {0}")]
    OidcDenied(String),
    /// Registering the OIDC client or starting the authorization failed.
    #[error("OIDC login failed: {0}")]
    Oidc(#[from] OAuthError),
    /// No account is saved, so there is nothing to restore or re-authenticate.
    #[error("no saved account")]
    NoSavedAccount,
    /// The account signs in through the browser, so a password cannot re-authenticate it.
    #[error("this account signs in through the browser: use ReauthOidc")]
    OidcAccount,
    /// The account signs in with a password, so the browser cannot re-authenticate it.
    #[error("this account signs in with a password: use ReauthPassword")]
    PasswordAccount,
    /// The browser re-login got another device than the saved account has: its store does not
    /// belong to that device, so the login is refused.
    #[error("the server issued another device for this login")]
    DeviceChanged,
    /// The saved session holds a user or device ID that is not valid.
    #[error("saved session is invalid: {0}")]
    InvalidSaved(String),
    /// The account command needs a running session, and there is none.
    #[error("no session is running")]
    NoClient,
    /// The password of an account command is wrong (the UIA step was refused).
    #[error("the password is wrong")]
    WrongPassword,
    /// The server asks for an account command's UIA step without a password flow, so the
    /// password is not sent.
    #[error("the server does not offer password authentication")]
    PasswordAuthUnsupported,
    /// The homeserver refused the change because the third-party ID is not validated yet. Carries
    /// the server's message.
    #[error("the third-party ID is not validated yet: {0}")]
    ThreepidNotValidated(String),
    /// The validation session of an email is not valid (its client secret or session ID).
    #[error("invalid email validation: {0}")]
    InvalidValidation(String),
    /// The avatar's MIME type does not parse.
    #[error("invalid image type: {0}")]
    InvalidMime(String),
    /// A device rename with a blank name: the server is not asked.
    #[error("the device name is blank")]
    BlankDeviceName,
    /// A sign-out with no device listed: the server is not asked.
    #[error("no device to sign out")]
    NoDevices,
    /// A sign-out that lists our own device: the server is not asked. Log out instead.
    #[error("the current device is signed out with logout")]
    OwnDeviceRefused,
    /// A registration answer with no registration in progress.
    #[error("no registration in progress")]
    NoRegistration,
    /// The answer does not match the stage the server asked for.
    #[error("the answer does not match the registration stage")]
    StageMismatch,
    /// A password reset set without a link requested first.
    #[error("no password reset in progress")]
    NoReset,
    /// The keyring failed.
    #[error(transparent)]
    Port(#[from] PortError),
    /// Reading or writing the local store failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The account index or a saved session is not valid JSON.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A blocking keyring task did not finish.
    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
    /// The local search index of the account cannot be opened (keyring or files).
    #[error("search index: {0}")]
    SearchIndex(String),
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
            // Wrong credentials are the login's 403 (`M_FORBIDDEN`), not a refused action.
            Self::Login(matrix_sdk::Error::Http(err)) if status(err) == Some(403) => {
                ErrorKind::Auth
            }
            Self::Login(err) | Self::Sdk(err) => sdk_kind(err),
            Self::AlreadyLoggedIn => ErrorKind::Other("already logged in".to_owned()),
            Self::AccountOpen => ErrorKind::Other("account already open".to_owned()),
            Self::PasswordAuthUnsupported => {
                ErrorKind::Other("password auth not offered".to_owned())
            }
            Self::NoSavedAccount => ErrorKind::NotFound,
            Self::OidcDenied(_) | Self::NoClient | Self::WrongPassword => ErrorKind::Auth,
            Self::NotLoggedIn
            | Self::LoginTimedOut
            | Self::UnsupportedSession
            | Self::OidcStateMismatch
            | Self::Oidc(_)
            | Self::OidcAccount
            | Self::PasswordAccount
            | Self::DeviceChanged
            | Self::InvalidSaved(_)
            | Self::ThreepidNotValidated(_)
            | Self::InvalidValidation(_)
            | Self::InvalidMime(_)
            | Self::BlankDeviceName
            | Self::NoDevices
            | Self::OwnDeviceRefused
            | Self::NoRegistration
            | Self::StageMismatch
            | Self::NoReset
            | Self::Port(_)
            | Self::Io(_)
            | Self::Json(_)
            | Self::Task(_)
            | Self::SearchIndex(_) => ErrorKind::Other(self.to_string()),
        }
    }
}

/// HTTP status of a Matrix error response, `None` for transport errors.
fn status(err: &HttpError) -> Option<u16> {
    err.as_client_api_error()
        .map(|api| api.status_code.as_u16())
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

    fn api_error(status: StatusCode) -> SessionError {
        SessionError::Http(api_http(status))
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

    #[test]
    fn forbidden_login_maps_to_auth() {
        let err = SessionError::Login(matrix_sdk::Error::Http(Box::new(api_http(
            StatusCode::FORBIDDEN,
        ))));

        assert_eq!(err.kind(), ErrorKind::Auth);
    }

    #[test]
    fn forbidden_request_outside_login_maps_to_forbidden() {
        let err = SessionError::Sdk(matrix_sdk::Error::Http(Box::new(api_http(
            StatusCode::FORBIDDEN,
        ))));

        assert_eq!(err.kind(), ErrorKind::Forbidden);
    }

    #[test]
    fn account_open_maps_to_other() {
        assert_eq!(
            SessionError::AccountOpen.kind(),
            ErrorKind::Other("account already open".to_owned())
        );
    }

    #[test]
    fn already_logged_in_maps_to_other() {
        assert_eq!(
            SessionError::AlreadyLoggedIn.kind(),
            ErrorKind::Other("already logged in".to_owned())
        );
    }
}
