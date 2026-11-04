//! Errors of the timeline area, and how they map to what the UI can show.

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
    /// The timeline refused the operation.
    #[error(transparent)]
    Timeline(#[from] matrix_sdk_ui::timeline::Error),
    /// A request to the homeserver failed.
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
}

impl TimelineError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::NotLoggedIn => ErrorKind::Auth,
            Self::RoomNotFound => ErrorKind::NotFound,
            Self::Timeline(_) | Self::Sdk(_) => ErrorKind::Other(self.to_string()),
        }
    }
}
