//! Room settings tab "Advanced" (6.11a): the internal room ID, with a button that copies it.
//!
//! The room version is not shown: the contract has no field for it.

use iced::widget::{column, row, text};
use iced::{Element, Length};
use lattice_core::api::RoomId;

use super::{heading, line};
use crate::t;
use crate::theme;
use crate::widgets::button;

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copy this text (the room ID) to the clipboard. Handled by the screen.
    Copy(String),
}

/// The message of the copy button of `room`.
fn copy_message(room: &RoomId) -> Message {
    Message::Copy(room.as_str().to_owned())
}

/// Renders the tab for `room`.
pub fn view(room: &RoomId) -> Element<'_, Message> {
    let tokens = theme::active();
    let id = room.as_str().to_owned();
    column![
        heading(&tokens, t!("w6-room-settings-advanced-title")),
        line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w6-room-settings-room-id"),
        ),
        row![
            text(id)
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::secondary(&t!("w6-room-settings-copy"), Some(copy_message(room))),
        ]
        .spacing(tokens.space.x2),
    ]
    .spacing(tokens.space.x3)
    .into()
}

#[cfg(test)]
mod tests {
    use super::super::{Intent, Message as ScreenMessage, State};
    use super::*;

    #[test]
    fn copy_sends_the_room_id_as_an_intent() {
        let room = RoomId::from("!room:lattice.test");
        let mut state = State::default();
        state.open(room.clone(), None, false);

        let _ = state.update(ScreenMessage::Advanced(copy_message(&room)));

        assert_eq!(
            state.take_intents(),
            [Intent::Copy("!room:lattice.test".to_owned())]
        );
    }
}
