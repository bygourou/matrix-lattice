//! Calls contract: MatrixRTC and legacy VoIP calls (W8). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the calls area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CallsCmd {
    /// Health check: the area handler answers [`CallsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the calls area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CallsEvt {
    /// Answer to [`CallsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
