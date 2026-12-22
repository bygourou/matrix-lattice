//! Calls contract: MatrixRTC and legacy VoIP calls (W8). Owned by one workstream; append-only.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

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
        /// Whether the camera is published (when it cannot start, the join goes on without it).
        camera_on: bool,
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
    /// Turns the camera of this device on or off. Joined in `room`: publishes or unpublishes the
    /// camera in the call, answered by [`CallsEvt::LocalMedia`]. Not joined: starts or stops the
    /// local preview of `room` (the frames go to the video frames channel), answered by
    /// [`CallsEvt::CameraPreview`]. Turning on fails with a `CameraUnavailable` error when there is
    /// no camera or it cannot start; then nothing changes. A join with the camera on stops the
    /// preview of any room without a `CameraPreview` event: `Joined` ends it.
    SetCameraOn {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call, or of the preview.
        room: RoomId,
        /// Whether the camera is on.
        on: bool,
    },
    /// Stores the camera device for the later starts (memory only), and restarts a running capture
    /// (preview or call) on it at once: answered by [`CallsEvt::CameraDeviceSet`]. A restart that
    /// cannot start leaves that capture off and is answered with `CameraUnavailable`; the device is
    /// stored anyway.
    SetCameraDevice {
        /// Echoed back in the answer.
        request: RequestId,
        /// The camera, by its platform ID; `None` is the default camera.
        device: Option<String>,
    },
    /// Lists the audio devices and the cameras: answered by [`CallsEvt::AudioDevices`]. Empty lists
    /// when there is no audio device or the build has no calls feature; never an error. Outside a
    /// call it briefly opens the platform audio (may trigger the OS microphone permission prompt).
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
    /// Lists the screens and windows that can be shared: answered by [`CallsEvt::ScreenSources`].
    /// Empty without a screen source; a listing that fails is an `Error` event with this request.
    ListScreenSources {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Starts sharing the screen source `source` (an ID from [`CallsEvt::ScreenSources`]) in the call
    /// of `room`, or switches the share to it; `None` stops the share. Answered by
    /// [`CallsEvt::LocalMedia`], also on failure. Starting fails with `ScreenUnavailable` when there is
    /// no screen source or it cannot start, and with `NotJoined` when this device is not in the call.
    /// A failed switch leaves the share off: the old one was already stopped. Only one share runs per call.
    SetScreenShare {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
        /// The screen or window to share; `None` stops the share.
        source: Option<String>,
    },
    /// Places a legacy 1:1 call (`m.call.*`) from this device to the other member of the direct message
    /// `room`, with audio, and video when `video`. Answered by [`CallsEvt::LegacyCall`] with the call as
    /// it starts, or an error (a call already running, or no room).
    PlaceLegacyCall {
        /// Echoed back in the answer.
        request: RequestId,
        /// The direct message of the call.
        room: RoomId,
        /// Whether the call starts with the camera.
        video: bool,
    },
    /// Answers the ringing legacy call of `room`: answered by [`CallsEvt::LegacyCall`] (`call` is `None`
    /// when no legacy call rings there).
    AnswerLegacyCall {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
    },
    /// Declines the ringing legacy call of `room`: answered by [`CallsEvt::LegacyCall`].
    RejectLegacyCall {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
    },
    /// Ends the legacy call of `room`: answered by [`CallsEvt::LegacyCall`] (`call` is `None` when there
    /// is none).
    HangupLegacyCall {
        /// Echoed back in the answer.
        request: RequestId,
        /// The room of the call.
        room: RoomId,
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
        /// The cameras, ids for `SetCameraDevice`; empty without a camera source.
        cameras: Vec<AudioDeviceVm>,
        /// The microphone chosen earlier (its [`AudioDeviceVm::id`]); `None` is the system default.
        selected_input: Option<String>,
        /// The speaker chosen earlier; `None` is the system default.
        selected_output: Option<String>,
        /// The camera chosen earlier; `None` is the default camera.
        selected_camera: Option<String>,
    },
    /// Answer to [`CallsCmd::SetAudioSettings`].
    AudioSettingsSet {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`CallsCmd::SetCameraOn`] when not joined in `room`: `on` tells whether the
    /// preview of `room` runs now.
    CameraPreview {
        /// The request being answered.
        request: RequestId,
        /// The room of the preview.
        room: RoomId,
        /// Whether the preview runs now.
        on: bool,
    },
    /// Answer to [`CallsCmd::SetCameraDevice`].
    CameraDeviceSet {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`CallsCmd::ListScreenSources`].
    ScreenSources {
        /// The request being answered.
        request: RequestId,
        /// The screens and windows, ids for [`CallsCmd::SetScreenShare`]; empty without a screen source.
        sources: Vec<ScreenSourceInfo>,
    },
    /// A legacy 1:1 call of `room` rang, connected or ended. `request` is set on the answer to a legacy
    /// command, and carries the call as the command found it; the changes that follow have no request.
    /// `call` is `None` when a command found no legacy call. The call that ends comes with an `Ended`
    /// state, once.
    LegacyCall {
        /// The request being answered, if a command asked for it.
        request: Option<RequestId>,
        /// The room of the call.
        room: RoomId,
        /// The call, or `None` when there is none.
        call: Option<LegacyCallVm>,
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
    /// Whether a camera track is published.
    pub camera_on: bool,
    /// Whether a screen share track is published.
    pub screen_sharing: bool,
    /// Whether this build and platform have a screen source to share (false: the UI hides the share
    /// button). Set when the call joins.
    pub screen_share_available: bool,
}

/// A screen or a window that can be shared, as the UI lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSourceInfo {
    /// The ID [`CallsCmd::SetScreenShare`] takes; the platform gives it.
    pub id: String,
    /// The name the OS gives the screen or the window.
    pub name: String,
    /// Whether this is a whole screen or one window.
    pub kind: ScreenSourceKind,
}

