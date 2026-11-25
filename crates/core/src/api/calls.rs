//! Calls contract: MatrixRTC and legacy VoIP calls (W8). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{DeviceId, EventId, RequestId, RoomId, UserId};

/// Commands for the calls area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CallsCmd {
    /// Health check: the area handler answers [`CallsEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Starts watching the call of a room: [`CallsEvt::RoomCall`] comes at once, then on every change.
    WatchRoom {
        /// The room whose call is watched.
        room: RoomId,
    },
    /// Stops watching the call of a room. No answer.
    UnwatchRoom {
        /// The room to stop watching.
        room: RoomId,
    },
    /// Joins the call of a room with the media `intent`: answered by [`CallsEvt::Joined`], or an error.
    Join {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room whose call is joined.
        room: RoomId,
        /// The media the call starts with.
        intent: CallIntent,
    },
    /// Leaves the call of a room: answered by [`CallsEvt::Left`], also when not joined.
    Leave {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room whose call is left.
        room: RoomId,
    },
    /// Declines the ring or notification `notification` of a call in `room`: the decline is sent to
    /// the room, then answered by [`CallsEvt::Declined`], or an error. Declining a ring that is not
    /// known (or has ended) is sent and answered the same way.
    Decline {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
        /// The notification event being declined.
        notification: EventId,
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
    /// The call of a room, sent when watching starts and each time it changes. `call` is `None`
    /// when no device is live in it.
    RoomCall {
        /// The room of the call.
        room: RoomId,
        /// The call, or `None` when nobody is in it.
        call: Option<RoomCallVm>,
    },
    /// Answer to [`CallsCmd::Join`]. Joining a call already joined is answered the same way.
    Joined {
        /// The request being answered.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
    },
    /// Answer to [`CallsCmd::Leave`]. Without a request, the call ended on its own (the LiveKit
    /// room disconnected) and this device left it.
    Left {
        /// The request being answered, if a command asked for the leave.
        request: Option<RequestId>,
        /// The room of the call.
        room: RoomId,
    },
    /// A call starts ringing in `room`: a ring or a notification from another user, which is shown
    /// until `expires_at_ms`, or until [`CallsEvt::RingingEnded`] for the same `notification`.
    Ringing {
        /// The room of the call.
        room: RoomId,
        /// The notification event that started the ring.
        notification: EventId,
        /// The user who sent the notification.
        sender: UserId,
        /// The media the call starts with.
        intent: CallIntent,
        /// Whether the notification rings (a direct message of two), not just notifies the room.
        ring: bool,
        /// When the notification stops being valid, in milliseconds since the Unix epoch.
        expires_at_ms: u64,
    },
    /// The ring of `notification` in `room` is over: it expired, this device joined the call, the
    /// notification was declined from this user, or nobody is left in the call. Sent once per ring.
    RingingEnded {
        /// The room of the call.
        room: RoomId,
        /// The notification event whose ring is over.
        notification: EventId,
    },
    /// Answer to [`CallsCmd::Decline`]: the decline was sent to the room.
    Declined {
        /// The request being answered.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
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

/// The call of a room as the UI shows it: who is in it and what it started with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomCallVm {
    /// The live devices in the call, one per device.
    pub members: Vec<CallMemberVm>,
    /// The media of the newest member's join, if it names one.
    pub intent: Option<CallIntent>,
    /// Whether this device is one of the members.
    pub joined_by_me: bool,
}
