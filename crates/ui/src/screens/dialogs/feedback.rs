//! Feedback dialog (F64b): Element's "Feedback". It links to the issue tracker, opened through
//! the core's `OpenUrl` command, and, when bug reports are configured, offers the debug logs
//! dialog. The dialog never opens the link itself: it queues the command for the app.

use crate::theme::fonts::text;
use iced::widget::column;
use iced::{Element, Length};
use lattice_core::api::{Command, SessionCmd};

use crate::screens::user_settings::help;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::modal::Dialog;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 520.0;

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Open the issue tracker in the browser.
    OpenIssueTracker,
    /// Open the debug logs dialog (only offered when bug reports are configured).
    SendDebugLogs,
    /// Close the dialog.
    Close,
}

/// How the dialog ended, for the app to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed.
    Closed,
    /// The user asked for the debug logs dialog.
    DebugLogs,
}

/// The dialog's state: whether it is open, the commands it queued and how it ended.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// Whether the debug logs button is offered (bug reports are configured).
    debug_logs: bool,
    /// The commands queued for the core, taken by the app.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

impl State {
    /// Opens the dialog. `debug_logs` tells whether bug reports are configured, which decides
    /// whether the debug logs button is shown.
    pub fn open(&mut self, debug_logs: bool) {
        self.open = true;
        self.debug_logs = debug_logs;
        self.outcome = None;
        self.outbox.clear();
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the dialog and records that it was closed (Esc, a click on the overlay).
    pub fn cancel(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.outcome = Some(Outcome::Closed);
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::OpenIssueTracker => self.outbox.push(Command::Session(SessionCmd::OpenUrl {
                url: help::issue_url(),
            })),
            Message::SendDebugLogs if self.debug_logs => {
                self.open = false;
                self.outcome = Some(Outcome::DebugLogs);
            }
            // Not offered without bug reports: the message is dropped.
            Message::SendDebugLogs => {}
            Message::Close => self.cancel(),
        }
    }

    /// Takes the commands the dialog queued.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The description, the issue link, and the footer: the debug logs button (when offered) and
    /// Close. `wrap` turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let dialog = Dialog::new(t!("w11-feedback-title"), self.body().map(wrap));
        let dialog = if self.debug_logs {
            dialog.secondary(
                t!("w11-feedback-debug-logs"),
                Some(wrap(Message::SendDebugLogs)),
            )
        } else {
            dialog
        };
        dialog
            .primary(t!("w5-action-close"), Some(wrap(Message::Close)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// The description, the link to the issue tracker and, when offered, the debug logs hint.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let mut column = column![
            text(t!("w11-feedback-description"))
                .size(tokens.font.size_body_md)
                .color(colors.text_primary),
            button::link(
                &t!("w11-feedback-open-tracker"),
                Some(Message::OpenIssueTracker)
            ),
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill);
        if self.debug_logs {
            column = column.push(
                text(t!("w11-feedback-debug-logs-hint"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        column.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_link_queues_open_url_of_the_issue_tracker() {
        let mut state = State::default();
        state.open(false);
        state.update(Message::OpenIssueTracker);
        assert_eq!(
            state.take_outbox(),
            vec![Command::Session(SessionCmd::OpenUrl {
                url: help::issue_url()
            })]
        );
        assert!(state.is_open(), "opening the link keeps the dialog open");
    }

    #[test]
    fn feedback_debug_logs_ignored_without_bug_reports() {
        let mut state = State::default();
        state.open(false);
        state.update(Message::SendDebugLogs);
        assert!(state.is_open(), "the dialog stays open");
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn feedback_debug_logs_closes_with_outcome() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SendDebugLogs);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::DebugLogs));
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn feedback_close_sets_closed_outcome() {
        let mut state = State::default();
        state.open(false);
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn feedback_debug_logs_button_follows_bug_reports() {
        let mut state = State::default();
        state.open(false);
        let labels = state.dialog(|m| m).button_labels().len();
        assert_eq!(labels, 1, "only Close without bug reports");

        state.open(true);
        let labels = state.dialog(|m| m).button_labels().len();
        assert_eq!(labels, 2, "Send debug logs and Close with bug reports");
    }
}
