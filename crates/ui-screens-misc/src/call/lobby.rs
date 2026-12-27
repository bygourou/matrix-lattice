//! The call lobby (8.4b): opened by the banner or the header buttons instead of a join. It shows this
//! device's camera preview, the microphone and camera toggles, the microphone, speaker and camera
//! choice, and Join and Cancel. The microphone and camera toggles are local until Join, which takes
//! them. The device choices are applied at once: the core stores them for this and later calls.

use std::fmt;

use crate::theme::fonts::text;
use core_api::calls::{AudioDeviceVm, AudioSettings, CallIntent, CallsCmd};
use core_api::{Command, RequestId};
use iced::alignment::Vertical;
use iced::widget::image::Handle;
use iced::widget::{Space, column, container, image, responsive, row};
use iced::{ContentFit, Element, Length};

use super::tiles::local_frame;
use super::view::{encryption_label, media_buttons};
use super::{CallMessage, CallScreen};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::{button, dropdown, scroll};

/// Height of the camera preview, in px: its most.
pub(super) const PREVIEW_HEIGHT: f32 = 240.0;

/// The shortest camera preview, in px. Below the height that leaves it this much, the lobby
/// scrolls rather than shrink the preview further.
pub(super) const PREVIEW_MIN_HEIGHT: f32 = 96.0;

/// Height of the lobby's parts other than the preview, in px: the padding, the title, the toggles,
/// the devices and the actions, with their gaps. Measured at the default tokens (the app's lobby
/// in the 1280x800 gallery render).
pub(super) const LOBBY_CHROME: f32 = 240.0;

/// The camera preview's height in a lobby `available` px tall: what the other parts leave, within
/// [`PREVIEW_MIN_HEIGHT`] and [`PREVIEW_HEIGHT`]. The controls keep their place before the preview
/// gives up its height.
pub(super) fn preview_height(available: f32) -> f32 {
    (available - LOBBY_CHROME).clamp(PREVIEW_MIN_HEIGHT, PREVIEW_HEIGHT)
}

/// The lobby of a call this device is not in: the media it joins with, and the devices of the
/// audio settings.
#[derive(Debug)]
pub(super) struct Lobby {
    /// The media the call starts with, as the banner button asked for it.
    pub(super) intent: CallIntent,
    /// Whether the microphone is published muted.
    pub(super) mic_muted: bool,
    /// Whether the camera is on: the preview runs, and the join publishes it.
    pub(super) camera_on: bool,
    /// The camera command waiting for its answer.
    pub(super) preview: Option<RequestId>,
    /// The microphones, once listed.
    pub(super) inputs: Vec<AudioDeviceVm>,
    /// The speakers, once listed.
    pub(super) outputs: Vec<AudioDeviceVm>,
    /// The microphone chosen, by ID; `None` is the system default.
    pub(super) input: Option<String>,
    /// The speaker chosen, by ID; `None` is the system default.
    pub(super) output: Option<String>,
    /// The cameras, once listed.
    pub(super) cameras: Vec<AudioDeviceVm>,
    /// The camera chosen, by ID; `None` is the system default.
    pub(super) camera: Option<String>,
    /// The device listing waiting for its answer.
    pub(super) devices_request: Option<RequestId>,
    /// The camera choice waiting for its answer.
    pub(super) camera_device: Option<RequestId>,
    /// The audio settings waiting for their answer.
    pub(super) settings_request: Option<RequestId>,
}

/// Which device a choice sets.
#[derive(Debug, Clone, Copy)]
pub(super) enum Device {
    Input,
    Output,
    Camera,
}

impl Device {
    /// The message of a choice of this device, with the device ID (`""` is the default).
    fn choose(self, id: String) -> CallMessage {
        match self {
            Device::Input => CallMessage::SelectInput(id),
            Device::Output => CallMessage::SelectOutput(id),
            Device::Camera => CallMessage::SelectCamera(id),
        }
    }
}

/// The device lists of an `AudioDevices` answer.
pub(super) struct Devices<'a> {
    pub(super) inputs: &'a [AudioDeviceVm],
    pub(super) outputs: &'a [AudioDeviceVm],
    pub(super) cameras: &'a [AudioDeviceVm],
}

