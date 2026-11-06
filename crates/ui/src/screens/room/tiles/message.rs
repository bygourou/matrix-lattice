//! Placeholder of a message tile: the sender and the body as text. The full message tile
//! (rich text, media, reply, edit) is task 6.4b1.

use iced::Element;
use iced::widget::{column, row, text};
use lattice_core::api::timeline::{EventItem, MessageKind, TimelineContent};

use super::{decorations, state};
use crate::app;
use crate::t;
use crate::theme::Tokens;

/// The sender above the body of a message or sticker.
pub fn view<'a>(event: &EventItem, tokens: &Tokens) -> Element<'a, app::Message> {
    let colours = &tokens.colors;
    let body_line = row![
        text(body(event))
            .size(tokens.font.size_body_md)
            .color(colours.text_primary),
    ]
    .push(decorations::inline(event, tokens));
    column![
        text(state::name(event, &event.sender))
            .size(tokens.font.size_body_xs)
            .color(colours.text_secondary),
    ]
    .push(decorations::above(event, tokens))
    .push(body_line)
    .push(decorations::below(event, tokens))
    .into()
}

/// The text shown for a message: its body, or a label for media.
pub fn body(event: &EventItem) -> String {
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Image(_) => t!("w6-tile-image"),
            MessageKind::File(_) | MessageKind::Audio(_) | MessageKind::Video(_) => {
                t!("w6-tile-file")
            }
            _ => message.body.clone(),
        },
        TimelineContent::Sticker { body, .. } => body.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::{
        MessageContent, MessageKind, TimelineContent, TimelineItemKind,
    };

    use super::super::testing::item;
    use super::*;

    #[test]
    fn body_of_a_text_message_is_its_body() {
        let row = item(
            "@alice:x",
            Some("Alice"),
            TimelineContent::Message(MessageContent {
                body: "Hello".to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        );
        let TimelineItemKind::Event(event) = &row.kind else {
            panic!("not an event");
        };
        assert_eq!(body(event), "Hello");
        assert_eq!(event.sender, UserId::from("@alice:x"));
    }
}
