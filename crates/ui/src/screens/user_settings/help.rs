//! User settings tab "Help & About" (F10b): the version of the app, with a button that copies it,
//! the updates when the host has them, and the attributions. Static: no core I/O, so no state
//! beyond the update status the app sets. The copy and the update requests go out as an
//! [`Intent`], handled by the app.

use iced::widget::{column, row, text};
use iced::{Element, Length};

use super::{Intent, heading, line};
use crate::host::UpdateOffer;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;

/// Help tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copies the version line to the clipboard.
    CopyVersion,
    /// Opens the Submit debug logs dialog.
    SubmitDebugLogs,
    /// Looks for an update now.
    CheckForUpdate,
    /// Installs the offered version (its version string), then the app quits to relaunch.
    InstallUpdate(String),
}

/// What the Updates section shows. Set by the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// No check has run yet (or the last automatic check found nothing to report).
    Idle,
    /// A check is running.
    Checking,
    /// The last check found no newer version.
    UpToDate,
    /// A newer version is offered, not installed yet.
    Available(UpdateOffer),
    /// The offered version is being downloaded and installed.
    Installing,
    /// The last check or install failed, with the message to show.
    Failed(String),
}

/// The version line: the app name and the version of this build.
pub fn version_line() -> String {
    t!(
        "w11-help-version",
        brand = brand::APP_NAME,
        version = env!("CARGO_PKG_VERSION")
    )
}

/// Handles a message: the copy and the update requests are asked of the app.
pub fn update(message: Message) -> Option<Intent> {
    match message {
        Message::CopyVersion => Some(Intent::Copy(version_line())),
        Message::SubmitDebugLogs => Some(Intent::OpenRageshake),
        Message::CheckForUpdate => Some(Intent::CheckForUpdate),
        Message::InstallUpdate(version) => Some(Intent::InstallUpdate(version)),
    }
}

/// Renders the tab: the versions, then the updates when `update` is set (the host has updates),
/// then the bug reporting section when `rageshake` is set (a bug report server is configured),
/// then the attributions.
pub fn view<'a>(rageshake: bool, update: Option<&UpdateStatus>) -> Element<'a, Message> {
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
    if let Some(status) = update {
        items.push(update_section(&tokens, status));
    }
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

/// The Updates section: the status line, then one button. An offered version gets the restart
/// button; otherwise the check button, disabled while a check or an install runs.
fn update_section<'a>(tokens: &Tokens, status: &UpdateStatus) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = vec![heading(tokens, t!("w10-update-section"))];
    let status_line = match status {
        UpdateStatus::Idle => None,
        UpdateStatus::Checking => Some(t!("w10-update-checking")),
        UpdateStatus::UpToDate => Some(t!("w10-update-up-to-date")),
        UpdateStatus::Available(offer) => {
            Some(t!("w10-update-available", version = offer.version.as_str()))
        }
        UpdateStatus::Installing => Some(t!("w10-update-downloading")),
        UpdateStatus::Failed(error) => Some(t!("w10-update-failed", errorDetail = error.as_str())),
    };
    if let Some(status_line) = status_line {
        items.push(line(tokens, tokens.colors.text_secondary, status_line));
    }
    let button: Element<'a, Message> = match status {
        UpdateStatus::Available(offer) => button::primary(
            &t!("w10-update-restart"),
            Some(Message::InstallUpdate(offer.version.clone())),
        )
        .into(),
        UpdateStatus::Checking | UpdateStatus::Installing => {
            button::secondary(&t!("w10-update-check"), None).into()
        }
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Failed(_) => {
            button::secondary(&t!("w10-update-check"), Some(Message::CheckForUpdate)).into()
        }
    };
    items.push(button);
    column(items)
        .spacing(tokens.space.x2)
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

    #[test]
    fn check_for_update_asks_for_check() {
        assert_eq!(
            update(Message::CheckForUpdate),
            Some(Intent::CheckForUpdate)
        );
    }

    #[test]
    fn install_update_asks_for_install() {
        assert_eq!(
            update(Message::InstallUpdate("1.2.3".to_owned())),
            Some(Intent::InstallUpdate("1.2.3".to_owned()))
        );
    }
}