/// The devices chosen earlier, from an `AudioDevices` answer (`None`: the default).
pub(super) struct Chosen<'a> {
    pub(super) input: &'a Option<String>,
    pub(super) output: &'a Option<String>,
    pub(super) camera: &'a Option<String>,
}

impl CallScreen {
    /// Whether the lobby of the call is open.
    pub fn in_lobby(&self) -> bool {
        self.lobby.is_some()
    }

    /// Whether the frames of the video channel are wanted: a call runs, or the lobby shows the
    /// camera preview.
    pub fn wants_frames(&self) -> bool {
        self.in_call() || self.lobby.as_ref().is_some_and(|lobby| lobby.camera_on)
    }

    /// Opens the lobby for `intent`, unless a call is held or a lobby is open. The microphone starts
    /// unmuted, the camera on for a video call (its preview starts at once). The devices are listed.
    pub(super) fn open_lobby(&mut self, intent: CallIntent) {
        if self.holds_call() || self.lobby.is_some() {
            return;
        }
        let devices_request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::ListAudioDevices {
            request: devices_request,
        }));
        // Behind the app lock the camera does not start (see `CallScreen::set_covered`).
        let camera_on = matches!(intent, CallIntent::Video) && !self.covered;
        let preview = camera_on.then(|| self.preview_request(true));
        self.lobby = Some(Lobby {
            intent,
            mic_muted: false,
            camera_on,
            preview,
            inputs: Vec::new(),
            outputs: Vec::new(),
            input: None,
            output: None,
            cameras: Vec::new(),
            camera: None,
            devices_request: Some(devices_request),
            camera_device: None,
            settings_request: None,
        });
        self.error = None;
    }

    /// Closes the lobby without joining. A camera on in it is turned off, which stops its preview.
    pub(super) fn cancel_lobby(&mut self) {
        if let Some(lobby) = self.close_lobby()
            && lobby.camera_on
        {
            let _ = self.preview_request(false);
        }
    }

    /// Takes the lobby away, and the frames it showed with it: the preview is over.
    pub(super) fn close_lobby(&mut self) -> Option<Lobby> {
        let lobby = self.lobby.take()?;
        self.video.clear();
        self.frames.clear();
        Some(lobby)
    }

    /// The lobby's microphone is flipped: nothing is sent, the join takes it.
    pub(super) fn toggle_lobby_mic(&mut self) {
        if let Some(lobby) = self.lobby.as_mut() {
            lobby.mic_muted = !lobby.mic_muted;
        }
    }

    /// The lobby's camera is flipped: its preview starts or stops.
    pub(super) fn toggle_lobby_camera(&mut self) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        lobby.camera_on = !lobby.camera_on;
        let on = lobby.camera_on;
        let request = self.preview_request(on);
        if let Some(lobby) = self.lobby.as_mut() {
            lobby.preview = Some(request);
        }
    }

    /// Chooses the microphone, the speaker or the camera of the lobby (`""` is the system default).
    /// The microphone and the speaker send both current choices as the audio settings; the camera
    /// is sent on its own.
    pub(super) fn select_device(&mut self, device: Device, id: String) {
        let chosen = (!id.is_empty()).then_some(id);
        match device {
            Device::Input => self.choose_audio(|lobby| lobby.input = chosen),
            Device::Output => self.choose_audio(|lobby| lobby.output = chosen),
            Device::Camera => self.select_camera(chosen),
        }
    }

    /// Applies a microphone or speaker choice to the lobby, and sends both current choices as the
    /// audio settings. The answer is awaited as `settings_request`.
    fn choose_audio(&mut self, choose: impl FnOnce(&mut Lobby)) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        choose(lobby);
        let settings = AudioSettings {
            input: lobby.input.clone(),
            output: lobby.output.clone(),
        };
        let request = RequestId::next();
        lobby.settings_request = Some(request);
        self.outbox.push(Command::Calls(CallsCmd::SetAudioSettings {
            request,
            settings,
        }));
    }

    /// Chooses the camera of the lobby (`None` is the default camera). The core restarts a running
    /// preview on it.
    fn select_camera(&mut self, chosen: Option<String>) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        let device = chosen.clone();
        lobby.camera = chosen;
        let request = RequestId::next();
        lobby.camera_device = Some(request);
        self.outbox.push(Command::Calls(CallsCmd::SetCameraDevice {
            request,
            device,
        }));
    }

    /// The answer to the audio settings of the lobby: they are stored, the choice is done.
    pub(super) fn audio_settings_set(&mut self, request: RequestId) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.settings_request == Some(request) {
            lobby.settings_request = None;
        }
    }

    /// Whether the lobby of this screen wants the camera preview: it is open and its camera is on.
    /// A preview turned on otherwise is stray. Any request counts: the core has one preview, and an
    /// older answer arriving while a newer "on" is pending must not turn the camera off.
    pub fn lobby_wants_camera(&self) -> bool {
        self.lobby.as_ref().is_some_and(|lobby| lobby.camera_on)
    }

    /// Opens the lobby again after its join failed, with the media it had. A camera on in it is
    /// turned on again, as its preview was stopped by the join.
    pub(super) fn restore_lobby(&mut self, mut lobby: Lobby) {
        lobby.preview = lobby.camera_on.then(|| self.preview_request(true));
        self.lobby = Some(lobby);
    }

    /// The answer listing the devices: it fills the lists of the lobby waiting for it.
    pub(super) fn audio_devices(
        &mut self,
        request: RequestId,
        devices: Devices<'_>,
        chosen: Chosen<'_>,
    ) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.devices_request != Some(request) {
            return;
        }
        lobby.devices_request = None;
        lobby.inputs = devices.inputs.to_vec();
        lobby.outputs = devices.outputs.to_vec();
        lobby.cameras = devices.cameras.to_vec();
        // The dropdowns open on the choice made earlier, not on "Default".
        lobby.input = chosen.input.clone();
        lobby.output = chosen.output.clone();
        lobby.camera = chosen.camera.clone();
    }

    /// The answer to a camera choice of the lobby: the device is stored, the choice is done.
    pub(super) fn camera_device_set(&mut self, request: RequestId) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.camera_device == Some(request) {
            lobby.camera_device = None;
        }
    }

    /// The answer to the lobby's current camera command. Its camera is on or off as the command
    /// said; a camera that could not start is reported by its error instead.
    pub(super) fn camera_preview(&mut self, request: RequestId) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.preview == Some(request) {
            lobby.preview = None;
        }
    }

    /// The error answering the lobby's requests, if it is one. The devices stay empty; a camera
    /// that failed is off and reported; a device choice that failed is reported. Other requests are
    /// not the lobby's, and nothing is done for them.
    pub(super) fn lobby_error(&mut self, request: RequestId) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.devices_request == Some(request) {
            lobby.devices_request = None;
        } else if lobby.settings_request == Some(request) {
            lobby.settings_request = None;
            self.error = Some(t!("w8-call-lobby-device-failed"));
        } else if lobby.preview == Some(request) || lobby.camera_device == Some(request) {
            // A camera choice whose restart failed leaves the camera off, as a failed preview does.
            lobby.preview = None;
            lobby.camera_device = None;
            lobby.camera_on = false;
            self.error = Some(t!("w8-call-camera-unavailable"));
        }
    }

    /// Queues the camera command of this device's room: the preview starts or stops. Returns its
    /// request.
    fn preview_request(&mut self, on: bool) -> RequestId {
        let request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::SetCameraOn {
            request,
            room: self.room.clone(),
            on,
        }));
        request
    }
}

