//! Rooms contract: room list, room state, membership, spaces (W2). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the rooms area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomsCmd {
    /// Health check: the area handler answers [`RoomsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the rooms area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomsEvt {
    /// Answer to [`RoomsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
