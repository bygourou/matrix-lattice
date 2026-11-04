//! Search contract: local encrypted index and server search (W4). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the search area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SearchCmd {
    /// Health check: the area handler answers [`SearchEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the search area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SearchEvt {
    /// Answer to [`SearchCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
