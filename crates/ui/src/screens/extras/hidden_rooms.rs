//! The Hidden rooms settings page (W10.3c): the rooms the user hid, each with an Unhide button.
//! Shown only while the HideRoom feature is on. A plain column in a scrollable (the list is
//! short). Colours and sizes come from the active tokens.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Alignment, Element, Length};
use lattice_core::api::extras::HiddenRoom;

use super::{Message, State, streamer};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::scroll;

/// Renders the page: the intro, the failure line, then one row per hidden room, or the empty
/// line when there is none.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-hidden-rooms-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if state.hidden_error {
        lines.push(
            text(t!("w10-hidden-rooms-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    if state.hidden_rooms.is_empty() {
        let empty = if state.hidden_loaded() {
            t!("w10-hidden-rooms-empty")
        } else {
            t!("w10-features-loading")
        };
        lines.push(
            text(empty)
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    } else {
        lines.extend(
            state
                .hidden_rooms
                .iter()
                .map(|hidden| room_row(tokens, hidden)),
        );
    }
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One hidden room: its name, its room ID below in small text, and the Unhide button.
fn room_row<'a>(tokens: &Tokens, hidden: &HiddenRoom) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let details = column![
        text(streamer::name(&hidden.name).into_owned())
            .size(tokens.font.size_body_md)
            .color(colours.text_primary)
            .width(Length::Fill),
        text(hidden.room.to_string())
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);
    // The spoken label names the room, the visible one says only Unhide.
    let accessible = t!(
        "w10-unhide-room-named",
        room = streamer::name(&hidden.name).into_owned()
    );
    let unhide = button::labelled(
        button::secondary(
            &t!("w10-unhide-room"),
            Some(Message::UnhideRoom(hidden.room.clone())),
        ),
        &accessible,
    );
    row![details, unhide]
        .spacing(tokens.space.x4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}
