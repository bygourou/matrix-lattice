//! An error message in a dialog: the text is selectable with the mouse (drag, double click,
//! Ctrl+C), and a Copy button beside it copies the whole message ([`copy_button`]).

use iced::widget::row;
use iced::{Alignment, Element};

use super::copy_button::copy_button;
use super::rich_text::plain_selectable;
use crate::theme;

/// An error message: `message` as selectable text in the critical colour, with a Copy button
/// beside it that copies the whole message to the clipboard.
pub fn error_text<'a, M: 'a>(message: impl Into<String>) -> Element<'a, M> {
    let message = message.into();
    let tokens = theme::active();
    row![
        plain_selectable(&message, tokens.colors.text_critical_primary),
        copy_button(message.clone()),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_builds() {
        let _ = error_text::<()>("boom");
    }
}
