//! Fixtures (plain `lattice_core::api` data) for the call pages (W8): the room, the members of its
//! call, the remote participants, and synthetic camera frames (no camera, no network).

use std::collections::BTreeMap;
use std::sync::Arc;

use lattice_core::api::calls::{
    AudioDeviceVm, CallIntent, CallMemberVm, CallParticipantVm, RoomCallVm, ScreenSourceInfo,
    ScreenSourceKind, VideoFrameVm, VideoFrames, VideoKey, VideoSource,
};
use lattice_core::api::{DeviceId, EventId, RoomId, UserId};
use ui::screens::call::IncomingCall;

/// Width of the synthetic camera frames, in pixels.
const WIDTH: u32 = 64;
/// Height of the synthetic camera frames, in pixels.
const HEIGHT: u32 = 36;

/// The local user of the gallery (this device).
pub const LOCAL_USER: &str = "@me:example.org";
/// The local device of the gallery.
pub const LOCAL_DEVICE: &str = "LATTICE";

/// The remote users of the fixtures, in the order they join.
pub const NAMES: [&str; 8] = [
    "alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi",
];

/// The room of every call fixture.
pub fn room() -> RoomId {
    RoomId("!call:example.org".to_owned())
}

/// The Matrix user ID of `name`.
pub fn user(name: &str) -> String {
    format!("@{name}:example.org")
}

/// The LiveKit identity (`@user:server:DEVICE`) of the device of `name`.
pub fn identity(name: &str) -> String {
    format!("{}:{}", user(name), name.to_uppercase())
}

/// The LiveKit identity of this device.
pub fn local_identity() -> String {
    format!("{LOCAL_USER}:{LOCAL_DEVICE}")
}

/// A member of a call: the device of `name`.
pub fn member(name: &str) -> CallMemberVm {
    CallMemberVm {
        user: UserId(user(name)),
        device: DeviceId(name.to_uppercase()),
        joined_at_ms: Some(1_700_000_000_000),
    }
}

/// The call of the room, with the first `count` names of [`NAMES`] in it, started as an audio call.
pub fn ongoing_call(count: usize) -> RoomCallVm {
    RoomCallVm {
        members: NAMES.iter().take(count).map(|name| member(name)).collect(),
        intent: Some(CallIntent::Audio),
        joined_by_me: false,
    }
}

/// A remote participant: the device of `name`, with its microphone and camera state.
pub fn participant(name: &str, mic_muted: bool, has_camera: bool) -> CallParticipantVm {
    CallParticipantVm {
        identity: identity(name),
        user: Some(UserId(user(name))),
        device: Some(DeviceId(name.to_uppercase())),
        has_mic: true,
        mic_muted,
        has_camera,
    }
}

/// The camera key of a LiveKit identity in `room`.
pub fn camera_key(room: &RoomId, identity: &str) -> VideoKey {
    VideoKey {
        room: room.clone(),
        participant: identity.to_owned(),
        source: VideoSource::Camera,
    }
}

/// The screen share key of a LiveKit identity in `room`.
pub fn screen_key(room: &RoomId, identity: &str) -> VideoKey {
    VideoKey {
        room: room.clone(),
        participant: identity.to_owned(),
        source: VideoSource::Screenshare,
    }
}

/// The screens and windows the picker lists: two screens, and two windows with titles.
pub fn screen_sources() -> Vec<ScreenSourceInfo> {
    vec![
        ScreenSourceInfo {
            id: "monitor:1".to_owned(),
            name: "Built-in display".to_owned(),
            kind: ScreenSourceKind::Monitor,
        },
        ScreenSourceInfo {
            id: "monitor:2".to_owned(),
            name: "External display".to_owned(),
            kind: ScreenSourceKind::Monitor,
        },
        ScreenSourceInfo {
            id: "window:7".to_owned(),
            name: "Terminal — lattice".to_owned(),
            kind: ScreenSourceKind::Window,
        },
        ScreenSourceInfo {
            id: "window:9".to_owned(),
            name: "Browser — Design review".to_owned(),
            kind: ScreenSourceKind::Window,
        },
    ]
}

/// A synthetic camera frame: a gradient, `seed` shifts its colours so two frames differ.
pub fn frame(seed: u8) -> VideoFrameVm {
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            rgba.extend_from_slice(&[(x * 4) as u8, (y * 7) as u8, seed, u8::MAX]);
        }
    }
    VideoFrameVm {
        width: WIDTH,
        height: HEIGHT,
        rgba: rgba.into(),
    }
}

/// The frames of the video tracks, by key.
pub fn frames(entries: Vec<(VideoKey, VideoFrameVm)>) -> VideoFrames {
    Arc::new(entries.into_iter().collect::<BTreeMap<_, _>>())
}

/// The audio devices and cameras a device lists, as the core answers `ListAudioDevices`.
#[derive(Debug, Clone, Default)]
pub struct Devices {
    /// The microphones.
    pub inputs: Vec<AudioDeviceVm>,
    /// The speakers.
    pub outputs: Vec<AudioDeviceVm>,
    /// The cameras.
    pub cameras: Vec<AudioDeviceVm>,
}

/// Two microphones, two speakers and two cameras.
pub fn devices() -> Devices {
    Devices {
        inputs: vec![
            device("mic-builtin", "Built-in microphone"),
            device("mic-usb", "USB headset"),
        ],
        outputs: vec![
            device("spk-builtin", "Built-in speakers"),
            device("spk-usb", "USB headset"),
        ],
        cameras: vec![
            device("cam-builtin", "Integrated webcam"),
            device("cam-usb", "USB camera"),
        ],
    }
}

/// A device with its ID and its name.
fn device(id: &str, name: &str) -> AudioDeviceVm {
    AudioDeviceVm {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

/// A video ring of a direct message: the call of `alice` rings this device.
pub fn dm_video_ring() -> IncomingCall {
    IncomingCall {
        room: RoomId("!dm-alice:example.org".to_owned()),
        room_name: "alice".to_owned(),
        notification: EventId("$ring-alice:example.org".to_owned()),
        intent: CallIntent::Video,
        ring: true,
    }
}

/// A notification of a call in the group room "Design review": it rings nobody.
pub fn group_voice_notice() -> IncomingCall {
    IncomingCall {
        room: room(),
        room_name: "Design review".to_owned(),
        notification: EventId("$notice-design:example.org".to_owned()),
        intent: CallIntent::Audio,
        ring: false,
    }
}
