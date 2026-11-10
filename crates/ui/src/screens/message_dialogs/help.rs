//! Command help dialog (W11, F26b): the list of the slash commands with their descriptions,
//! opened by `/help`. Read only: the dialog has a single button, which closes it.

use iced::widget::{Column, column, row, scrollable, text};
use iced::{Element, Length};

use crate::screens::composer::suggest;
use crate::t;
use crate::theme;
use crate::widgets::button;

/// Height of the list of commands, in px. The list scrolls past it. No size token fits a list.
const LIST_HEIGHT: f32 = 360.0;

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The close button was pressed. The parent closes the dialog.
    Close,
}

/// The text of the dialog, built once when it opens (not on each frame): one `(command,
/// description)` pair per command, and the label of the close button.
#[derive(Debug, Default)]
pub struct Content {
    rows: Vec<(String, String)>,
    close: String,
}

/// The text of the dialog, from the command list and the current translations.
pub fn content() -> Content {
    Content {
        rows: suggest::COMMANDS
            .iter()
            .map(|name| (format!("/{name}"), suggest::description(name)))
            .collect(),
        close: t!("w5-action-close"),
    }
}

/// Renders the dialog body: one row per command, then the close button.
pub fn view(content: &Content) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let mut list = Column::new().spacing(tokens.space.x2);
    for (name, description) in &content.rows {
        list = list.push(
            row![
                text(name.as_str())
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary),
                text(description.as_str())
                    .size(tokens.font.size_body_md)
                    .color(colors.text_secondary),
            ]
            .spacing(tokens.space.x3),
        );
    }
    let list = scrollable(list)
        .width(Length::Fill)
        .height(Length::Fixed(LIST_HEIGHT));

    let close = row![button::secondary(&content.close, Some(Message::Close))];
    column![list, close].spacing(tokens.space.x3).into()
}
