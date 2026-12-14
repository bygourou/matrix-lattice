//! The call view: the banner of a call this device is not in, the in-call view (tiles and control
//! bar) of a call it is in, and the error. Colours, spacing and sizes come from the active tokens,
//! read once per frame.

use std::sync::Arc;

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{Space, column, container, responsive, row};
use iced::{Border, Color, Element, Length};
use lattice_core::api::calls::{CallIntent, ScreenSourceInfo, ScreenSourceKind};

use super::legacy;
use super::lobby;
use super::tiles;
use super::{CallLayout, CallMessage, CallScreen};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::error_text::error_text;
use crate::widgets::icon::{self, Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::tooltip::{Position, tooltip};

/// Renders the screen.
pub fn view(state: &CallScreen) -> Element<'_, CallMessage> {
    let tokens: Arc<Tokens> = theme::active();
    let content: Element<'_, CallMessage> =
        if let Some(call) = state.legacy().filter(|_| state.legacy_live()) {
            legacy::view(state, call, &tokens)
        } else if state.in_call() {
            in_call(state, &tokens)
        } else if let Some(lobby) = state.lobby.as_ref() {
            lobby::view(state, lobby, &tokens)
        } else if state.livekit_focus() && (state.has_call() || state.joining.is_some()) {
            banner(state, &tokens)
        } else {
            Space::new().height(Length::Fixed(0.0)).into()
        };
    match &state.error {
        Some(error) => column![error_row(error), content]
            .spacing(tokens.space.x2)
            .into(),
        None => content,
    }
}

/// The error as text, with a button to dismiss it.
fn error_row<'a>(error: &str) -> Element<'a, CallMessage> {
    row![
        error_text(error.to_owned()),
        button::tertiary(&t!("w8-call-dismiss"), Some(CallMessage::DismissError)),
    ]
    .spacing(theme::active().space.x2)
    .into()
}

/// The slim banner of a call this device is not in: how many are in it, and the Join buttons.
fn banner<'a>(state: &CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let count = state.call.as_ref().map_or(0, |call| call.members.len());
    let enabled = state.joining.is_none();
    let ongoing = text(t!("w8-call-ongoing", count = count))
        .size(tokens.font.size_body_md)
        .color(colors.text_primary);
    let join_voice = button::secondary(
        &t!("w8-call-join-voice"),
        enabled.then_some(CallMessage::OpenLobby(CallIntent::Audio)),
    );
    let join_video = button::primary(
        &t!("w8-call-join-video"),
        enabled.then_some(CallMessage::OpenLobby(CallIntent::Video)),
    );
    let fill = colors.bg_subtle_secondary;
    container(
        row![
            ongoing,
            Space::new().width(Length::Fill),
            join_voice,
            join_video,
        ]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center),
    )
    .padding(tokens.space.x3)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(fill.into()),
        ..container::Style::default()
    })
    .into()
}

/// Size of the lock of the encryption label, in px.
const ENCRYPTION_ICON_SIZE: f32 = 16.0;

/// The encryption of the call's room: a lock and "End-to-end encrypted", or an open lock and
/// "Not encrypted".
pub(super) fn encryption_label<'a>(encrypted: bool, tokens: &Tokens) -> Element<'a, CallMessage> {
    let (lock, label) = if encrypted {
        (Icon::Lock, t!("w8-call-encrypted"))
    } else {
        (Icon::LockOff, t!("w8-call-not-encrypted"))
    };
    row![
        icon::icon::<CallMessage>(lock, ENCRYPTION_ICON_SIZE, tokens.colors.icon_secondary),
        text(label)
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
    ]
    .spacing(tokens.space.x1)
    .align_y(Vertical::Center)
    .into()
}

/// The in-call view: the encryption of the room, the tiles above the control bar.
fn in_call<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let canvas = tokens.colors.bg_canvas_default;
    let mut children = vec![
        encryption_label(state.encrypted, tokens),
        stage(state, tokens),
    ];
    if let Some(sources) = state.screen_sources.as_deref() {
        children.push(share_picker(sources, tokens));
    }
    children.push(controls(state));
    container(
        column(children)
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

/// The stage of the in-call view: the grid of the tiles, or the spotlight, by the layout.
fn stage<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    match state.layout {
        CallLayout::Grid => tiles::grid(state, tokens),
        CallLayout::Spotlight => tiles::spotlight(state, tokens),
    }
}

