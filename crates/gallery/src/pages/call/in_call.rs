//! Gallery page of the call screen (W8, task 8.4a-1): the banner of a call this device is not in,
//! and the in-call view. The page keeps the screen state: its messages are applied to it, and the
//! commands the screen queues are answered by a fake core, as the app would answer them. Fixtures
//! are plain `lattice_core::api` data; no network, no camera.

use iced::Element;
use iced::widget::{container, text};
use lattice_core::api::calls::{CallIntent, CallsCmd, CallsEvt, LocalMediaVm};
use lattice_core::api::{Area, Command, ErrorKind, Event, RequestId};
use ui::screens::call::pip;
use ui::screens::call::{CallLayout, CallMessage, CallScreen};

use crate::fixtures::call as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The name of the room of the call, as the picture-in-picture card shows it.
const ROOM_NAME: &str = "Design review";

/// The page, with fixtures `none` (default), `ongoing`, `joining`, `audio`, `video`, `many`,
/// `error`, `spotlight` (the video call in the spotlight layout), `pip` (the card of the video
/// call, alone), `sharing` (the video call, this device sharing its screen, the share picker
/// open) and `no-screen` (the video call with no screen source: no share button).
pub fn page() -> Page {
    Page {
        name: "call",
        fixtures: &[
            "none",
            "ongoing",
            "joining",
            "audio",
            "video",
            "many",
            "error",
            "spotlight",
            "pip",
            "sharing",
            "no-screen",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let state = match fixture {
        "ongoing" => ongoing(),
        "joining" => joining(),
        "audio" => joined(CallIntent::Audio, 2),
        "video" => video(),
        "no-screen" => no_screen(),
        "many" => joined(CallIntent::Audio, fixtures::NAMES.len()),
        "error" => failed_join(),
        "spotlight" => spotlight(),
        "pip" => video(),
        "sharing" => sharing(),
        _ => CallScreen::new(fixtures::room()),
    };
    let media = LocalMediaVm {
        audio_available: true,
        mic_muted: false,
        camera_on: matches!(fixture, "video" | "spotlight" | "pip" | "sharing"),
        screen_sharing: fixture == "sharing",
        screen_share_available: fixture != "no-screen",
    };
    page_of(state, media, Hardware::default(), fixture == "pip")
}

/// What the fake core knows of the device beyond the call: the audio devices and cameras it lists,
/// and whether its camera opens.
pub(super) struct Hardware {
    /// The devices the core lists.
    pub(super) devices: fixtures::Devices,
    /// Whether the camera starts; when it does not, turning it on fails.
    pub(super) camera_opens: bool,
}

impl Default for Hardware {
    fn default() -> Self {
        Self {
            devices: fixtures::devices(),
            camera_opens: true,
        }
    }
}

/// The page of `state`, with the local `media` and the `hardware` the fake core answers with. The
/// commands `state` already queued (a lobby's device listing, say) are answered, as the core would.
pub(super) fn page_with(
    state: CallScreen,
    media: LocalMediaVm,
    hardware: Hardware,
) -> Box<dyn PageView> {
    page_of(state, media, hardware, false)
}

/// [`page_with`], or the picture-in-picture card of the call alone when `card` is set.
fn page_of(
    state: CallScreen,
    media: LocalMediaVm,
    hardware: Hardware,
    card: bool,
) -> Box<dyn PageView> {
    let mut page = CallPage {
        state,
        media,
        log: Vec::new(),
        hardware,
        card,
    };
    for command in page.state.take_outbox() {
        for event in page.answers(&command) {
            page.state.on_event(&event);
        }
    }
    Box::new(page)
}

/// A state where the room has a call of two devices, and this device is not in it.
fn ongoing() -> CallScreen {
    let mut state = CallScreen::new(fixtures::room());
    state.on_event(&Event::Calls(CallsEvt::RoomCall {
        room: fixtures::room(),
        call: Some(fixtures::ongoing_call(2)),
    }));
    state
}

/// The ongoing call, with a join pending (its request queued, not answered).
fn joining() -> CallScreen {
    let mut state = ongoing();
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let _ = state.take_outbox();
    state
}

/// This device joined with `intent`, with the first `remotes` names of [`fixtures::NAMES`] in the
/// call; the first remote one speaks.
fn joined(intent: CallIntent, remotes: usize) -> CallScreen {
    let video = matches!(intent, CallIntent::Video);
    let mut state = ongoing();
    let _ = state.update(CallMessage::Join(intent));
    let request = join_request(&mut state);
    state.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: fixtures::room(),
    }));
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: fixtures::room(),
        media: LocalMediaVm {
            audio_available: true,
            mic_muted: false,
            camera_on: video,
            screen_sharing: false,
            screen_share_available: true,
        },
    }));
    for (index, name) in fixtures::NAMES.iter().take(remotes).enumerate() {
        state.on_event(&Event::Calls(CallsEvt::ParticipantChanged {
            room: fixtures::room(),
            participant: fixtures::participant(name, index % 3 == 1, index % 2 == 0),
        }));
    }
    if let Some(name) = fixtures::NAMES.first().filter(|_| remotes > 0) {
        state.on_event(&Event::Calls(CallsEvt::Speakers {
            room: fixtures::room(),
            identities: vec![fixtures::identity(name)],
        }));
    }
    let _ = state.take_outbox();
    state
}