/// What a [`ScreenSourceInfo`] shares: a whole screen, or one window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenSourceKind {
    /// A whole screen.
    Monitor,
    /// One window.
    Window,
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

/// Whether a video track is the camera or a screen share.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum VideoSource {
    /// The camera.
    Camera,
    /// A screen share.
    Screenshare,
}

/// The key of a video tile: the room, the LiveKit identity of the device, and the source.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VideoKey {
    /// The room of the call.
    pub room: RoomId,
    /// The LiveKit identity of the device (`@user:server:DEVICE`); this device uses its own identity.
    pub participant: String,
    /// The camera or the screen share.
    pub source: VideoSource,
}

/// The newest decoded frame of a video track: RGBA8, rows packed (stride = `width * 4`).
#[derive(Clone, PartialEq)]
pub struct VideoFrameVm {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, R, G, B, A per pixel.
    pub rgba: Arc<[u8]>,
}

impl fmt::Debug for VideoFrameVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VideoFrameVm")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

/// The newest frame of every video track of the current calls and previews, by key.
pub type VideoFrames = Arc<BTreeMap<VideoKey, VideoFrameVm>>;

/// A legacy 1:1 call of this device, as the UI shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyCallVm {
    /// The call ID the two sides share.
    pub call_id: String,
    /// The other user of the call.
    pub peer: UserId,
    /// Whether the call has video (the camera of the caller, or the offer of the peer).
    pub video: bool,
    /// Whether this device placed the call.
    pub outgoing: bool,
    /// Where the call is.
    pub state: LegacyCallState,
}

/// Where a legacy 1:1 call is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LegacyCallState {
    /// The other user is calling this device: waiting for an answer or a decline.
    Ringing,
    /// This device called and waits for an answer.
    Inviting,
    /// Answered on both sides: the media is being connected.
    Connecting,
    /// Media flows.
    Connected,
    /// The call is over, and why.
    Ended(LegacyEndReason),
}

/// Why a legacy 1:1 call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LegacyEndReason {
    /// A user hung up.
    Hangup,
    /// The other user declined.
    Rejected,
    /// The other user is in another call.
    Busy,
    /// Nobody answered in time (the invite expired).
    NoAnswer,
    /// Another session answered the ring.
    AnsweredElsewhere,
    /// The media could not be set up or kept up.
    Failed,
}
