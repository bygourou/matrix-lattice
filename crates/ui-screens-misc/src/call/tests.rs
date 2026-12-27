use std::collections::BTreeMap;
use std::sync::Arc;

use core_api::calls::{
    AudioDeviceVm, AudioSettings, CallIntent, CallParticipantVm, CallsCmd, CallsEvt,
    LegacyCallState, LegacyCallVm, LegacyEndReason, LocalMediaVm, ScreenSourceInfo,
    ScreenSourceKind, VideoFrameVm, VideoFrames, VideoKey, VideoSource,
};
use core_api::{Area, Command, DeviceId, ErrorKind, Event, RequestId, RoomId, UserId};

use super::lobby::{self, LOBBY_CHROME, PREVIEW_HEIGHT, PREVIEW_MIN_HEIGHT};
use super::tiles::{Slot, frame_for, local_frame, order, spotlight_focus};
use super::view::share_action;
use super::{CallLayout, CallMessage, CallScreen};
use crate::t;

fn room() -> RoomId {
    RoomId("!call:example.org".to_owned())
}

fn other_room() -> RoomId {
    RoomId("!other:example.org".to_owned())
}

fn participant(identity: &str) -> CallParticipantVm {
    CallParticipantVm {
        identity: identity.to_owned(),
        user: None,
        device: None,
        has_mic: true,
        mic_muted: false,
        has_camera: true,
    }
}

fn key(room: &RoomId, identity: &str) -> VideoKey {
    VideoKey {
        room: room.clone(),
        participant: identity.to_owned(),
        source: VideoSource::Camera,
    }
}

fn frame(seed: u8) -> VideoFrameVm {
    VideoFrameVm {
        width: 2,
        height: 2,
        rgba: vec![seed; 16].into(),
    }
}

fn frames(entries: Vec<(VideoKey, VideoFrameVm)>) -> VideoFrames {
    Arc::new(entries.into_iter().collect::<BTreeMap<_, _>>())
}

/// The request of the single command in the outbox, after checking it holds only that one.
fn only_command(state: &mut CallScreen) -> Command {
    let mut commands = state.take_outbox();
    assert_eq!(commands.len(), 1, "expected one command, got {commands:?}");
    commands.remove(0)
}

/// A state joined to the call of its room, with the local media `local`.
fn joined(local: LocalMediaVm) -> CallScreen {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: room(),
    }));
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room(),
        media: local,
    }));
    let _ = state.take_outbox();
    state
}

fn join_request(state: &mut CallScreen) -> RequestId {
    match only_command(state) {
        Command::Calls(CallsCmd::Join { request, .. }) => request,
        other => panic!("expected a join, got {other:?}"),
    }
}

fn local(mic_muted: bool) -> LocalMediaVm {
    LocalMediaVm {
        audio_available: true,
        mic_muted,
        camera_on: false,
        screen_sharing: false,
        screen_share_available: true,
    }
}

/// The local media of a device that shares its screen.
fn sharing() -> LocalMediaVm {
    LocalMediaVm {
        screen_sharing: true,
        ..local(false)
    }
}

/// A screen or window of the picker.
fn source(id: &str, kind: ScreenSourceKind) -> ScreenSourceInfo {
    ScreenSourceInfo {
        id: id.to_owned(),
        name: format!("{id} name"),
        kind,
    }
}

/// The request of the screen listing sent by the picker, after the command is taken.
fn list_request(state: &mut CallScreen) -> RequestId {
    match only_command(state) {
        Command::Calls(CallsCmd::ListScreenSources { request }) => request,
        other => panic!("expected a screen listing, got {other:?}"),
    }
}

/// The request and source of the screen share command sent by the picker.
fn share_command(state: &mut CallScreen) -> (RequestId, Option<String>) {
    match only_command(state) {
        Command::Calls(CallsCmd::SetScreenShare {
            request,
            room: shared_room,
            source,
        }) => {
            assert_eq!(shared_room, room());
            (request, source)
        }
        other => panic!("expected a screen share, got {other:?}"),
    }
}

#[test]
fn join_pushes_join_command_video_turns_camera_on() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Video));
    match only_command(&mut state) {
        Command::Calls(CallsCmd::Join {
            room: joined_room,
            intent,
            mic_muted,
            camera_on,
            request,
        }) => {
            assert_eq!(joined_room, room());
            assert_eq!(intent, CallIntent::Video);
            assert!(!mic_muted);
            assert!(camera_on);
            assert_eq!(state.joining, Some(request));
        }
        other => panic!("expected a join, got {other:?}"),
    }
}

#[test]
fn joined_event_of_other_room_is_ignored() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: other_room(),
    }));
    assert!(!state.in_call());
    assert_eq!(state.joining, Some(request));
}

#[test]
fn left_clears_participants_and_video() {
    let mut state = joined(local(false));
    state.on_event(&Event::Calls(CallsEvt::ParticipantChanged {
        room: room(),
        participant: participant("@alice:example.org:ALICE"),
    }));
    state.on_event(&Event::Calls(CallsEvt::Speakers {
        room: room(),
        identities: vec!["@alice:example.org:ALICE".to_owned()],
    }));
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), "@alice:example.org:ALICE"),
        frame(1),
    )])));
    assert_eq!(state.video.len(), 1);

    state.on_event(&Event::Calls(CallsEvt::Left {
        request: None,
        room: room(),
    }));
    assert!(!state.in_call());
    assert!(state.participants.is_empty());
    assert!(state.speakers.is_empty());
    assert!(state.video.is_empty());
    assert!(state.frames.is_empty());
}

