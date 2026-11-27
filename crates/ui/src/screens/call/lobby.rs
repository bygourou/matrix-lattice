//! The call lobby (8.4b): opened by the banner or the header buttons instead of a join. It shows this
//! device's camera preview, the microphone and camera toggles, the microphone and speaker choice,
//! and Join and Cancel. Its media choices are local until Join, which takes them.

use std::fmt;

use iced::alignment::Vertical;
use iced::widget::image::Handle;
use iced::widget::{Space, column, container, image, row, text};
use iced::{ContentFit, Element, Length};
use lattice_core::api::calls::{AudioDeviceVm, AudioSettings, CallIntent, CallsCmd};
use lattice_core::api::{Command, RequestId};

use super::tiles::local_frame;
use super::view::media_buttons;
use super::{CallMessage, CallScreen};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::{button, dropdown};

/// Height of the camera preview, in px.
const PREVIEW_HEIGHT: f32 = 240.0;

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
    /// The device listing waiting for its answer.
    pub(super) devices_request: Option<RequestId>,
}

/// Which device a choice sets.
#[derive(Debug, Clone, Copy)]
pub(super) enum Device {
    Input,
    Output,
}

impl Device {
    /// The message of a choice of this device, with the device ID (`""` is the default).
    fn choose(self, id: String) -> CallMessage {
        match self {
            Device::Input => CallMessage::SelectInput(id),
            Device::Output => CallMessage::SelectOutput(id),
        }
    }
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
        let camera_on = matches!(intent, CallIntent::Video);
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
            devices_request: Some(devices_request),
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

    /// Chooses the microphone or the speaker of the lobby (`""` is the system default), and sends
    /// both current choices as the audio settings.
    pub(super) fn select_device(&mut self, device: Device, id: String) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        let chosen = (!id.is_empty()).then_some(id);
        match device {
            Device::Input => lobby.input = chosen,
            Device::Output => lobby.output = chosen,
        }
        let settings = AudioSettings {
            input: lobby.input.clone(),
            output: lobby.output.clone(),
        };
        let request = RequestId::next();
        self.outbox.push(Command::Calls(CallsCmd::SetAudioSettings {
            request,
            settings,
        }));
    }

    /// The answer listing the devices: it fills the lists of the lobby waiting for it.
    pub(super) fn audio_devices(
        &mut self,
        request: RequestId,
        inputs: &[AudioDeviceVm],
        outputs: &[AudioDeviceVm],
    ) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.devices_request != Some(request) {
            return;
        }
        lobby.devices_request = None;
        lobby.inputs = inputs.to_vec();
        lobby.outputs = outputs.to_vec();
    }

    /// The answer to the lobby's camera command. A camera that could not turn on is off, and says so.
    pub(super) fn camera_preview(&mut self, request: RequestId, on: bool) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.preview != Some(request) {
            return;
        }
        lobby.preview = None;
        if !on && lobby.camera_on {
            lobby.camera_on = false;
            self.error = Some(t!("w8-call-camera-unavailable"));
        }
    }

    /// The error answering the lobby's requests, if it is one. The devices stay empty; a camera
    /// that failed is off and reported. Returns nothing: other requests are not the lobby's.
    pub(super) fn lobby_error(&mut self, request: RequestId) {
        let Some(lobby) = self.lobby.as_mut() else {
            return;
        };
        if lobby.devices_request == Some(request) {
            lobby.devices_request = None;
        } else if lobby.preview == Some(request) {
            lobby.preview = None;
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
    let colors = &tokens.colors;
    let title = text(t!("w8-call-lobby-title"))
        .size(tokens.font.size_heading_sm)
        .color(colors.text_primary);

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
            tokens,
        ),
        device_field(
            t!("w8-call-speaker"),
            &lobby.outputs,
            lobby.output.as_deref(),
            Device::Output,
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

    let canvas = colors.bg_canvas_default;
    container(
        column![
            title,
            preview(state, lobby, tokens),
            toggles,
            devices,
            actions
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .padding(tokens.space.x4)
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
fn preview<'a>(state: &'a CallScreen, lobby: &Lobby, tokens: &Tokens) -> Element<'a, CallMessage> {
    let frame: Option<&'a Handle> = if lobby.camera_on {
        local_frame(state)
    } else {
        None
    };
    let body: Element<'a, CallMessage> = match frame {
        Some(handle) => image(handle.clone())
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        None => container(
            text(t!("w8-call-camera-is-off"))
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
        .height(Length::Fixed(PREVIEW_HEIGHT))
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
/// stored choice is not listed.
fn device_field<'a>(
    heading: String,
    devices: &[AudioDeviceVm],
    chosen: Option<&str>,
    device: Device,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let options = choices(devices);
    let selected = options
        .iter()
        .find(|choice| choice.id == chosen.unwrap_or(""))
        .cloned();
    let field = dropdown::dropdown(
        options,
        selected,
        &t!("w8-call-default-device"),
        move |choice: Choice| device.choose(choice.id),
    );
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
