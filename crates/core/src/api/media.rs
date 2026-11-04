//! Media contract: media download/upload and thumbnails (W3). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the media area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaCmd {
    /// Health check: the area handler answers [`MediaEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the media area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaEvt {
    /// Answer to [`MediaCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