#[test]
fn participant_left_removes_its_video() {
    let mut state = joined(local(false));
    let alice = "@alice:example.org:ALICE";
    let bob = "@bob:example.org:BOB";
    for identity in [alice, bob] {
        state.on_event(&Event::Calls(CallsEvt::ParticipantChanged {
            room: room(),
            participant: participant(identity),
        }));
    }
    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), alice), frame(1)),
        (key(&room(), bob), frame(2)),
    ])));

    state.on_event(&Event::Calls(CallsEvt::ParticipantLeft {
        room: room(),
        identity: alice.to_owned(),
    }));
    assert!(!state.participants.contains_key(alice));
    assert!(state.participants.contains_key(bob));
    assert!(state.video.contains_key(&key(&room(), bob)));
    assert!(!state.video.contains_key(&key(&room(), alice)));
}

#[test]
fn toggle_mic_sends_inverse_of_local_state() {
    let mut state = joined(local(true));
    let _ = state.update(CallMessage::ToggleMic);
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetMicMuted {
            muted,
            room: target,
            ..
        }) => {
            assert_eq!(target, room());
            assert!(!muted, "a muted microphone must be unmuted");
        }
        other => panic!("expected SetMicMuted, got {other:?}"),
    }
}

#[test]
fn error_answering_join_clears_joining() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert_eq!(state.joining, None);
    assert!(state.error.is_some());
    assert!(!state.in_call());
}

#[test]
fn frames_of_other_rooms_are_dropped() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), "@alice:example.org:ALICE"), frame(1)),
        (key(&other_room(), "@bob:example.org:BOB"), frame(2)),
    ])));
    assert_eq!(state.video.len(), 1);
    assert!(
        state
            .video
            .contains_key(&key(&room(), "@alice:example.org:ALICE"))
    );
}

#[test]
fn frames_same_arc_reuse_handle() {
    let mut state = CallScreen::new(room());
    let alice = key(&room(), "@alice:example.org:ALICE");
    let first = frame(1);
    let pixels = Arc::clone(&first.rgba);
    let _ = state.update(CallMessage::Frames(frames(vec![(alice.clone(), first)])));
    let before = state.video[&alice].id();

    // The same pixels (same Arc): the image is kept.
    let same = VideoFrameVm {
        width: 2,
        height: 2,
        rgba: Arc::clone(&pixels),
    };
    let _ = state.update(CallMessage::Frames(frames(vec![(alice.clone(), same)])));
    assert_eq!(state.video[&alice].id(), before);

    // Equal pixels in a new Arc: a new image.
    let copy = VideoFrameVm {
        width: 2,
        height: 2,
        rgba: pixels.to_vec().into(),
    };
    let _ = state.update(CallMessage::Frames(frames(vec![(alice.clone(), copy)])));
    assert_ne!(state.video[&alice].id(), before);
}

fn network_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

#[test]
fn error_for_other_request_keeps_joining() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&network_error(RequestId(request.0.wrapping_add(1))));
    assert_eq!(state.joining, Some(request));
    assert!(state.error.is_none());
}

#[test]
fn left_answering_leave_clears_leaving() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::Leave);
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::Leave { request, .. }) => request,
        other => panic!("expected a leave, got {other:?}"),
    };
    assert_eq!(state.leaving, Some(request));

    state.on_event(&network_error(request));
    assert_eq!(state.leaving, None);
    assert!(state.error.is_some());
    // The failed leave keeps this device in the call.
    assert!(state.in_call());
}

#[test]
fn toggles_blocked_while_leaving() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::Leave);
    let _ = only_command(&mut state);

    let _ = state.update(CallMessage::ToggleMic);
    let _ = state.update(CallMessage::ToggleCamera);
    let _ = state.update(CallMessage::Leave);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn dismiss_error_clears_error() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&network_error(request));
    assert!(state.error.is_some());

    let _ = state.update(CallMessage::DismissError);
    assert!(state.error.is_none());
}

#[test]
fn local_tile_uses_own_identity_frame() {
    let mut state = joined(local(false));
    let own = "@me:example.org:LATTICE";
    let alice = "@alice:example.org:ALICE";
    state.set_own(
        UserId("@me:example.org".to_owned()),
        DeviceId("LATTICE".to_owned()),
    );

    // Only another participant's frame: it is not this device's picture.
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), alice),
        frame(1),
    )])));
    assert!(frame_for(&state, Some(own), false).is_none());

    // With the frame of its own identity, the local tile takes that one.
    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), alice), frame(1)),
        (key(&room(), own), frame(2)),
    ])));
    assert_eq!(
        frame_for(&state, Some(own), false).map(|handle| handle.id()),
        state
            .video
            .get(&key(&room(), own))
            .map(|handle| handle.id()),
    );
}

/// The request of the camera command set to `on`, among `commands`.
fn camera_request(commands: &[Command], on: bool) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Calls(CallsCmd::SetCameraOn {
                request, on: sent, ..
            }) if *sent == on => Some(*request),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no camera command set to {on} in {commands:?}"))
}

/// A state with the lobby open for a video call, and the request of its camera command.
fn video_lobby() -> (CallScreen, RequestId) {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    let request = camera_request(&state.take_outbox(), true);
    (state, request)
}

/// The camera preview gives way to the lobby's controls: at 1280x800 the call pane is 408 px tall,
/// and the controls fit it with a preview of 168 px, so Join needs no scrolling.
#[test]
fn lobby_preview_shrinks_so_the_controls_fit_the_1280x800_call_pane() {
    let available = 408.0;
    let preview = lobby::preview_height(available);
    assert!(preview < PREVIEW_HEIGHT);
    assert!(preview >= PREVIEW_MIN_HEIGHT);
    assert!(LOBBY_CHROME + preview <= available);
}

#[test]
fn lobby_preview_is_bounded_by_its_minimum_and_maximum() {
    assert_eq!(lobby::preview_height(10_000.0), PREVIEW_HEIGHT);
    assert_eq!(lobby::preview_height(0.0), PREVIEW_MIN_HEIGHT);
}

