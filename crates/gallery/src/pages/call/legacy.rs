//! Gallery page of the 1:1 call (W16.9e): the ring in and out, the call connecting, connected (voice
//! and video) and ended. The screen takes the core's legacy call events; the frames of the other
//! side and of this device come from the video subscription, as fixtures. No network, no camera.

use lattice_core::api::calls::{
    CallsEvt, LegacyCallState, LegacyCallVm, LegacyEndReason, LocalMediaVm,
};
use lattice_core::api::{Event, UserId};
use ui::screens::call::{CallMessage, CallScreen};

use super::in_call::{Hardware, page_with};
use crate::fixtures::call as fixtures;
use crate::registry::{Page, PageView};

/// The page, with fixtures `ringing-in` (an incoming ring), `ringing-out` (our invite), `connecting`,
/// `connected-voice`, `connected-video` (the frames of both sides) and `ended` (no answer).
pub fn page() -> Page {
    Page {
        name: "call-legacy",
        fixtures: &[
            "ringing-in",
            "ringing-out",
            "connecting",
            "connected-voice",
            "connected-video",
            "ended",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let video = fixture == "connected-video";
    let (state, outgoing) = match fixture {
        "ringing-out" => (LegacyCallState::Inviting, true),
        "connecting" => (LegacyCallState::Connecting, true),
        "connected-voice" | "connected-video" => (LegacyCallState::Connected, true),
        "ended" => (LegacyCallState::Ended(LegacyEndReason::NoAnswer), true),
        _ => (LegacyCallState::Ringing, false),
    };
    let room = fixtures::room();
    let peer = fixtures::user("alice");
    let mut screen = CallScreen::new(room.clone());
    screen.on_event(&Event::Calls(CallsEvt::LegacyCall {
        request: None,
        room: room.clone(),
        call: Some(LegacyCallVm {
            call_id: "legacy-call".to_owned(),
            peer: UserId::from(peer.as_str()),
            video,
            outgoing,
            state,
        }),
    }));
    if video {
        let frames = fixtures::frames(vec![
            (fixtures::camera_key(&room, &peer), fixtures::frame(3)),
            (
                fixtures::camera_key(&room, &fixtures::local_identity()),
                fixtures::frame(9),
            ),
        ]);
        let _ = screen.update(CallMessage::Frames(frames));
    }
    let media = LocalMediaVm {
        audio_available: true,
        mic_muted: false,
        camera_on: video,
        screen_sharing: false,
        screen_share_available: false,
    };
    page_with(screen, media, Hardware::default())
}
