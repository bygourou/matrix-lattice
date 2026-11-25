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
        /// Whether the microphone is published muted.
        mic_muted: bool,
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
    /// Mutes or unmutes the microphone of this device in the call of `room`: answered by
    /// [`CallsEvt::LocalMedia`], or a `NotJoined` error when this device is not in the call.
    SetMicMuted {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
        /// Whether the microphone is muted.
        muted: bool,
    },
    /// Lists the audio devices: answered by [`CallsEvt::AudioDevices`]. Empty lists when there is no
    /// audio device or the build has no calls feature; never an error. Outside a call it briefly
    /// opens the platform audio (may trigger the OS microphone permission prompt).
    ListAudioDevices {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Stores the audio settings for later joins and applies them to the calls in progress: answered
    /// by [`CallsEvt::AudioSettingsSet`].
    SetAudioSettings {
        /// Echoed back in the answer.
        request: RequestId,
        /// The settings to store.
        settings: AudioSettings,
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
    /// The local media of this device in the call of `room`: sent after every [`CallsEvt::Joined`],
    /// and on each change of the microphone mute.
    LocalMedia {
        /// The room of the call.
        room: RoomId,
        /// The local media.
        media: LocalMediaVm,
    },
    /// A remote participant of the call of `room` connected, or one of its fields changed. Sent only
    /// when the view-model differs from the last one sent.
    ParticipantChanged {
        /// The room of the call.
        room: RoomId,
        /// The participant as it is now.
        participant: CallParticipantVm,
    },
    /// A remote participant of the call of `room` left. Not sent for the participants still there
    /// when this device leaves: on [`CallsEvt::Left`] the UI drops all of them.
    ParticipantLeft {
        /// The room of the call.
        room: RoomId,
        /// The LiveKit identity of the participant (`@user:server:DEVICE`).
        identity: String,
    },
    /// The LiveKit active speakers of the call of `room`, loudest first; includes this device.
    Speakers {
        /// The room of the call.
        room: RoomId,
        /// The LiveKit identities of the speakers.
        identities: Vec<String>,
    },
    /// Answer to [`CallsCmd::ListAudioDevices`].
    AudioDevices {
        /// The request being answered.
        request: RequestId,
        /// The microphones.
        inputs: Vec<AudioDeviceVm>,
        /// The speakers.
        outputs: Vec<AudioDeviceVm>,
    },
    /// Answer to [`CallsCmd::SetAudioSettings`].
    AudioSettingsSet {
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

/// One audio device, as the UI lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioDeviceVm {
    /// The ID the settings refer to.
    pub id: String,
    /// The name the OS gives the device.
    pub name: String,
}

/// The audio settings of the calls: the devices (`None` is the system default). Echo cancellation,
/// noise suppression and automatic gain are always on: on desktop, livekit 0.10 runs the WebRTC
/// software processing and cannot turn it off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// The microphone, by [`AudioDeviceVm::id`]; `None` is the system default.
    pub input: Option<String>,
    /// The speaker, by [`AudioDeviceVm::id`]; `None` is the system default.
    pub output: Option<String>,
}

/// The local media of this device in a call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalMediaVm {
    /// Whether a microphone track is published (false without an audio device).
    pub audio_available: bool,
    /// Whether the microphone is muted.
    pub mic_muted: bool,
}

/// A remote participant of a call, as the UI shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallParticipantVm {
    /// The LiveKit identity (`@user:server:DEVICE`).
    pub identity: String,
    /// The user, when the identity names one.
    pub user: Option<UserId>,
    /// The device, when the identity names one.
    pub device: Option<DeviceId>,
    /// Whether a microphone track is published.
    pub has_mic: bool,
    /// Whether the published microphone is muted.
    pub mic_muted: bool,
    /// Whether a camera track is published (the video itself comes later).
    pub has_camera: bool,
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
