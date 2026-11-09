//! User settings tab "Account" (6.12a): the user ID, with a button that copies it.
//!
//! Profile editing (display name, avatar, password, email addresses) and deactivation are not
//! available yet: the contract has no commands for them, so the tab only says so.

use iced::widget::{column, row, text};
use iced::{Element, Length};
use lattice_core::api::UserId;

use super::{heading, line};
use crate::t;
use crate::theme;
use crate::widgets::button;

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copy this text (the user ID) to the clipboard. Handled by the screen.
    Copy(String),
}

/// Renders the tab for `user`. Without a user ID, a dash and no copy button.
pub fn view(user: Option<&UserId>) -> Element<'_, Message> {
    let tokens = theme::active();
    let (id, copy) = match user {
        Some(user) => {
            let id = user.as_str().to_owned();
            (id.clone(), Some(Message::Copy(id)))
        }
        None => (t!("w6-user-settings-no-user"), None),
    };
    column![
        heading(&tokens, t!("w6-user-settings-account-title")),
        line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w6-user-settings-account-user-id"),
        ),
        row![
            text(id)
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::secondary(&t!("w6-user-settings-copy"), copy),
        ]
        .spacing(tokens.space.x2),
        line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w6-user-settings-account-unavailable"),
        ),
    ]
    .spacing(tokens.space.x3)
    .into()
}