/// One entry of a device dropdown: the device ID it chooses (`""` for the system default) and its
/// label. Two entries are the same when their IDs are.
#[derive(Debug, Clone)]
struct Choice {
    id: String,
    label: String,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// The entries of a device dropdown: the system default, then each device.
fn choices(devices: &[AudioDeviceVm]) -> Vec<Choice> {
    std::iter::once(Choice {
        id: String::new(),
        label: t!("w8-call-default-device"),
    })
    .chain(devices.iter().map(|device| Choice {
        id: device.id.clone(),
        label: device.name.clone(),
    }))
    .collect()
}

/// Renders the lobby: the title, the camera preview, the toggles, the device choices, and Join and
/// Cancel.
pub(super) fn view<'a>(
    state: &'a CallScreen,
    lobby: &'a Lobby,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    // The lobby takes the height the call pane gives it, which the preview gives way to.
    let tokens = tokens.clone();
    responsive(move |size| body(state, lobby, &tokens, size.height)).into()
}

/// The lobby in `available` px of height (see [`preview_height`]).
fn body<'a>(
    state: &'a CallScreen,
    lobby: &'a Lobby,
    tokens: &Tokens,
    available: f32,
) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let title = text(t!("w8-call-lobby-title"))
        .size(tokens.font.size_heading_sm)
        .color(colors.text_primary);
    let encryption = encryption_label(state.encrypted, tokens);

    let [mic, camera] = media_buttons(tokens, lobby.mic_muted, lobby.camera_on, true);
    let toggles = container(
        row![mic, camera]
            .spacing(tokens.space.x3)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .center_x(Length::Fill);

    let devices = row![
        device_field(
            t!("w8-call-microphone"),
            &lobby.inputs,
            lobby.input.as_deref(),
            Device::Input,
            t!("w8-call-no-microphone"),
            tokens,
        ),
        device_field(
            t!("w8-call-speaker"),
            &lobby.outputs,
            lobby.output.as_deref(),
            Device::Output,
            t!("w8-call-no-speaker"),
            tokens,
        ),
        device_field(
            t!("w8-call-lobby-camera"),
            &lobby.cameras,
            lobby.camera.as_deref(),
            Device::Camera,
            t!("w8-call-no-camera"),
            tokens,
        ),
    ]
    .spacing(tokens.space.x3);

    let cancel = button::tertiary(&t!("w8-call-lobby-cancel"), Some(CallMessage::CancelLobby));
    let join = button::primary(
        &t!("w8-call-lobby-join"),
        Some(CallMessage::Join(lobby.intent.clone())),
    );
    let actions = row![Space::new().width(Length::Fill), cancel, join]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);

    // The lobby scrolls only when the controls do not fit even with the shortest preview.
    let canvas = colors.bg_canvas_default;
    let content = column![
        column![title, encryption].spacing(tokens.space.x1),
        preview(state, lobby, tokens, preview_height(available)),
        toggles,
        devices,
        actions
    ]
    .spacing(tokens.space.x3)
    .width(Length::Fill);
    container(
        scroll::vertical(
            container(content)
                .padding(tokens.space.x4)
                .width(Length::Fill),
        )
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(canvas.into()),
        ..container::Style::default()
    })
    .into()
}

