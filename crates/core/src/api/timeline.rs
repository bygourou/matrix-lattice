//! Timeline contract: timelines, sending, reactions, edits (W3). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the timeline area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TimelineCmd {
    /// Health check: the area handler answers [`TimelineEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the timeline area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TimelineEvt {
    /// Answer to [`TimelineCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
