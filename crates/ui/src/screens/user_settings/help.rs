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
    /// Opens the Submit debug logs dialog.
    SubmitDebugLogs,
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
        Message::SubmitDebugLogs => Some(Intent::OpenRageshake),
    }
}

/// Renders the tab: the versions, then the bug reporting section when `rageshake` is set (a bug
/// report server is configured), then the attributions.
pub fn view<'a>(rageshake: bool) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(&tokens, t!("w11-help-title")),
        heading(&tokens, t!("w11-help-versions")),
        row![
            text(version_line())
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::secondary(&t!("w6-user-settings-copy"), Some(Message::CopyVersion)),
        ]
        .spacing(tokens.space.x2)
        .into(),
    ];
    if rageshake {
        items.push(heading(&tokens, t!("w10-rageshake-section")));
        items.push(line(
            &tokens,
            tokens.colors.text_secondary,
            t!("w10-rageshake-introduction"),
        ));
        items.push(
            button::secondary(&t!("w10-rageshake-title"), Some(Message::SubmitDebugLogs)).into(),
        );
    }
    items.push(heading(&tokens, t!("w11-help-legal")));
    items.push(line(
        &tokens,
        tokens.colors.text_secondary,
        t!("w5-emoji-attribution"),
    ));
    column(items)
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_debug_logs_asks_for_the_dialog() {
        assert_eq!(
            update(Message::SubmitDebugLogs),
            Some(Intent::OpenRageshake)
        );
    }
}