/// The camera preview: this device's frame while the camera is on and a frame is there, else a
/// placeholder that says the camera is off.
fn preview<'a>(
    state: &'a CallScreen,
    lobby: &Lobby,
    tokens: &Tokens,
    height: f32,
) -> Element<'a, CallMessage> {
    let frame: Option<&'a Handle> = if lobby.camera_on {
        local_frame(state)
    } else {
        None
    };
    let body: Element<'a, CallMessage> = match frame {
        // Contain keeps the frame inside the preview box (see the tiles).
        Some(handle) => image(handle.clone())
            .content_fit(ContentFit::Contain)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        None => container(
            text(if lobby.camera_on {
                t!("w8-call-lobby-camera-starting")
            } else {
                t!("w8-call-camera-is-off")
            })
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_secondary),
        )
        .center(Length::Fill)
        .into(),
    };
    let fill = tokens.colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    container(body)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .clip(true)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// A device choice: its heading, and the dropdown of the devices. The default is shown while the
/// stored choice is not listed. With no device of the kind, `none` says so instead of a dropdown.
fn device_field<'a>(
    heading: String,
    devices: &[AudioDeviceVm],
    chosen: Option<&str>,
    device: Device,
    none: String,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let field: Element<'a, CallMessage> = if devices.is_empty() {
        text(none)
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_secondary)
            .into()
    } else {
        let options = choices(devices);
        let selected = options
            .iter()
            .find(|choice| choice.id == chosen.unwrap_or(""))
            .cloned();
        dropdown::dropdown(
            options,
            selected,
            &t!("w8-call-default-device"),
            move |choice: Choice| device.choose(choice.id),
        )
    };
    column![
        text(heading)
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
        field,
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill)
    .into()
}
