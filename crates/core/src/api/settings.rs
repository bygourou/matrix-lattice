//! Settings contract: config.json and synced account settings (W7). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsCmd {
    /// Health check: the area handler answers [`SettingsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the settings area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettingsEvt {
    /// Answer to [`SettingsCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}
