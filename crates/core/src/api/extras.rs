//! Extras contract: native mods, off by default (W10). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the extras area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExtrasCmd {
    /// Health check: the area handler answers [`ExtrasEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the extras area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExtrasEvt {
    /// Answer to [`ExtrasCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