#[test]
fn lobby_audio_lists_devices_without_preview() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let commands = state.take_outbox();
    assert!(matches!(
        commands.as_slice(),
        [Command::Calls(CallsCmd::ListAudioDevices { .. })]
    ));
    assert!(state.in_lobby());
    assert!(!state.wants_frames());
}

#[test]
fn open_lobby_video_starts_preview() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    let commands = state.take_outbox();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::Calls(CallsCmd::ListAudioDevices { .. })))
    );
    let request = camera_request(&commands, true);
    assert_eq!(
        state.lobby.as_ref().and_then(|lobby| lobby.preview),
        Some(request)
    );
    assert!(state.wants_frames());
}

#[test]
fn lobby_ignored_in_call() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    assert!(!state.in_lobby());
    assert!(state.take_outbox().is_empty());

    // A join pending is a call too: no lobby either.
    let mut pending = CallScreen::new(room());
    let _ = pending.update(CallMessage::Join(CallIntent::Audio));
    let _ = pending.take_outbox();
    let _ = pending.update(CallMessage::OpenLobby(CallIntent::Video));
    assert!(!pending.in_lobby());
    assert!(pending.take_outbox().is_empty());
}

#[test]
fn lobby_toggle_mic_sends_nothing() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::ToggleMic);
    assert!(state.take_outbox().is_empty());
    assert!(state.lobby.as_ref().is_some_and(|lobby| lobby.mic_muted));

    let _ = state.update(CallMessage::ToggleMic);
    assert!(state.take_outbox().is_empty());
    assert!(state.lobby.as_ref().is_some_and(|lobby| !lobby.mic_muted));
}

#[test]
fn lobby_toggle_camera_switches_preview() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::ToggleCamera);
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraOn {
            room: target, on, ..
        }) => {
            assert_eq!(target, room());
            assert!(on, "the preview must start");
        }
        other => panic!("expected SetCameraOn, got {other:?}"),
    }
    assert!(state.lobby.as_ref().is_some_and(|lobby| lobby.camera_on));

    let _ = state.update(CallMessage::ToggleCamera);
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraOn {
            room: target, on, ..
        }) => {
            assert_eq!(target, room());
            assert!(!on, "the preview must stop");
        }
        other => panic!("expected SetCameraOn, got {other:?}"),
    }
    assert!(state.lobby.as_ref().is_some_and(|lobby| !lobby.camera_on));
}

#[test]
fn lobby_join_uses_lobby_media() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.update(CallMessage::ToggleMic);
    let _ = state.update(CallMessage::ToggleCamera);
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    match only_command(&mut state) {
        Command::Calls(CallsCmd::Join {
            room: target,
            intent,
            mic_muted,
            camera_on,
            ..
        }) => {
            assert_eq!(target, room());
            assert_eq!(intent, CallIntent::Audio);
            assert!(mic_muted, "the lobby's muted microphone is joined muted");
            assert!(camera_on, "the lobby's camera is joined on");
        }
        other => panic!("expected a join, got {other:?}"),
    }
    assert!(!state.in_lobby());
}

#[test]
fn lobby_cancel_stops_preview() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::CancelLobby);
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraOn { on, .. }) => assert!(!on),
        other => panic!("expected SetCameraOn, got {other:?}"),
    }
    assert!(!state.in_lobby());
    assert!(!state.wants_frames());
}

#[test]
fn lobby_select_input_sets_audio_settings() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::SelectInput("mic-2".to_owned()));
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetAudioSettings { settings, .. }) => assert_eq!(
            settings,
            AudioSettings {
                input: Some("mic-2".to_owned()),
                output: None,
            }
        ),
        other => panic!("expected SetAudioSettings, got {other:?}"),
    }

    let _ = state.update(CallMessage::SelectOutput("spk-1".to_owned()));
    let _ = state.update(CallMessage::SelectOutput(String::new()));
    let commands = state.take_outbox();
    // The last choice is the default speaker: the microphone stays chosen.
    match commands.last() {
        Some(Command::Calls(CallsCmd::SetAudioSettings { settings, .. })) => assert_eq!(
            *settings,
            AudioSettings {
                input: Some("mic-2".to_owned()),
                output: None,
            }
        ),
        other => panic!("expected SetAudioSettings, got {other:?}"),
    }
}

#[test]
fn lobby_preview_error_reports_camera_unavailable() {
    let (mut state, request) = video_lobby();
    state.on_event(&network_error(request));
    assert!(state.lobby.as_ref().is_some_and(|lobby| !lobby.camera_on));
    assert_eq!(
        state.error.as_deref(),
        Some(t!("w8-call-camera-unavailable").as_str())
    );
}

#[test]
fn audio_devices_fill_lobby_lists() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::ListAudioDevices { request }) => request,
        other => panic!("expected ListAudioDevices, got {other:?}"),
    };
    let mic = AudioDeviceVm {
        id: "mic-1".to_owned(),
        name: "Microphone".to_owned(),
    };
    state.on_event(&Event::Calls(CallsEvt::AudioDevices {
        request,
        inputs: vec![mic.clone()],
        outputs: Vec::new(),
        cameras: Vec::new(),
        selected_input: None,
        selected_output: None,
        selected_camera: None,
    }));
    let lobby = state.lobby.as_ref();
    assert_eq!(lobby.map(|lobby| lobby.inputs.clone()), Some(vec![mic]));
    assert!(lobby.is_some_and(|lobby| lobby.outputs.is_empty()));
    assert!(lobby.is_some_and(|lobby| lobby.devices_request.is_none()));
}

