//! Command help dialog (W11, F26b): the list of the slash commands with their descriptions,
//! opened by `/help`. Read only: the dialog has a single button, which closes it. The keyboard
//! scrolls the list (F43b): the arrows by a row, Page Up and Page Down by the visible height,
//! Home and End to the ends.

use crate::theme::fonts::text;
use iced::keyboard::key::Named;
use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::widget::{Column, Id, column, row};
use iced::{Element, Length, Task};

use crate::screens::composer::suggest;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::scroll;

/// Height of the list of commands, in px. The list scrolls past it. No size token fits a list.
/// Page Up and Page Down scroll by it.
const LIST_HEIGHT: f32 = 360.0;

/// The id of the list, for the keyboard scroll (see [`scroll_task`]).
const LIST_ID: &str = "w11.help.list";

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The close button was pressed. The parent closes the dialog.
    Close,
}

/// A keyboard scroll of the list (see [`scroll_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// Down by one row.
    Down,
    /// Up by one row.
    Up,
    /// Down by the visible height of the list.
    PageDown,
    /// Up by the visible height of the list.
    PageUp,
    /// To the first command.
    Top,
    /// To the last command.
    Bottom,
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

/// The scroll a key asks for in the dialog, `None` for the other keys.
pub fn scroll_for(key: Named) -> Option<Scroll> {
    match key {
        Named::ArrowDown => Some(Scroll::Down),
        Named::ArrowUp => Some(Scroll::Up),
        Named::PageDown => Some(Scroll::PageDown),
        Named::PageUp => Some(Scroll::PageUp),
        Named::Home => Some(Scroll::Top),
        Named::End => Some(Scroll::Bottom),
        _ => None,
    }
}

/// The task that scrolls the list of the dialog. A row is a text line and the gap after it.
pub fn scroll_task<T: Send + 'static>(scroll: Scroll) -> Task<T> {
    let id = Id::new(LIST_ID);
    let tokens = theme::active();
    let row_height = tokens.font.size_body_md * tokens.font.line_height_regular + tokens.space.x2;
    match scroll {
        Scroll::Down => operation::scroll_by(
            id,
            AbsoluteOffset {
                x: 0.0,
                y: row_height,
            },
        ),
        Scroll::Up => operation::scroll_by(
            id,
            AbsoluteOffset {
                x: 0.0,
                y: -row_height,
            },
        ),
        Scroll::PageDown => operation::scroll_by(
            id,
            AbsoluteOffset {
                x: 0.0,
                y: LIST_HEIGHT,
            },
        ),
        Scroll::PageUp => operation::scroll_by(
            id,
            AbsoluteOffset {
                x: 0.0,
                y: -LIST_HEIGHT,
            },
        ),
        Scroll::Top => operation::snap_to(id, RelativeOffset::START),
        Scroll::Bottom => operation::snap_to(id, RelativeOffset::END),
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
    let list = scroll::vertical(list)
        .id(Id::new(LIST_ID))
        .width(Length::Fill)
        .height(Length::Fixed(LIST_HEIGHT));

    let close = row![button::secondary(&content.close, Some(Message::Close))];
    column![list, close].spacing(tokens.space.x3).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_scroll_by_one_row() {
        assert_eq!(scroll_for(Named::ArrowDown), Some(Scroll::Down));
        assert_eq!(scroll_for(Named::ArrowUp), Some(Scroll::Up));
    }

    #[test]
    fn page_keys_scroll_by_the_visible_height() {
        assert_eq!(scroll_for(Named::PageDown), Some(Scroll::PageDown));
        assert_eq!(scroll_for(Named::PageUp), Some(Scroll::PageUp));
    }

    #[test]
    fn home_and_end_go_to_the_ends() {
        assert_eq!(scroll_for(Named::Home), Some(Scroll::Top));
        assert_eq!(scroll_for(Named::End), Some(Scroll::Bottom));
    }

    #[test]
    fn other_keys_do_not_scroll() {
        for key in [Named::Enter, Named::Tab, Named::Escape, Named::Space] {
            assert_eq!(scroll_for(key), None, "{key:?}");
        }
    }
}
