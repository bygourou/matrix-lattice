//! Gallery page of the call lobby (W8, task 8.4b): the lobby of a call this device is not in, with
//! the audio devices and cameras the fake core lists. As the call page, the page keeps the screen
//! state and the fake core answers its commands; fixtures are plain `lattice_core::api` data; no
//! network, no camera.

use lattice_core::api::calls::{CallIntent, LocalMediaVm};
use lattice_core::api::{DeviceId, UserId};
use ui::screens::call::{CallMessage, CallScreen};

use super::in_call::{Hardware, page_with};
use crate::fixtures::call as fixtures;
use crate::registry::{Page, PageView};

/// The page, with fixtures `audio` (default), `video`, `no-devices` and `preview-off`.
pub fn page() -> Page {
    Page {
        name: "call-lobby",
        fixtures: &["audio", "video", "no-devices", "preview-off"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let (intent, hardware) = match fixture {
        "video" => (CallIntent::Video, Hardware::default()),
        "no-devices" => (
            CallIntent::Audio,
            Hardware {
                devices: fixtures::Devices::default(),
                ..Hardware::default()
            },
        ),
        "preview-off" => (
            CallIntent::Video,
            Hardware {
                camera_opens: false,
                ..Hardware::default()
            },
        ),
        _ => (CallIntent::Audio, Hardware::default()),
    };
    let mut state = CallScreen::new(fixtures::room());
    state.set_own(
        UserId(fixtures::LOCAL_USER.to_owned()),
        DeviceId(fixtures::LOCAL_DEVICE.to_owned()),
    );
    let _ = state.update(CallMessage::OpenLobby(intent));
    if fixture == "video" {
        // The preview's own frame, keyed by this device's identity.
        let room = fixtures::room();
        let _ = state.update(CallMessage::Frames(fixtures::frames(vec![(
            fixtures::camera_key(&room, &fixtures::local_identity()),
            fixtures::frame(40),
        )])));
    }
    let media = LocalMediaVm {
        audio_available: true,
        mic_muted: false,
        camera_on: false,
        screen_sharing: false,
        screen_share_available: true,
    };
    page_with(state, media, hardware)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn audio_lists_the_device_choices() {
        // The dropdowns' selected text is drawn by the renderer: the dump shows their headings only.
        let out = dump("audio");
        for wanted in ["Microphone", "Speaker", "Camera", "Join", "Cancel"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    /// Whether the dump has a node labelled exactly `heading` (the heading of a device choice). The
    /// label is quoted in the dump, so `"Camera"` does not match `"Camera unavailable"`.
    fn has_heading(out: &str, heading: &str) -> bool {
        let quoted = format!("{heading:?}");
        out.lines().any(|line| line.contains(&quoted))
    }

    #[test]
    fn no_devices_says_so_for_each_kind() {
        let out = dump("no-devices");
        for heading in ["Microphone", "Speaker", "Camera"] {
            assert!(has_heading(&out, heading), "{heading} missing from:\n{out}");
        }
        for wanted in ["No microphone found", "No speaker found", "No camera found"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Default"), "{out}");
    }

    #[test]
    fn preview_off_says_the_camera_is_unavailable() {
        let out = dump("preview-off");
        assert!(out.contains("Camera unavailable"), "{out}");
    }
}