#[test]
fn audio_devices_restore_the_earlier_choice() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::ListAudioDevices { request }) => request,
        other => panic!("expected ListAudioDevices, got {other:?}"),
    };
    state.on_event(&Event::Calls(CallsEvt::AudioDevices {
        request,
        inputs: Vec::new(),
        outputs: Vec::new(),
        cameras: Vec::new(),
        selected_input: Some("mic-1".to_owned()),
        selected_output: Some("spk-1".to_owned()),
        selected_camera: Some("cam-1".to_owned()),
    }));
    let lobby = state.lobby.as_ref().expect("the lobby is open");
    assert_eq!(lobby.input.as_deref(), Some("mic-1"));
    assert_eq!(lobby.output.as_deref(), Some("spk-1"));
    assert_eq!(lobby.camera.as_deref(), Some("cam-1"));
}

#[test]
fn audio_devices_fill_lobby_cameras() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    let request = match state
        .take_outbox()
        .into_iter()
        .find(|command| matches!(command, Command::Calls(CallsCmd::ListAudioDevices { .. })))
    {
        Some(Command::Calls(CallsCmd::ListAudioDevices { request })) => request,
        other => panic!("expected ListAudioDevices, got {other:?}"),
    };
    let camera = AudioDeviceVm {
        id: "cam-1".to_owned(),
        name: "Webcam".to_owned(),
    };
    state.on_event(&Event::Calls(CallsEvt::AudioDevices {
        request,
        inputs: Vec::new(),
        outputs: Vec::new(),
        cameras: vec![camera.clone()],
        selected_input: None,
        selected_output: None,
        selected_camera: None,
    }));
    assert_eq!(
        state.lobby.as_ref().map(|lobby| lobby.cameras.clone()),
        Some(vec![camera])
    );
}

#[test]
fn lobby_select_camera_sets_camera_device() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::SelectCamera("cam-2".to_owned()));
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraDevice { request, device }) => {
            assert_eq!(device, Some("cam-2".to_owned()));
            request
        }
        other => panic!("expected SetCameraDevice, got {other:?}"),
    };
    assert_eq!(
        state.lobby.as_ref().map(|lobby| lobby.camera.clone()),
        Some(Some("cam-2".to_owned()))
    );
    assert!(
        state
            .lobby
            .as_ref()
            .is_some_and(|lobby| lobby.camera_device == Some(request))
    );

    // The default camera is sent as no device.
    let _ = state.update(CallMessage::SelectCamera(String::new()));
    match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraDevice { device, .. }) => assert_eq!(device, None),
        other => panic!("expected SetCameraDevice, got {other:?}"),
    }
    assert!(
        state
            .lobby
            .as_ref()
            .is_some_and(|lobby| lobby.camera.is_none())
    );
}

#[test]
fn banner_join_opens_lobby() {
    // The banner's Join buttons send OpenLobby (the view itself is not inspected here): a call
    // another device runs is joined through the lobby, not at once.
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    let commands = state.take_outbox();
    assert!(state.in_lobby());
    assert!(
        commands
            .iter()
            .all(|command| !matches!(command, Command::Calls(CallsCmd::Join { .. })))
    );
}

#[test]
fn wants_frames_in_lobby_with_camera() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();
    assert!(!state.wants_frames());

    let _ = state.update(CallMessage::ToggleCamera);
    let _ = state.take_outbox();
    assert!(state.wants_frames());

    // The lobby shows this device's own frame, under its own identity.
    let own = "@me:example.org:LATTICE";
    state.set_own(
        UserId("@me:example.org".to_owned()),
        DeviceId("LATTICE".to_owned()),
    );
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), own),
        frame(2),
    )])));
    assert!(local_frame(&state).is_some());
}

#[test]
fn lobby_cancel_ignores_late_preview() {
    let (mut state, request) = video_lobby();
    let _ = state.update(CallMessage::CancelLobby);
    let _ = state.take_outbox();

    // The "on" answer of the cancelled preview arrives after the cancel: no lobby takes it.
    state.on_event(&Event::Calls(CallsEvt::CameraPreview {
        request,
        room: room(),
        on: true,
    }));
    assert!(!state.in_lobby());
    assert!(!state.wants_frames());
    assert!(state.error.is_none());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn lobby_camera_device_error_turns_camera_off() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::SelectCamera("cam-2".to_owned()));
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::SetCameraDevice { request, .. }) => request,
        other => panic!("expected SetCameraDevice, got {other:?}"),
    };

    state.on_event(&network_error(request));
    assert!(
        state
            .lobby
            .as_ref()
            .is_some_and(|lobby| !lobby.camera_on && lobby.camera_device.is_none())
    );
    assert_eq!(
        state.error.as_deref(),
        Some(t!("w8-call-camera-unavailable").as_str())
    );
}

#[test]
fn lobby_audio_settings_error_shown() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Audio));
    let _ = state.take_outbox();

    // The settings are stored: the request is done, and no error is shown.
    let _ = state.update(CallMessage::SelectInput("mic-2".to_owned()));
    let stored = match only_command(&mut state) {
        Command::Calls(CallsCmd::SetAudioSettings { request, .. }) => request,
        other => panic!("expected SetAudioSettings, got {other:?}"),
    };
    assert!(
        state
            .lobby
            .as_ref()
            .is_some_and(|lobby| lobby.settings_request == Some(stored))
    );
    state.on_event(&Event::Calls(CallsEvt::AudioSettingsSet {
        request: stored,
    }));
    assert!(
        state
            .lobby
            .as_ref()
            .is_some_and(|lobby| lobby.settings_request.is_none())
    );
    assert!(state.error.is_none());

    // The next choice fails: the lobby stays open and says so.
    let _ = state.update(CallMessage::SelectOutput("spk-1".to_owned()));
    let request = match only_command(&mut state) {
        Command::Calls(CallsCmd::SetAudioSettings { request, .. }) => request,
        other => panic!("expected SetAudioSettings, got {other:?}"),
    };
    state.on_event(&network_error(request));
    assert!(state.in_lobby());
    assert_eq!(
        state.error.as_deref(),
        Some(t!("w8-call-lobby-device-failed").as_str())
    );
}