/// The video call in the spotlight layout: the first remote participant speaks, so it is the focus.
fn spotlight() -> CallScreen {
    let mut state = video();
    let _ = state.update(CallMessage::SetLayout(CallLayout::Spotlight));
    state
}

/// A video call: the camera of this device and of two remote participants is on.
/// The video call with no screen source: the share button is not offered.
fn no_screen() -> CallScreen {
    let mut state = video();
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: fixtures::room(),
        media: LocalMediaVm {
            audio_available: true,
            mic_muted: false,
            camera_on: true,
            screen_sharing: false,
            screen_share_available: false,
        },
    }));
    state
}

fn video() -> CallScreen {
    let mut state = joined(CallIntent::Video, 2);
    let room = fixtures::room();
    let _ = state.update(CallMessage::Frames(fixtures::frames(vec![
        (
            fixtures::camera_key(&room, &fixtures::local_identity()),
            fixtures::frame(40),
        ),
        (
            fixtures::camera_key(&room, &fixtures::identity(fixtures::NAMES[0])),
            fixtures::frame(120),
        ),
        (
            fixtures::camera_key(&room, &fixtures::identity(fixtures::NAMES[1])),
            fixtures::frame(200),
        ),
    ])));
    state
}

/// The video call with this device sharing its screen, and the share picker open on the screens
/// and windows. The picker is listed by the fake core as the page is built.
fn sharing() -> CallScreen {
    let mut state = joined(CallIntent::Video, 2);
    let room = fixtures::room();
    let local = fixtures::local_identity();
    state.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room.clone(),
        media: LocalMediaVm {
            audio_available: true,
            mic_muted: false,
            camera_on: true,
            screen_sharing: true,
            screen_share_available: true,
        },
    }));
    let _ = state.update(CallMessage::Frames(fixtures::frames(vec![
        (fixtures::camera_key(&room, &local), fixtures::frame(40)),
        (fixtures::screen_key(&room, &local), fixtures::frame(90)),
        (
            fixtures::camera_key(&room, &fixtures::identity(fixtures::NAMES[0])),
            fixtures::frame(120),
        ),
        (
            fixtures::camera_key(&room, &fixtures::identity(fixtures::NAMES[1])),
            fixtures::frame(200),
        ),
    ])));
    let _ = state.update(CallMessage::OpenScreenPicker);
    state
}

/// The ongoing call, where the join was refused by the network.
fn failed_join() -> CallScreen {
    let mut state = ongoing();
    let _ = state.update(CallMessage::Join(CallIntent::Audio));
    let request = join_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Calls,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    state
}

