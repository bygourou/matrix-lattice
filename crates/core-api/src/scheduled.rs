//! Scheduled send (W16.1): text messages queued for a later time, in any room of the account.
//!
//! The UI schedules, cancels and sends now; each command with a [`RequestId`] gets exactly one
//! answer. The pending messages travel as the [`ListKey::Scheduled`](super::ListKey::Scheduled)
//! list (`ListDiff<ScheduledMessage>`): a reset first, then one item change per message added,
//! removed or changed. A homeserver that
//! advertises MSC4140 (delayed events) holds the message itself ([`ScheduleMode::Server`]);
//! otherwise this device sends it when it is due ([`ScheduleMode::Local`]). The list survives a
//! restart.

use serde::{Deserialize, Serialize};

use super::timeline::TextMessage;
use super::{ErrorKind, RequestId, RoomId};

/// Identifies a scheduled message: the transaction ID its send uses.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ScheduledId(pub String);

impl std::fmt::Display for ScheduledId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who holds a scheduled message until it is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleMode {
    /// The homeserver sends it (an MSC4140 delayed event); this device may be closed.
    Server,
    /// This device sends it when it is due, so the app must be running then.
    Local,
}

/// Where a scheduled message stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduledState {
    /// Waiting for its time.
    Pending,
    /// The send failed. It stays listed until it is cancelled or sent now.
    Failed(ErrorKind),
}

/// A message scheduled to be sent later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledMessage {
    /// The ID: cancel and send-now take it.
    pub id: ScheduledId,
    /// The room the message goes to.
    pub room: RoomId,
    /// The content, as the composer sends it at once (format, `msgtype`, custom emoji). Old
    /// entries without `kind` or `emoticons` load with their defaults.
    #[serde(flatten)]
    pub message: TextMessage,
    /// When it is sent, in milliseconds since the Unix epoch.
    pub send_at_ms: u64,
    /// Who holds it until it is due.
    pub mode: ScheduleMode,
    /// Pending, or failed with what to show.
    pub state: ScheduledState,
}

/// Commands of the scheduled area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScheduledCmd {
    /// Schedules a text message in `room` for `send_at_ms`. Answered by `Scheduled`, or by an
    /// error.
    Schedule {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room the message goes to.
        room: RoomId,
        /// The content to send, as the composer sends it at once.
        message: TextMessage,
        /// When to send it, in milliseconds since the Unix epoch.
        send_at_ms: u64,
    },
    /// Cancels a scheduled message. Answered by `Cancelled`, or by an error.
    Cancel {
        /// Echoed back in the answer.
        request: RequestId,
        /// The message to cancel.
        id: ScheduledId,
    },
    /// Sends a scheduled message now. Answered by `SentNow`, or by an error.
    SendNow {
        /// Echoed back in the answer.
        request: RequestId,
        /// The message to send.
        id: ScheduledId,
    },
}

/// Events of the scheduled area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScheduledEvt {
    /// Answer to `Schedule`: the message is listed.
    Scheduled {
        /// The request answered.
        request: RequestId,
        /// The message as listed.
        item: ScheduledMessage,
    },
    /// Answer to `Cancel`: the message is gone.
    Cancelled {
        /// The request answered.
        request: RequestId,
        /// The cancelled message.
        id: ScheduledId,
    },
    /// Answer to `SendNow`: the message was sent, or the homeserver was asked to send it now. A
    /// homeserver send is confirmed later by `Sent` or `Failed`.
    SentNow {
        /// The request answered.
        request: RequestId,
        /// The message.
        id: ScheduledId,
    },
    /// A scheduled message was sent when it came due, or by the homeserver. Not an answer.
    Sent {
        /// The message that went out.
        id: ScheduledId,
        /// The room it went to.
        room: RoomId,
    },
    /// A scheduled message could not be sent. It stays listed as failed. Not an answer.
    Failed {
        /// The message that failed.
        id: ScheduledId,
        /// The room it was for.
        room: RoomId,
        /// What to show the user.
        kind: ErrorKind,
    },
}