#[test]
fn lobby_restored_after_join_failure() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::ToggleMic);
    let _ = state.take_outbox();

    let _ = state.update(CallMessage::Join(CallIntent::Video));
    let join = join_request(&mut state);
    assert!(!state.in_lobby());

    state.on_event(&network_error(join));
    assert!(state.in_lobby());
    assert_eq!(
        state.error.as_deref(),
        Some(t!("w8-call-join-failed").as_str())
    );
    // The lobby keeps its microphone choice, and its camera is on again with a new preview.
    let restart = camera_request(&state.take_outbox(), true);
    assert!(
        state.lobby.as_ref().is_some_and(|lobby| lobby.mic_muted
            && lobby.camera_on
            && lobby.preview == Some(restart))
    );
}

#[test]
fn joined_drops_the_lobby_of_the_join() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::Join(CallIntent::Video));
    let join = join_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request: join,
        room: room(),
    }));
    assert!(state.in_call());
    assert!(!state.in_lobby());
    assert!(state.joining_lobby.is_none());
    assert!(state.take_outbox().is_empty());
}

const ALICE: &str = "@alice:example.org:ALICE";
const BOB: &str = "@bob:example.org:BOB";
const OWN: &str = "@me:example.org:LATTICE";

/// A state joined to the call, this device named `OWN`, with the remote participants `identities`
/// in the call.
fn with_remotes(identities: &[&str]) -> CallScreen {
    let mut state = joined(local(false));
    state.set_own(
        UserId("@me:example.org".to_owned()),
        DeviceId("LATTICE".to_owned()),
    );
    for identity in identities {
        state.on_event(&Event::Calls(CallsEvt::ParticipantChanged {
            room: room(),
            participant: participant(identity),
        }));
    }
    state
}

fn speak(state: &mut CallScreen, identities: &[&str]) {
    state.on_event(&Event::Calls(CallsEvt::Speakers {
        room: room(),
        identities: identities.iter().map(|id| (*id).to_owned()).collect(),
    }));
}

fn screen_share_key(room: &RoomId, identity: &str) -> VideoKey {
    VideoKey {
        room: room.clone(),
        participant: identity.to_owned(),
        source: VideoSource::Screenshare,
    }
}

#[test]
fn spotlight_focus_pinned_wins_over_speaker() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[BOB]);
    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    assert_eq!(spotlight_focus(&state).as_deref(), Some(ALICE));
}

#[test]
fn spotlight_focus_pinned_own_identity_is_kept() {
    let mut state = with_remotes(&[ALICE]);
    let _ = state.update(CallMessage::Pin(Some(OWN.to_owned())));
    assert_eq!(spotlight_focus(&state).as_deref(), Some(OWN));
}

#[test]
fn spotlight_focus_pin_of_a_departed_participant_falls_back() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[BOB]);
    let _ = state.update(CallMessage::Pin(Some(
        "@carol:example.org:CAROL".to_owned(),
    )));
    assert_eq!(spotlight_focus(&state).as_deref(), Some(BOB));

    // A pinned participant that leaves the call is no longer focused: the focus falls back.
    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    state.on_event(&Event::Calls(CallsEvt::ParticipantLeft {
        room: room(),
        identity: ALICE.to_owned(),
    }));
    assert_eq!(spotlight_focus(&state).as_deref(), Some(BOB));
}

#[test]
fn spotlight_focus_first_remote_speaker() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[BOB, ALICE]);
    // The speakers are in identity order: alice first.
    assert_eq!(spotlight_focus(&state).as_deref(), Some(ALICE));
}

#[test]
fn spotlight_focus_own_speaking_is_not_a_remote_speaker() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[OWN, BOB]);
    assert_eq!(spotlight_focus(&state).as_deref(), Some(BOB));
}

#[test]
fn spotlight_focus_sharer_before_first_remote() {
    let mut state = with_remotes(&[ALICE, BOB]);
    let _ = state.update(CallMessage::Frames(frames(vec![(
        screen_share_key(&room(), BOB),
        frame(3),
    )])));
    assert_eq!(spotlight_focus(&state).as_deref(), Some(BOB));

    // A speaker still wins over a sharer.
    speak(&mut state, &[ALICE]);
    assert_eq!(spotlight_focus(&state).as_deref(), Some(ALICE));
}

#[test]
fn spotlight_focus_first_remote_then_self() {
    let state = with_remotes(&[BOB, ALICE]);
    assert_eq!(spotlight_focus(&state).as_deref(), Some(ALICE));

    let alone = with_remotes(&[]);
    assert_eq!(spotlight_focus(&alone).as_deref(), Some(OWN));

    let mut unnamed = joined(local(false));
    assert_eq!(spotlight_focus(&unnamed), None);
    unnamed.set_own(
        UserId("@me:example.org".to_owned()),
        DeviceId("LATTICE".to_owned()),
    );
    assert_eq!(spotlight_focus(&unnamed).as_deref(), Some(OWN));
}

#[test]
fn pin_toggles_and_switches_to_spotlight() {
    let mut state = with_remotes(&[ALICE, BOB]);
    assert_eq!(state.layout, CallLayout::Grid);

    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    assert_eq!(state.pinned.as_deref(), Some(ALICE));
    assert_eq!(state.layout, CallLayout::Spotlight);

    // Another tile takes the pin.
    let _ = state.update(CallMessage::Pin(Some(BOB.to_owned())));
    assert_eq!(state.pinned.as_deref(), Some(BOB));

    // The pinned tile again unpins; the layout stays the spotlight.
    let _ = state.update(CallMessage::Pin(Some(BOB.to_owned())));
    assert_eq!(state.pinned, None);
    assert_eq!(state.layout, CallLayout::Spotlight);

    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    let _ = state.update(CallMessage::Pin(None));
    assert_eq!(state.pinned, None);
}

