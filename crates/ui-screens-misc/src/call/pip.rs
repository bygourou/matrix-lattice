//! The picture-in-picture card of a call the shell shows while another room is open (W8): the
//! picture of the focus of the call (see [`super::tiles::spotlight_focus`]), the room name, and the
//! microphone, camera, share and leave buttons. A click on the picture returns to the room of the
//! call; the controls do not. The share button starts the picker in the call view, so the card
//! opens the room for it (see `App::call_view_message`).

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, container, row};
use iced::{Border, Element, Length};

use super::tiles;
use super::view;
use super::{CallMessage, CallScreen};
use crate::theme;
use crate::widgets::button;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::tooltip::Position;

/// Width of the picture of the card, in px.
const WIDTH: f32 = 240.0;
/// Height of the picture of the card, in px (16:9).
const HEIGHT: f32 = 135.0;

/// The card of the call `state`, of the room named `room_name`.
pub fn pip<'a>(state: &'a CallScreen, room_name: &str) -> Element<'a, CallMessage> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    // A 1:1 call shows the other side; a group call its spotlight.
    let focus = state
        .legacy_peer_key()
        .or_else(|| tiles::spotlight_focus(state));
    let picture = container(tiles::plain_tile(state, focus.as_deref(), &tokens, true))
        .width(Length::Fixed(WIDTH))
        .height(Length::Fixed(HEIGHT));
    let card = button::labelled(
        button::content(picture, Some(CallMessage::ReturnToCall)),
        room_name,
    );

    let enabled = state.leaving.is_none();
    let [mic, camera] = view::media_buttons(
        &tokens,
        state.local.mic_muted,
        state.local.camera_on,
        enabled,
    );
    let name = text(room_name.to_owned())
        .size(tokens.font.size_body_sm)
        .color(colors.text_primary)
        .width(Length::Fill);

    let mut buttons: Vec<Element<'a, CallMessage>> = vec![mic, camera];
    if state.local.screen_share_available || state.local.screen_sharing {
        let (label, message) = view::share_action(state.local.screen_sharing);
        buttons.push(round_icon_button_labelled(
            Icon::Share,
            IconButtonSize::Medium,
            enabled.then_some(message),
            &label,
            Position::Top,
        ));
    }
    buttons.push(view::leave_button(&tokens, enabled));
    let controls = row(buttons)
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);

    let fill = colors.bg_subtle_primary;
    let outline = colors.border_interactive_secondary;
    let radius = tokens.radius.md;
    // The card is as wide as its picture: the name and the buttons stack under it.
    container(column![card, name, controls].spacing(tokens.space.x1))
        .padding(tokens.space.x1)
        .width(Length::Fixed(WIDTH + 2.0 * tokens.space.x1))
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: outline,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}
