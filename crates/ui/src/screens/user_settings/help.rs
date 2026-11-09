//! User settings tab "Help & About" (F10b): the version of the app, with a button that copies it,
//! and the attributions. Static: no core I/O, so no state. The copy goes out as an
//! [`Intent::Copy`], handled by the app.

use iced::widget::{column, row, text};
use iced::{Element, Length};

use super::{Intent, heading, line};
use crate::t;
use crate::theme;
use crate::widgets::button;

/// Help tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copies the version line to the clipboard.
    CopyVersion,
}

/// The version line: the app name and the version of this build.
pub fn version_line() -> String {
    t!(
        "w11-help-version",
        brand = brand::APP_NAME,
        version = env!("CARGO_PKG_VERSION")
    )
}

/// Handles a message: the copy is asked of the app.
pub fn update(message: Message) -> Option<Intent> {
    match message {
        Message::CopyVersion => Some(Intent::Copy(version_line())),
    }
}

/// Renders the tab: the versions, then the attributions.
pub fn view<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    column![
        heading(&tokens, t!("w11-help-title")),
        heading(&tokens, t!("w11-help-versions")),
        row![
            text(version_line())
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::secondary(&t!("w6-user-settings-copy"), Some(Message::CopyVersion)),
        ]
        .spacing(tokens.space.x2),
        heading(&tokens, t!("w11-help-legal")),
        line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w5-emoji-attribution"),
        ),
    ]
    .spacing(tokens.space.x4)
    .width(Length::Fill)
    .into()
}