#[test]
fn leaving_the_call_drops_the_pin() {
    let mut state = with_remotes(&[ALICE]);
    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    let _ = state.update(CallMessage::Leave);
    state.on_event(&Event::Calls(CallsEvt::Left {
        request: None,
        room: room(),
    }));
    assert_eq!(state.pinned, None);
}

#[test]
fn set_layout_switches_between_grid_and_spotlight() {
    let mut state = with_remotes(&[ALICE]);
    let _ = state.update(CallMessage::SetLayout(CallLayout::Spotlight));
    assert_eq!(state.layout, CallLayout::Spotlight);
    let _ = state.update(CallMessage::SetLayout(CallLayout::Grid));
    assert_eq!(state.layout, CallLayout::Grid);
    // Choosing a layout pins nothing.
    assert_eq!(state.pinned, None);
}

#[test]
fn return_to_call_sends_nothing_from_the_screen() {
    let mut state = with_remotes(&[ALICE]);
    let _ = state.update(CallMessage::ReturnToCall);
    assert!(state.take_outbox().is_empty());
    assert!(state.in_call());
}

#[test]
fn spotlight_shows_the_screen_share_of_the_focus() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[ALICE]);
    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), ALICE), frame(1)),
        (screen_share_key(&room(), ALICE), frame(2)),
    ])));
    let share = state
        .video
        .get(&screen_share_key(&room(), ALICE))
        .map(|handle| handle.id());
    let camera = state
        .video
        .get(&key(&room(), ALICE))
        .map(|handle| handle.id());
    // The focus shows its share; the grid keeps the camera.
    assert_eq!(
        frame_for(&state, Some(ALICE), true).map(|handle| handle.id()),
        share
    );
    assert_eq!(
        frame_for(&state, Some(ALICE), false).map(|handle| handle.id()),
        camera
    );
    // Without a share, the focus shows its camera.
    assert_eq!(
        frame_for(&state, Some(BOB), true).map(|handle| handle.id()),
        None
    );
}

#[test]
fn view_builds_in_both_layouts() {
    let mut state = with_remotes(&[ALICE, BOB]);
    speak(&mut state, &[BOB]);
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), ALICE),
        frame(1),
    )])));
    let _ = state.view();
    let _ = state.update(CallMessage::SetLayout(CallLayout::Spotlight));
    let _ = state.view();
    let _ = state.update(CallMessage::Pin(Some(ALICE.to_owned())));
    let _ = state.view();
}

#[test]
fn open_picker_lists_then_fills_it() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    assert!(
        state.screen_sources.is_none(),
        "the picker waits for the listing"
    );

    let sources = vec![
        source("monitor:1", ScreenSourceKind::Monitor),
        source("window:7", ScreenSourceKind::Window),
    ];
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request,
        sources: sources.clone(),
    }));
    assert_eq!(state.screen_sources, Some(sources));
    assert!(state.listing.is_none());
    let _ = state.view();
}

#[test]
fn screen_listing_of_other_request_is_ignored() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request: RequestId(request.0.wrapping_add(1)),
        sources: vec![source("monitor:1", ScreenSourceKind::Monitor)],
    }));
    assert!(state.screen_sources.is_none());
    assert_eq!(state.listing, Some(request));
}

#[test]
fn empty_picker_builds_with_nothing_to_share() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request,
        sources: Vec::new(),
    }));
    assert_eq!(state.screen_sources, Some(Vec::new()));
    let _ = state.view();
}

#[test]
fn cancel_closes_the_picker_without_a_command() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request,
        sources: vec![source("monitor:1", ScreenSourceKind::Monitor)],
    }));

    let _ = state.update(CallMessage::CloseScreenPicker);
    assert!(state.screen_sources.is_none());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn share_screen_sends_the_command_with_the_id() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request,
        sources: vec![source("window:7", ScreenSourceKind::Window)],
    }));

    let _ = state.update(CallMessage::ShareScreen("window:7".to_owned()));
    let (share, source) = share_command(&mut state);
    assert_eq!(source.as_deref(), Some("window:7"));
    assert_eq!(state.sharing.map(|(id, _)| id), Some(share));
    assert!(state.screen_sources.is_none(), "picking closes the picker");
}

#[test]
fn stop_sharing_sends_no_source() {
    let mut state = joined(sharing());
    let _ = state.update(CallMessage::StopScreenShare);
    let (share, source) = share_command(&mut state);
    assert_eq!(source, None);
    assert_eq!(state.sharing.map(|(id, _)| id), Some(share));
}

#[test]
fn share_error_shows_the_banner_and_keeps_the_call() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::ShareScreen("monitor:1".to_owned()));
    let (share, _) = share_command(&mut state);

    state.on_event(&network_error(share));
    assert!(state.sharing.is_none());
    assert!(state.error.is_some());
    assert!(state.in_call());
}

#[test]
fn local_media_answers_the_share() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::ShareScreen("monitor:1".to_owned()));
    let _ = share_command(&mut state);
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room(),
        media: sharing(),
    }));
    assert!(state.sharing.is_none());
    assert!(state.local.screen_sharing);
}

#[test]
fn camera_media_does_not_settle_a_pending_share() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::ShareScreen("monitor:1".to_owned()));
    let (share, _) = share_command(&mut state);
    let camera_on = LocalMediaVm {
        camera_on: true,
        ..local(false)
    };
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room(),
        media: camera_on,
    }));
    assert_eq!(state.sharing.map(|(id, _)| id), Some(share));

    state.on_event(&network_error(share));
    assert!(state.sharing.is_none());
    assert!(state.error.is_some(), "the share error is still shown");
}

