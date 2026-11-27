//! The picture-in-picture card of a call the shell shows while another room is open (W8): the
//! picture of the focus of the call (see [`super::tiles::spotlight_focus`]), the room name, the
//! microphone and the leave. A click on the picture returns to the room of the call; the controls
//! do not.

use iced::alignment::Vertical;
use iced::widget::{column, container, row, text};
use iced::{Border, Element, Length};

use super::tiles;
use super::view;
use super::{CallMessage, CallScreen};
use crate::theme;
use crate::widgets::button;

/// Width of the picture of the card, in px.
const WIDTH: f32 = 240.0;
/// Height of the picture of the card, in px (16:9).
const HEIGHT: f32 = 135.0;

/// The card of the call `state`, of the room named `room_name`.
pub fn pip<'a>(state: &'a CallScreen, room_name: &str) -> Element<'a, CallMessage> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let focus = tiles::spotlight_focus(state);
    let picture = container(tiles::plain_tile(state, focus.as_deref(), &tokens, true))
        .width(Length::Fixed(WIDTH))
        .height(Length::Fixed(HEIGHT));
    let card = button::labelled(
        button::content(picture, Some(CallMessage::ReturnToCall)),
        room_name,
    );

    let enabled = state.leaving.is_none();
    let [mic, _camera] = view::media_buttons(
        &tokens,
        state.local.mic_muted,
        state.local.camera_on,
        enabled,
    );
    let name = text(room_name.to_owned())
        .size(tokens.font.size_body_sm)
        .color(colors.text_primary)
        .width(Length::Fill);
    let controls = row![name, mic, view::leave_button(&tokens, enabled)]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);

    let fill = colors.bg_subtle_primary;
    let outline = colors.border_interactive_secondary;
    let radius = tokens.radius.md;
    // The card is as wide as its picture: the name row would otherwise take the whole corner.
    container(column![card, controls].spacing(tokens.space.x1))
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
