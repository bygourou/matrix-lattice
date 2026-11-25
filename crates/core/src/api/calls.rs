//! Calls contract: MatrixRTC and legacy VoIP calls (W8). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{DeviceId, RequestId, UserId};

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

/// The media a call starts with: audio only, or audio and video.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CallIntent {
    /// Audio only.
    Audio,
    /// Audio and video.
    Video,
}

/// One device taking part in a call, as the UI lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallMemberVm {
    /// The user owning the device.
    pub user: UserId,
    /// The device ID of the membership.
    pub device: DeviceId,
    /// When the device joined, in milliseconds since the Unix epoch; `None` if unknown.
    pub joined_at_ms: Option<u64>,
}