#[test]
fn leaving_resets_the_local_media() {
    let mut state = joined(sharing());
    state.on_event(&Event::Calls(CallsEvt::Left {
        request: None,
        room: room(),
    }));
    assert_eq!(
        state.local,
        LocalMediaVm {
            audio_available: false,
            mic_muted: false,
            camera_on: false,
            screen_sharing: false,
            screen_share_available: false,
        }
    );
}

#[test]
fn share_button_follows_screen_sharing() {
    let (label, message) = share_action(false);
    assert_eq!(label, t!("w8-call-share-screen"));
    assert!(matches!(message, CallMessage::OpenScreenPicker));

    let (label, message) = share_action(true);
    assert_eq!(label, t!("w8-call-stop-share"));
    assert!(matches!(message, CallMessage::StopScreenShare));
}

#[test]
fn share_commands_need_the_call() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::OpenScreenPicker);
    let _ = state.update(CallMessage::ShareScreen("monitor:1".to_owned()));
    let _ = state.update(CallMessage::StopScreenShare);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn failed_listing_is_an_error_of_the_picker() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Other("listing".to_owned()),
    });
    assert!(state.screen_sources.is_none());
    assert!(state.listing.is_none());
    assert_eq!(state.error, Some(t!("w8-call-share-list-failed")));
}

#[test]
fn leaving_drops_the_picker_and_pending_share() {
    let mut state = joined(local(false));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let request = list_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::ScreenSources {
        request,
        sources: vec![source("monitor:1", ScreenSourceKind::Monitor)],
    }));
    let _ = state.update(CallMessage::OpenScreenPicker);
    let _ = state.take_outbox();

    state.on_event(&Event::Calls(CallsEvt::Left {
        request: None,
        room: room(),
    }));
    assert!(state.screen_sources.is_none());
    assert!(state.listing.is_none());
    assert!(state.sharing.is_none());
}

#[test]
fn own_screen_share_gets_its_own_tile_after_the_camera_tile() {
    let mut state = joined(sharing());
    let own = "@me:example.org:LATTICE";
    state.set_own(
        UserId("@me:example.org".to_owned()),
        DeviceId("LATTICE".to_owned()),
    );
    let slot = |screen| Slot {
        identity: Some(own),
        screen,
    };
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), own),
        frame(1),
    )])));
    assert_eq!(order(&state), vec![slot(false)]);

    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), own), frame(1)),
        (screen_share_key(&room(), own), frame(2)),
    ])));
    assert_eq!(order(&state), vec![slot(false), slot(true)]);
    let _ = state.view();

    // The track goes: its tile goes.
    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), own),
        frame(1),
    )])));
    assert_eq!(order(&state), vec![slot(false)]);
}

#[test]
fn remote_screen_share_gets_a_tile_next_to_its_camera() {
    let mut state = with_remotes(&[ALICE, BOB]);
    let slot = |identity, screen| Slot {
        identity: Some(identity),
        screen,
    };
    let own = "@me:example.org:LATTICE";
    assert_eq!(
        order(&state),
        vec![slot(own, false), slot(ALICE, false), slot(BOB, false)]
    );

    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), ALICE), frame(1)),
        (screen_share_key(&room(), ALICE), frame(2)),
    ])));
    assert_eq!(
        order(&state),
        vec![
            slot(own, false),
            slot(ALICE, false),
            slot(ALICE, true),
            slot(BOB, false)
        ]
    );
    let _ = state.view();
    let _ = state.update(CallMessage::SetLayout(CallLayout::Spotlight));
    let _ = state.view();

    let _ = state.update(CallMessage::Frames(frames(vec![(
        key(&room(), ALICE),
        frame(1),
    )])));
    assert_eq!(order(&state).len(), 3);
}

fn legacy_event(room: &RoomId, state: LegacyCallState) -> Event {
    Event::Calls(CallsEvt::LegacyCall {
        request: None,
        room: room.clone(),
        call: Some(LegacyCallVm {
            call_id: "call-1".to_owned(),
            peer: UserId::from("@alice:example.org"),
            video: true,
            outgoing: false,
            state,
        }),
    })
}

fn sent_commands(state: &mut CallScreen) -> Vec<Command> {
    state.take_outbox()
}

#[test]
fn legacy_ring_leave_declines_and_connected_leave_hangs_up() {
    let room = room();
    let mut state = CallScreen::new(room.clone());
    state.on_event(&legacy_event(&room, LegacyCallState::Ringing));
    assert!(state.legacy_live());
    assert!(state.holds_call());
    assert!(!state.in_call(), "a ring is answered from its toast first");

    let _ = state.update(CallMessage::Leave);
    assert!(matches!(
        sent_commands(&mut state).as_slice(),
        [Command::Calls(CallsCmd::RejectLegacyCall { .. })]
    ));

    state.on_event(&legacy_event(&room, LegacyCallState::Connected));
    assert!(state.in_call());
    let _ = state.update(CallMessage::Leave);
    assert!(matches!(
        sent_commands(&mut state).as_slice(),
        [Command::Calls(CallsCmd::HangupLegacyCall { .. })]
    ));
}

#[test]
fn legacy_call_ended_leaves_the_screen_idle() {
    let room = room();
    let mut state = CallScreen::new(room.clone());
    state.on_event(&legacy_event(&room, LegacyCallState::Connected));
    state.on_event(&legacy_event(
        &room,
        LegacyCallState::Ended(LegacyEndReason::Hangup),
    ));
    assert!(!state.legacy_live());
    assert!(!state.in_call());
    assert!(state.is_idle());
}

