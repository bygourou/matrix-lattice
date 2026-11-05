//! Errors of the search area, and how they map to what the UI can show.

use crate::api::ErrorKind;

/// A failure of a search command.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// No account is logged in.
    #[error("not logged in")]
    NoClient,
    /// The room id of the scope is not a room id.
    #[error("invalid room id `{0}`")]
    InvalidRoom(String),
    /// The room is not known to the client.
    #[error("unknown room")]
    UnknownRoom,
    /// The local index cannot be opened or read (wrong key, corrupt files).
    #[error("local index unreadable: {0}")]
    IndexUnreadable(String),
    /// The query is not valid for the local index.
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    /// A filesystem failure outside the SDK.
    #[error("index files: {0}")]
    Io(#[from] std::io::Error),
    /// The homeserver or the SDK failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    /// The homeserver request failed.
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
}

impl SearchError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NoClient => ErrorKind::Auth,
            Self::InvalidRoom(_) | Self::InvalidQuery(_) => ErrorKind::Other(self.to_string()),
            Self::UnknownRoom => ErrorKind::NotFound,
            Self::IndexUnreadable(_) => ErrorKind::Crypto,
            Self::Io(err) if err.kind() == std::io::ErrorKind::NotFound => ErrorKind::NotFound,
            Self::Io(err) => ErrorKind::Other(err.to_string()),
            Self::Sdk(matrix_sdk::Error::Http(_)) | Self::Http(_) => ErrorKind::Network,
            Self::Sdk(_) => ErrorKind::Other(self.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_client_maps_to_auth() {
        assert_eq!(SearchError::NoClient.kind(), ErrorKind::Auth);
    }

    #[test]
    fn unreadable_index_maps_to_crypto() {
        assert_eq!(
            SearchError::IndexUnreadable("invalid MAC".into()).kind(),
            ErrorKind::Crypto
        );
    }
}
