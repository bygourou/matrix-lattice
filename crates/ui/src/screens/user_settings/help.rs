//! User settings tab "Help & About" (F10b): the version of the app, with a button that copies it,
//! the updates when the host has them, the bug reporting when a server is configured, the links
//! (F64a: source code, issues, the keyboard shortcuts, the licence), the attributions, and the
//! advanced server info. Static: no core I/O, so no state beyond the update status the app sets.
//! The copy and the update requests go out as an [`Intent`], handled by the app. The links open
//! through the core's `OpenUrl` command, and the keyboard link shows the Keyboard tab; both are
//! handled by [`super::State::update`].

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Element, Length};

use super::{Intent, heading, line};
use crate::host::UpdateOffer;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::copy_button::copy_button;

/// The licence of the app, linked from the Legal section (GNU Affero General Public License v3).
const LICENCE_URL: &str = "https://www.gnu.org/licenses/agpl-3.0.html";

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
    /// Opens this URL in the browser.
    OpenLink(String),
    /// Shows the Keyboard tab.
    ShowKeyboard,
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

/// The issues page of the project, where the Report an issue link goes and the feedback dialog
/// links too.
pub(crate) fn issue_url() -> String {
    format!("{}/issues", brand::APP_URL)
}

/// Handles a message: the copy and the update requests are asked of the app. The links and the
/// Keyboard link are the dialog's own, so they give no intent here.
pub fn update(message: Message) -> Option<Intent> {
    match message {
        Message::CopyVersion => Some(Intent::Copy(version_line())),
        Message::SubmitDebugLogs => Some(Intent::OpenRageshake),
        Message::CheckForUpdate => Some(Intent::CheckForUpdate),
        Message::InstallUpdate(version) => Some(Intent::InstallUpdate(version)),
        Message::OpenLink(_) | Message::ShowKeyboard => None,
    }
}

/// Renders the tab: the versions, then the updates when `update` is set (the host has updates),
/// then the bug reporting section when `rageshake` is set (a bug report server is configured),
/// then the links, the licence, the attributions, and the advanced section with the homeserver
/// when `homeserver` is known.
pub fn view<'a>(
    rageshake: bool,
    update: Option<&UpdateStatus>,
    homeserver: Option<&str>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(&tokens, t!("w11-help-title")),
        heading(&tokens, t!("w11-help-versions")),
        row![
            text(version_line())
                .size(tokens.font.size_root)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            copy_button(version_line()),
        ]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center)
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
    items.push(faq_section(&tokens));
    items.push(licence_section(&tokens));
    items.push(heading(&tokens, t!("w11-help-legal")));
    items.push(line(
        &tokens,
        tokens.colors.text_secondary,
        t!("w5-emoji-attribution"),
    ));
    if let Some(homeserver) = homeserver {
        items.push(advanced_section(&tokens, homeserver));
    }
    column(items)
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// The FAQ section: links to the source code and to the issues, and the keyboard shortcuts tab.
fn faq_section<'a>(tokens: &Tokens) -> Element<'a, Message> {
    column![
        heading(tokens, t!("w11-help-faq")),
        button::link(
            &t!("w11-help-source-code"),
            Some(Message::OpenLink(brand::APP_URL.to_owned()))
        ),
        button::link(
            &t!("w11-help-report-issue"),
            Some(Message::OpenLink(issue_url()))
        ),
        button::link(
            &t!("w11-help-keyboard-shortcuts"),
            Some(Message::ShowKeyboard)
        ),
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    .into()
}

/// The Legal section: the licence of the app, with a link to its text.
fn licence_section<'a>(tokens: &Tokens) -> Element<'a, Message> {
    column![
        heading(tokens, t!("w11-help-licence-section")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-help-licence", brand = brand::APP_NAME)
        ),
        button::link(
            &t!("w11-help-licence-link"),
            Some(Message::OpenLink(LICENCE_URL.to_owned()))
        ),
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    .into()
}

/// The Advanced section: the homeserver the account lives on.
fn advanced_section<'a>(tokens: &Tokens, homeserver: &str) -> Element<'a, Message> {
    column![
        heading(tokens, t!("w11-help-advanced")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-help-homeserver", url = homeserver)
        ),
    ]
    .spacing(tokens.space.x2)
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
    use lattice_core::api::{Command, SessionCmd, UserId};

    use super::*;
    use crate::screens::user_settings::{Message as SettingsMessage, Section, State};

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
    }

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

    #[test]
    fn help_links_open_urls() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        let _ = state.update(SettingsMessage::Help(Message::OpenLink(
            brand::APP_URL.to_owned(),
        )));
        let _ = state.update(SettingsMessage::Help(Message::OpenLink(issue_url())));

        let sent = state.take_outbox();
        assert!(
            matches!(
                sent.as_slice(),
                [
                    Command::Session(SessionCmd::OpenUrl { url: first }),
                    Command::Session(SessionCmd::OpenUrl { url: second }),
                ] if first == brand::APP_URL && second == "https://github.com/bygourou/matrix-lattice/issues"
            ),
            "{sent:?}"
        );
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn help_shortcuts_opens_keyboard_tab() {
        let mut state = State::default();
        state.open(Some(alice()));
        let _ = state.take_outbox();

        let _ = state.update(SettingsMessage::Help(Message::ShowKeyboard));

        assert_eq!(
            state.session.as_ref().map(|session| session.section),
            Some(Section::Keyboard)
        );
        assert!(state.take_outbox().is_empty());
    }
}