/// The request of the join in the outbox of `state`.
fn join_request(state: &mut CallScreen) -> RequestId {
    state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Calls(CallsCmd::Join { request, .. }) => Some(*request),
            _ => None,
        })
        .unwrap_or(RequestId(0))
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct CallPage {
    state: CallScreen,
    /// The local media as the fake core holds it.
    media: LocalMediaVm,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
    /// The devices and the camera the fake core has.
    hardware: Hardware,
    /// Whether the page shows the picture-in-picture card alone, not the screen.
    card: bool,
}

impl PageView for CallPage {
    fn view(&self) -> Element<'_, PageMsg> {
        if self.card {
            return pip::pip(&self.state, ROOM_NAME).map(PageMsg::new);
        }
        // The real call view draws nothing without a call; the gallery says so.
        if self.state.is_idle() {
            return container(text("No call in this room."))
                .padding(16.0)
                .into();
        }
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued the way the core would.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<CallMessage>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
            for event in self.answers(&command) {
                self.state.on_event(&event);
            }
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

impl CallPage {
    /// The events the fake core answers `command` with, updating the local media it keeps.
    fn answers(&mut self, command: &Command) -> Vec<Event> {
        match command {
            Command::Calls(CallsCmd::Join {
                request,
                room,
                camera_on,
                mic_muted,
                ..
            }) => {
                self.media = LocalMediaVm {
                    audio_available: true,
                    mic_muted: *mic_muted,
                    camera_on: *camera_on,
                    screen_sharing: false,
                    screen_share_available: self.media.screen_share_available,
                };
                vec![
                    Event::Calls(CallsEvt::Joined {
                        request: *request,
                        room: room.clone(),
                    }),
                    self.local_media(room),
                ]
            }
            Command::Calls(CallsCmd::SetMicMuted { room, muted, .. }) => {
                self.media.mic_muted = *muted;
                vec![self.local_media(room)]
            }
            Command::Calls(CallsCmd::SetCameraOn { request, room, on }) => {
                if self.state.in_call() {
                    self.media.camera_on = *on;
                    vec![self.local_media(room)]
                } else if *on && !self.hardware.camera_opens {
                    vec![Event::Error {
                        area: Area::Calls,
                        request: Some(*request),
                        kind: ErrorKind::Other("camera unavailable".to_owned()),
                    }]
                } else {
                    vec![Event::Calls(CallsEvt::CameraPreview {
                        request: *request,
                        room: room.clone(),
                        on: *on,
                    })]
                }
            }
            Command::Calls(CallsCmd::ListAudioDevices { request }) => {
                vec![Event::Calls(CallsEvt::AudioDevices {
                    request: *request,
                    inputs: self.hardware.devices.inputs.clone(),
                    outputs: self.hardware.devices.outputs.clone(),
                    cameras: self.hardware.devices.cameras.clone(),
                    selected_input: None,
                    selected_output: None,
                    selected_camera: None,
                })]
            }
            Command::Calls(CallsCmd::SetAudioSettings { request, .. }) => {
                vec![Event::Calls(CallsEvt::AudioSettingsSet {
                    request: *request,
                })]
            }
            Command::Calls(CallsCmd::ListScreenSources { request }) => {
                vec![Event::Calls(CallsEvt::ScreenSources {
                    request: *request,
                    sources: fixtures::screen_sources(),
                })]
            }
            Command::Calls(CallsCmd::SetScreenShare { room, source, .. }) => {
                self.media.screen_sharing = source.is_some();
                vec![self.local_media(room)]
            }
            Command::Calls(CallsCmd::SetCameraDevice { request, .. }) => {
                vec![Event::Calls(CallsEvt::CameraDeviceSet {
                    request: *request,
                })]
            }
            Command::Calls(CallsCmd::Leave { request, room }) => {
                vec![Event::Calls(CallsEvt::Left {
                    request: Some(*request),
                    room: room.clone(),
                })]
            }
            _ => Vec::new(),
        }
    }

