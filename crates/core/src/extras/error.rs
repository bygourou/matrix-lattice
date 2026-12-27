//! Errors of the extras area, and how they map to what the UI can show.

use crate::api::ErrorKind;
use crate::api::extras::USER_NOTES_TOO_LARGE;

/// A failure of an extras command.
#[derive(Debug, thiserror::Error)]
pub enum ExtrasError {
    /// No account is logged in, so there is no store to open.
    #[error("not logged in")]
    NoAccount,
    /// The logged-in account changed while the work was running: its answer is dropped.
    #[error("account changed")]
    AccountChanged,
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
    /// The account has no API key for the GIF provider: the search cannot be sent.
    #[error("no API key for the GIF provider")]
    GifKeyMissing,
    /// A GIF provider or a preview server answered with an error status.
    #[error("HTTP status {0}")]
    Http(u16),
    /// The request did not get an answer: connection, timeout, TLS or a body that was cut.
    #[error("network: {0}")]
    Network(String),
    /// A GIF provider answered with data this build does not understand.
    #[error("unexpected answer from the GIF provider: {0}")]
    Provider(String),
    /// A GIF provider is temporarily busy and asks to try again later.
    #[error("the provider is busy, try again")]
    ProviderBusy,
    /// The URL is not `https://`, so it is not fetched.
    #[error("refused a URL that is not https: {0}")]
    InsecureUrl(String),
    /// The feature (the GIF picker, the message subscriptions) is off for the account: nothing is
    /// sent to a provider and nothing is written.
    #[error("the feature is off for this account")]
    FeatureOff,
    /// The GIF is not one this app accepts: its host is not a provider's, or it is not an image.
    #[error("the GIF is not one this app accepts")]
    InvalidGif,
    /// The answer or the image is bigger than the cap for it.
    #[error("the content is larger than the limit")]
    TooLarge,
    /// The GIF search query is blank once trimmed.
    #[error("the GIF search query is empty")]
    EmptyQuery,
    /// A GIF stored as JSON could not be read or written.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A subscription command has a word or a room that is not allowed. The reason is a fixed
    /// text: it never contains the word.
    #[error("invalid subscription: {0}")]
    InvalidSubscription(&'static str),
    /// The subscription is unknown to the account (removed, or never created).
    #[error("subscription not found")]
    SubscriptionNotFound,
    /// An Autocorrect setting or rule is not allowed. The reason is a fixed text: it never contains
    /// the value.
    #[error("invalid autocorrect setting: {0}")]
    InvalidAutocorrect(&'static str),
    /// The LanguageTool server answered with data this build does not understand. The reason is a
    /// fixed text: it never contains the answer.
    #[error("unexpected answer from the spelling server: {0}")]
    CheckerAnswer(&'static str),
    /// A theme name or text is not allowed, or a bundled theme is changed. The reason is a fixed
    /// text: it never contains the name or the text.
    #[error("invalid theme: {0}")]
    InvalidTheme(&'static str),
    /// A theme URL is not allowed (not `https://`, credentials, no host). The reason is a fixed
    /// text: it never contains the URL.
    #[error("invalid theme URL: {0}")]
    InvalidThemeUrl(&'static str),
    /// The theme is unknown to the account (deleted, or never added).
    #[error("theme not found")]
    ThemeNotFound,
    /// The value is not one the choice allows. The reason is a fixed text: it never contains the
    /// value.
    #[error("invalid choice: {0}")]
    InvalidChoice(&'static str),
    /// The room is unknown to the logged-in client, so its notification mode cannot be read or set.
    #[error("room not found")]
    RoomNotFound,
    /// The SDK refused to read or change the notification mode of a room.
    #[error("notification settings: {0}")]
    NotificationSettings(String),
    /// A text rule has a pattern or a replacement that is not allowed, or the list is full. The
    /// reason is a fixed text: it never contains the text of the rule.
    #[error("invalid text rule: {0}")]
    InvalidTextRule(&'static str),
    /// The text rule is unknown to the account (removed, or never added).
    #[error("text rule not found")]
    TextRuleNotFound,
    /// A Split long messages setting is not allowed. The reason is a fixed text: it never
    /// contains the value.
    #[error("invalid split setting: {0}")]
    InvalidSplit(&'static str),
    /// A custom command is not allowed. The reason is a fixed text: it never contains the text
    /// of the command.
    #[error("invalid custom command: {0}")]
    InvalidCustomCommand(&'static str),
    /// The custom command is unknown to the account (removed, or never added).
    #[error("custom command not found")]
    CustomCommandNotFound,
    /// A notification sound file is not allowed (wrong format, empty, too large or bad name). The
    /// reason is a fixed text: it never contains the file name or its bytes.
    #[error("invalid notification sound: {0}")]
    InvalidSound(&'static str),
    /// A reminder is not allowed (its time has passed, or the account keeps too many). The reason
    /// is a fixed text.
    #[error("invalid reminder: {0}")]
    InvalidReminder(&'static str),
    /// A user note is longer than the allowed length. The reason is a fixed text: it never
    /// contains the note.
    #[error("invalid user note: {0}")]
    InvalidUserNote(&'static str),
    /// A user note or the whole notes account data content exceeds its byte budget.
    #[error("user notes too large")]
    UserNotesTooLarge,
    /// A folder or a label is not allowed (its name, or too many of them). The reason is a fixed
    /// text: it never contains the name.
    #[error("invalid folder or label: {0}")]
    InvalidFolder(&'static str),
    /// The folder or the label is unknown to the account (deleted, or never created).
    #[error("folder or label not found")]
    FolderNotFound,
    /// A code host name is not allowed, is built in, or is already in the list. The reason is a
    /// fixed text: it never contains the host.
    #[error("invalid code host: {0}")]
    InvalidCodeHost(&'static str),
    /// The code host is not one the settings hold (not built in and never added).
    #[error("code host not found")]
    CodeHostNotFound,
}

impl ExtrasError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NoAccount | Self::GifKeyMissing => ErrorKind::Auth,
            Self::Unreadable(_) | Self::KeyMissing | Self::NotDecrypted => ErrorKind::Crypto,
            Self::EventUnavailable(_)
            | Self::SubscriptionNotFound
            | Self::ThemeNotFound
            | Self::TextRuleNotFound
            | Self::CodeHostNotFound
            | Self::CustomCommandNotFound
            | Self::RoomNotFound
            | Self::FolderNotFound => ErrorKind::NotFound,
            Self::InvalidFolder(_) => ErrorKind::Forbidden,
            Self::Sdk(err) => sdk_kind(err),
            Self::Http(status) => status_kind(*status),
            Self::UserNotesTooLarge => ErrorKind::Other(USER_NOTES_TOO_LARGE.to_owned()),
            Self::Network(_) => ErrorKind::Network,
            other => ErrorKind::Other(other.to_string()),
        }
    }
}

/// Maps an error status of a GIF provider or a preview server: the same rules as [`http_kind`].
fn status_kind(status: u16) -> ErrorKind {
    match status {
        401 => ErrorKind::Auth,
        403 => ErrorKind::Forbidden,
        404 => ErrorKind::NotFound,
        429 => ErrorKind::RateLimited {
            retry_after_ms: None,
        },
        _ => ErrorKind::Other(format!("HTTP status {status}")),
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
        if let matrix_sdk::ruma::api::error::ErrorBody::Standard(body) = &api.body
            && body.kind == matrix_sdk::ruma::api::error::ErrorKind::TooLarge
        {
            return ErrorKind::Other(USER_NOTES_TOO_LARGE.to_owned());
        }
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

    #[test]
    fn too_large_server_error_maps_to_the_notes_too_large_text() {
        use matrix_sdk::HttpError;
        use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
        use matrix_sdk::ruma::api::error::{
            ErrorBody, ErrorKind as MatrixErrorKind, FromHttpResponseError, StandardErrorBody,
        };
        use reqwest::StatusCode;

        let body = ErrorBody::Standard(StandardErrorBody::new(
            MatrixErrorKind::TooLarge,
            "Request body too large".to_owned(),
        ));
        let matrix = matrix_sdk::ruma::api::error::Error::new(StatusCode::PAYLOAD_TOO_LARGE, body);
        let response = UiaaResponse::MatrixError(matrix);
        let err = ExtrasError::Sdk(matrix_sdk::Error::Http(Box::new(HttpError::Api(Box::new(
            FromHttpResponseError::Server(response),
        )))));
        assert_eq!(
            err.kind(),
            ErrorKind::Other(USER_NOTES_TOO_LARGE.to_owned())
        );
    }

    #[test]
    fn missing_gif_key_maps_to_auth() {
        assert_eq!(ExtrasError::GifKeyMissing.kind(), ErrorKind::Auth);
    }

    #[test]
    fn gif_provider_statuses_map_like_matrix_errors() {
        assert_eq!(ExtrasError::Http(401).kind(), ErrorKind::Auth);
        assert_eq!(ExtrasError::Http(403).kind(), ErrorKind::Forbidden);
        assert_eq!(ExtrasError::Http(404).kind(), ErrorKind::NotFound);
        assert_eq!(
            ExtrasError::Http(429).kind(),
            ErrorKind::RateLimited {
                retry_after_ms: None
            }
        );
        assert!(matches!(ExtrasError::Http(500).kind(), ErrorKind::Other(_)));
    }

    #[test]
    fn transport_failures_map_to_network() {
        assert_eq!(
            ExtrasError::Network("timed out".into()).kind(),
            ErrorKind::Network
        );
    }

    #[test]
    fn unknown_subscription_maps_to_not_found() {
        assert_eq!(
            ExtrasError::SubscriptionNotFound.kind(),
            ErrorKind::NotFound
        );
    }

    #[test]
    fn invalid_subscription_maps_to_other_with_a_fixed_reason() {
        let err = ExtrasError::InvalidSubscription("the word is empty");
        assert_eq!(
            err.kind(),
            ErrorKind::Other("invalid subscription: the word is empty".into())
        );
    }

    #[test]
    fn invalid_autocorrect_setting_maps_to_other_with_a_fixed_reason() {
        let err = ExtrasError::InvalidAutocorrect("the server URL is empty");
        assert_eq!(
            err.kind(),
            ErrorKind::Other("invalid autocorrect setting: the server URL is empty".into())
        );
    }

    #[test]
    fn malformed_checker_answer_maps_to_other() {
        let kind = ExtrasError::CheckerAnswer("no matches list").kind();
        assert_eq!(
            kind,
            ErrorKind::Other("unexpected answer from the spelling server: no matches list".into())
        );
    }

    #[test]
    fn unknown_theme_maps_to_not_found() {
        assert_eq!(ExtrasError::ThemeNotFound.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn invalid_theme_maps_to_other_with_a_fixed_reason() {
        let err = ExtrasError::InvalidTheme("a bundled theme cannot be deleted");
        assert_eq!(
            err.kind(),
            ErrorKind::Other("invalid theme: a bundled theme cannot be deleted".into())
        );
    }

    #[test]
    fn unknown_room_maps_to_not_found() {
        assert_eq!(ExtrasError::RoomNotFound.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn notification_settings_failure_maps_to_other() {
        let kind = ExtrasError::NotificationSettings("refused".into()).kind();
        assert_eq!(
            kind,
            ErrorKind::Other("notification settings: refused".into())
        );
    }

    #[test]
    fn invalid_theme_url_maps_to_other_without_the_url() {
        let err = ExtrasError::InvalidThemeUrl("the URL is not https");
        let ErrorKind::Other(text) = err.kind() else {
            panic!("not an other error");
        };
        assert_eq!(text, "invalid theme URL: the URL is not https");
    }
}
