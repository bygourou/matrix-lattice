//! The banner over the composer while it replies to or edits a message.

use iced::widget::{Column, Row, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::{Message, Mode};
use crate::app;
use crate::t;
use crate::theme;
use crate::widgets::icon::{self, Icon};
use crate::widgets::tooltip::Position;

/// The size of the close icon.
const CLOSE_SIZE: f32 = 16.0;

/// The banner for `mode`, or `None` for a new message.
pub fn view(mode: &Mode) -> Option<Element<'_, app::Message>> {
    let (title, excerpt) = match mode {
        Mode::Normal => return None,
        Mode::Reply {
            sender, excerpt, ..
        } => (
            t!("w6-composer-replying-to", name = sender.as_str()),
            Some(excerpt.as_str()),
        ),
        Mode::Edit { .. } => (t!("w6-composer-editing"), None),
    };

    let tokens = theme::active();
    let colors = &tokens.colors;
    let cancel_label = match mode {
        Mode::Edit { .. } => t!("w6-composer-cancel"),
        _ => t!("w11-a11y-cancel-reply"),
    };
    let cancel = icon::icon_button_labelled_at(
        Icon::Close,
        CLOSE_SIZE,
        Some(app::Message::Composer(Message::CancelMode)),
        &cancel_label,
        Position::Top,
    );

    let mut labels: Column<'_, app::Message> = column![
        text(title)
            .size(tokens.font.size_root)
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1);
    if let Some(excerpt) = excerpt.filter(|excerpt| !excerpt.is_empty()) {
        labels = labels.push(
            text(excerpt.to_owned())
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
        );
    }

    let line: Row<'_, app::Message> = row![labels, cancel]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    Some(
        container(line)
            .width(Length::Fill)
            .padding(tokens.space.x2)
            .into(),
    )
}
