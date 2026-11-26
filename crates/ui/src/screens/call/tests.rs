use std::collections::BTreeMap;
use std::sync::Arc;

use lattice_core::api::calls::{
    CallIntent, CallParticipantVm, CallsCmd, CallsEvt, LocalMediaVm, VideoFrameVm, VideoFrames,
    VideoKey, VideoSource,
};
use lattice_core::api::{Area, Command, DeviceId, ErrorKind, Event, RequestId, RoomId, UserId};

use super::tiles::local_frame;
use super::{CallMessage, CallScreen};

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
    assert!(local_frame(&state).is_none());

    // With the frame of its own identity, the local tile takes that one.
    let _ = state.update(CallMessage::Frames(frames(vec![
        (key(&room(), alice), frame(1)),
        (key(&room(), own), frame(2)),
    ])));
    assert_eq!(
        local_frame(&state).map(|handle| handle.id()),
        state
            .video
            .get(&key(&room(), own))
            .map(|handle| handle.id()),
    );
}