    fn local_media(&self, room: &lattice_core::api::RoomId) -> Event {
        Event::Calls(CallsEvt::LocalMedia {
            room: room.clone(),
            media: self.media.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// Runs `script` on the page of `fixture`.
    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn ongoing_shows_the_banner_and_its_count() {
        let out = dump("ongoing");
        assert!(out.contains("Call in progress, 2 participants"), "{out}");
        assert!(out.contains("Join voice"), "{out}");
        assert!(out.contains("Join video"), "{out}");
    }

    #[test]
    fn audio_shows_the_tiles_and_the_controls() {
        let out = dump("audio");
        for wanted in ["Mute microphone", "Turn camera on", "Leave call", "You"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn error_shows_the_join_failure() {
        let out = dump("error");
        assert!(out.contains("Couldn't join the call."), "{out}");
    }

    #[test]
    fn script_join_sends_the_join() {
        // The banner opens the lobby; the lobby's Join is the one that joins.
        let out = scripted("ongoing", "click \"Join voice\"\nclick \"Join\"\n");
        assert!(out.contains("cmd: Calls(Join"), "{out}");
    }

    #[test]
    fn grid_offers_the_spotlight_layout() {
        let out = dump("audio");
        assert!(out.contains("Spotlight"), "{out}");
        assert!(!out.contains("Grid"), "{out}");
    }

    #[test]
    fn spotlight_shows_the_focus_and_offers_the_grid() {
        let out = dump("spotlight");
        assert!(out.contains("Grid"), "{out}");
        // The first remote participant speaks: it is the focus, and the strip keeps the others.
        for wanted in ["alice", "bob", "You"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn clicking_the_layout_toggle_switches_to_the_spotlight() {
        let out = scripted("audio", "click \"Spotlight\"\n");
        assert!(out.contains("Grid"), "{out}");
    }

    #[test]
    fn pip_shows_the_card_of_the_call() {
        let out = dump("pip");
        for wanted in [
            "Design review",
            "Mute microphone",
            "Leave call",
            "Share screen",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        // Alone: the screen (its banner and tiles) is not in the card.
        assert!(!out.contains("Spotlight"), "{out}");
    }

    #[test]
    fn no_screen_source_hides_the_share_button() {
        let out = dump("no-screen");
        assert!(out.contains("Spotlight"), "{out}");
        assert!(!out.contains("Share screen"), "{out}");
    }

    #[test]
    fn sharing_shows_the_picker_and_the_stop_button() {
        let out = dump("sharing");
        for wanted in [
            "Screens",
            "Windows",
            "Built-in display",
            "Terminal \u{2014} lattice",
            "Stop sharing",
            "Cancel",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
        assert!(!out.contains("Share screen"), "{out}");
    }

    #[test]
    fn share_button_opens_the_picker_and_picking_shares() {
        let out = scripted(
            "audio",
            "click \"Share screen\"\nclick \"External display\"\n",
        );
        assert!(out.contains("cmd: Calls(ListScreenSources"), "{out}");
        assert!(out.contains("cmd: Calls(SetScreenShare"), "{out}");
        assert!(out.contains("Stop sharing"), "{out}");
    }

    #[test]
    fn cancel_closes_the_picker_without_sharing() {
        let out = scripted("audio", "click \"Share screen\"\nclick \"Cancel\"\n");
        // The transcript shows the tree after each message: the last one is after the cancel.
        let last = out
            .rsplit("msg: CloseScreenPicker")
            .next()
            .unwrap_or_default();
        assert!(!last.contains("Built-in display"), "{out}");
        assert!(last.contains("Share screen"), "{out}");
        assert!(!out.contains("SetScreenShare"), "{out}");
    }

    #[test]
    fn stop_sharing_sends_no_source() {
        let out = scripted("sharing", "click \"Stop sharing\"\n");
        assert!(out.contains("SetScreenShare { request: RequestId"), "{out}");
        assert!(out.contains("source: None"), "{out}");
    }
}