/// The share picker above the control bar, centred: a column of the screens and windows to share,
/// under the headings "Screens" and "Windows", and Cancel. With nothing to share it says so.
fn share_picker<'a>(sources: &[ScreenSourceInfo], tokens: &Tokens) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let heading = |label: String| {
        text(label)
            .size(tokens.font.size_body_md)
            .color(colors.text_secondary)
    };
    let mut items: Vec<Element<'a, CallMessage>> = Vec::new();
    if sources.is_empty() {
        items.push(
            text(t!("w8-call-share-none"))
                .size(tokens.font.size_body_md)
                .color(colors.text_primary)
                .into(),
        );
    }
    let groups = [
        (ScreenSourceKind::Monitor, t!("w8-call-share-screens")),
        (ScreenSourceKind::Window, t!("w8-call-share-windows")),
    ];
    for (kind, label) in groups {
        let group: Vec<&ScreenSourceInfo> = sources
            .iter()
            .filter(|source| source.kind == kind)
            .collect();
        if group.is_empty() {
            continue;
        }
        items.push(heading(label).into());
        for source in group {
            items.push(
                button::secondary(
                    &source.name,
                    Some(CallMessage::ShareScreen(source.id.clone())),
                )
                .into(),
            );
        }
    }
    items.push(
        button::tertiary(
            &t!("w8-call-lobby-cancel"),
            Some(CallMessage::CloseScreenPicker),
        )
        .into(),
    );
    let fill = colors.bg_subtle_secondary;
    let radius = tokens.radius.full;
    container(
        column(items)
            .spacing(tokens.space.x2)
            .padding(tokens.space.x3),
    )
    .center_x(Length::Fill)
    .style(move |_| container::Style {
        background: Some(fill.into()),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// Below this width, in px, the control bar takes two rows: the Leave button goes under the other
/// controls, centred, so it stays in view.
const CONTROLS_ONE_ROW_MIN: f32 = 720.0;

/// The control bar, centred: microphone, camera, share screen, the layout toggle and leave. The
/// buttons are disabled while a join or a leave waits for its answer. Below
/// [`CONTROLS_ONE_ROW_MIN`] the leave button moves to a second row, so it is never clipped.
fn controls<'a>(state: &CallScreen) -> Element<'a, CallMessage> {
    let busy = state.joining.is_some() || state.leaving.is_some();
    let enabled = !busy;
    let mic_muted = state.local.mic_muted;
    let camera_on = state.local.camera_on;

    // No share without a screen source to share (the core reports it); a share in progress keeps
    // its button to stop it.
    let share = (state.local.screen_share_available || state.local.screen_sharing)
        .then(|| share_action(state.local.screen_sharing));

    // The button names the layout it switches to, as the microphone button names its action.
    let (layout_label, layout) = match state.layout {
        CallLayout::Grid => (t!("w8-call-layout-spotlight"), CallLayout::Spotlight),
        CallLayout::Spotlight => (t!("w8-call-layout-grid"), CallLayout::Grid),
    };

    // The buttons are built from the width they are given, so the view is built in [`responsive`].
    responsive(move |size| {
        let tokens = theme::active();
        let act = |message: CallMessage| enabled.then_some(message);

        let [mic, camera] = media_buttons(&tokens, mic_muted, camera_on, enabled);
        let mut items: Vec<Element<'a, CallMessage>> = vec![mic, camera];
        if let Some((label, message)) = &share {
            items.push(button::secondary(label, act(message.clone())).into());
        }
        items.push(button::secondary(&layout_label, act(CallMessage::SetLayout(layout))).into());
        let leave = leave_button(&tokens, enabled);
        let spacing = tokens.space.x3;

        let bar: Element<'a, CallMessage> = if size.width >= CONTROLS_ONE_ROW_MIN {
            items.push(leave);
            row(items).spacing(spacing).align_y(Vertical::Center).into()
        } else {
            column![row(items).spacing(spacing).align_y(Vertical::Center), leave,]
                .spacing(spacing)
                .align_x(Horizontal::Center)
                .into()
        };
        container(bar)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .into()
    })
    .height(Length::Shrink)
    .into()
}

/// The leave button: a red round button that names the leave, with a tooltip. `enabled` is false
/// while it must not act. The in-call bar and the picture-in-picture card both use it.
pub(super) fn leave_button<'a>(tokens: &Tokens, enabled: bool) -> Element<'a, CallMessage> {
    let leave_label = t!("w8-call-leave");
    let glyph = icon::icon(Icon::Close, 20.0, tokens.colors.icon_on_solid_primary);
    let message = enabled.then_some(CallMessage::Leave);
    tooltip(
        button::labelled(
            button::sized_content(Kind::DestructivePrimary, glyph, message, Size::Medium),
            &leave_label,
        ),
        &leave_label,
        Position::Top,
    )
}

/// The share button's label and action: it starts the picker, or stops the share while this device
/// shares.
pub(super) fn share_action(sharing: bool) -> (String, CallMessage) {
    if sharing {
        (t!("w8-call-stop-share"), CallMessage::StopScreenShare)
    } else {
        (t!("w8-call-share-screen"), CallMessage::OpenScreenPicker)
    }
}

/// The microphone and camera buttons, in that order: each names the action it does, and is marked
/// by a background while switched off. `enabled` is false while the buttons must not act; the
/// lobby and the in-call bar both use them.
pub(super) fn media_buttons<'a>(
    tokens: &Tokens,
    mic_muted: bool,
    camera_on: bool,
    enabled: bool,
) -> [Element<'a, CallMessage>; 2] {
    let act = |message: CallMessage| enabled.then_some(message);

    let mic_label = if mic_muted {
        t!("w8-call-unmute")
    } else {
        t!("w8-call-mute")
    };
    let mic = round_icon_button_labelled(
        Icon::MicOn,
        IconButtonSize::Medium,
        act(CallMessage::ToggleMic),
        &mic_label,
        Position::Top,
    );
    let camera_label = if camera_on {
        t!("w8-call-camera-off")
    } else {
        t!("w8-call-camera-on")
    };
    let camera = round_icon_button_labelled(
        Icon::VideoCall,
        IconButtonSize::Medium,
        act(CallMessage::ToggleCamera),
        &camera_label,
        Position::Top,
    );

    let off = tokens.colors.bg_critical_subtle;
    let radius = tokens.radius.full;
    [
        switched(mic, !mic_muted, off, radius),
        switched(camera, camera_on, off, radius),
    ]
}

/// `element` on a rounded background when `on` is false (a switched-off control), else as is.
fn switched<'a>(
    element: Element<'a, CallMessage>,
    on: bool,
    off: Color,
    radius: f32,
) -> Element<'a, CallMessage> {
    if on {
        return element;
    }
    container(element)
        .style(move |_| container::Style {
            background: Some(off.into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}