#[test]
fn legacy_camera_toggle_goes_to_the_call_and_a_failure_is_shown() {
    let room = room();
    let mut state = CallScreen::new(room.clone());
    state.on_event(&legacy_event(&room, LegacyCallState::Connected));
    let _ = state.update(CallMessage::ToggleCamera);
    let request = match sent_commands(&mut state).as_slice() {
        [
            Command::Calls(CallsCmd::SetCameraOn {
                request,
                room: r,
                on: true,
            }),
        ] if *r == room => *request,
        other => panic!("one camera command on: {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert_eq!(
        state.error.as_deref(),
        Some(t!("w16-voip-camera-failed").as_str())
    );
}

#[test]
fn legacy_camera_answer_updates_the_local_media() {
    let room = room();
    let mut state = CallScreen::new(room.clone());
    state.on_event(&legacy_event(&room, LegacyCallState::Connected));
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room.clone(),
        media: LocalMediaVm {
            audio_available: true,
            mic_muted: true,
            camera_on: true,
            screen_sharing: false,
            screen_share_available: false,
        },
    }));
    assert!(state.local.camera_on);
    assert!(state.local.mic_muted);
}

#[test]
fn legacy_ring_says_voice_or_video_by_its_invite() {
    let name = "Alice";
    let voice = super::incoming::legacy_toast(1, name, false, (), ());
    assert!(voice.text.contains("Incoming voice call"), "{}", voice.text);
    assert!(!voice.text.contains("video"), "{}", voice.text);
    let video = super::incoming::legacy_toast(2, name, true, (), ());
    assert!(video.text.contains("Incoming video call"), "{}", video.text);
}

/// Whether `commands` are one command that turns the camera off.
fn is_camera_off(commands: &[Command]) -> bool {
    matches!(
        commands,
        [Command::Calls(CallsCmd::SetCameraOn { on: false, .. })]
    )
}

fn camera_media() -> LocalMediaVm {
    LocalMediaVm {
        camera_on: true,
        ..local(false)
    }
}

fn media_event(media: LocalMediaVm) -> Event {
    Event::Calls(CallsEvt::LocalMedia {
        room: room(),
        media,
    })
}

#[test]
fn covered_while_joining_turns_the_camera_off_once_joined() {
    for uncovered_first in [false, true] {
        let (mut state, _) = video_lobby();
        let _ = state.update(CallMessage::Join(CallIntent::Video));
        let request = join_request(&mut state);
        state.set_covered(true);
        // The join is told at once, so that it does not start the camera at all.
        assert!(is_camera_off(&state.take_outbox()));
        assert!(state.connecting() && !state.mic_muted());
        if uncovered_first {
            state.set_covered(false);
        }
        state.on_event(&Event::Calls(CallsEvt::Joined {
            request,
            room: room(),
        }));
        state.on_event(&media_event(camera_media()));
        assert!(is_camera_off(&state.take_outbox()));
    }
}

#[test]
fn covered_join_that_fails_opens_its_lobby_without_the_camera() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::Join(CallIntent::Video));
    let request = join_request(&mut state);
    state.set_covered(true);
    assert!(is_camera_off(&state.take_outbox()));
    state.on_event(&network_error(request));
    assert!(state.in_lobby() && !state.lobby_wants_camera());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn covered_lobby_has_no_camera() {
    let (mut state, _) = video_lobby();
    state.set_covered(true);
    assert!(is_camera_off(&state.take_outbox()));
    let mut state = CallScreen::new(room());
    state.set_covered(true);
    let _ = state.update(CallMessage::OpenLobby(CallIntent::Video));
    assert!(state.in_lobby() && !state.lobby_wants_camera());
}

#[test]
fn covered_call_stops_its_camera_and_its_share_even_late() {
    let mut state = joined(LocalMediaVm {
        screen_sharing: true,
        ..camera_media()
    });
    state.set_covered(true);
    let commands = state.take_outbox();
    assert!(
        matches!(
            commands.as_slice(),
            [
                Command::Calls(CallsCmd::SetCameraOn { on: false, .. }),
                Command::Calls(CallsCmd::SetScreenShare { source: None, .. }),
            ]
        ),
        "{commands:?}"
    );
    state.on_event(&media_event(local(false)));
    state.set_covered(true);
    assert!(state.take_outbox().is_empty(), "nothing is on any more");
    // A share asked for before the lock starts now.
    state.on_event(&media_event(sharing()));
    let commands = state.take_outbox();
    assert!(matches!(
        commands.as_slice(),
        [Command::Calls(CallsCmd::SetScreenShare {
            source: None,
            ..
        })]
    ));
    // After the unlock the camera is the user's again.
    state.set_covered(false);
    state.on_event(&media_event(camera_media()));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn hanging_up_a_pending_join_leaves_once_joined() {
    let mut state = CallScreen::new(room());
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    let _ = state.update(CallMessage::Leave);
    assert!(!state.connecting() && state.holds_call());
    assert!(state.take_outbox().is_empty());
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: room(),
    }));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Calls(CallsCmd::Leave { .. })]
    ));
}

#[test]
fn hanging_up_a_join_that_fails_reports_nothing() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::Join(CallIntent::Video));
    let request = join_request(&mut state);
    let _ = state.update(CallMessage::Leave);
    state.on_event(&network_error(request));
    assert!(state.is_idle());
}

#[test]
fn the_microphone_is_told_as_it_is() {
    let (mut state, _) = video_lobby();
    let _ = state.update(CallMessage::ToggleMic);
    let _ = state.update(CallMessage::Join(CallIntent::Video));
    let request = join_request(&mut state);
    assert!(state.mic_muted(), "the join starts muted");
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: room(),
    }));
    assert!(state.mic_muted());
    state.on_event(&media_event(local(false)));
    assert!(!state.mic_muted());
    state.on_event(&media_event(LocalMediaVm {
        audio_available: false,
        ..local(false)
    }));
    assert!(state.mic_muted(), "without a microphone nothing is sent");

    let mut state = CallScreen::new(room());
    state.on_event(&legacy_event(&room(), LegacyCallState::Connecting));
    assert!(!state.mic_muted(), "unknown counts as on");
}
