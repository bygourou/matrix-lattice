//! Sign-out dialog (F64b): Element's logout dialog, opened from the user menu. With key backup
//! active it asks to confirm. Without it, it warns that the encrypted messages will be lost and
//! offers to set up key backup first. The dialog never signs out by itself: it queues
//! `SessionCmd::Logout` for the app and waits for the core's answer.

use iced::widget::{column, text};
use iced::{Element, Length};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, SessionCmd, SessionEvt};

use crate::t;
use crate::theme;
use crate::widgets::modal::Dialog;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Sign out of this session.
    SignOut,
    /// Open the encryption settings to set up key backup.
    SetUpBackup,
    /// Close the dialog (Cancel, the close button, Escape).
    Close,
}

/// How the dialog ended, for the app to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed without signing out.
    Closed,
    /// The user wants to set up key backup first.
    SetUpBackup,
}

/// The dialog's state: whether it is open, whether key backup is active, the sign-out request
/// in flight, the last failure, the commands it queued and how it ended.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// Whether key backup is active (decides the variant shown).
    backup_active: bool,
    /// The logout request in flight, while the user is signing out.
    request: Option<RequestId>,
    /// The failure of the last sign-out, shown until the next attempt.
    error: Option<ErrorKind>,
    /// The commands queued for the core, taken by the app.
    outbox: Vec<Command>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

impl State {
    /// Opens the dialog. `backup_active` tells whether key backup is active, which decides the
    /// variant shown.
    pub fn open(&mut self, backup_active: bool) {
        self.open = true;
        self.backup_active = backup_active;
        self.request = None;
        self.error = None;
        self.outcome = None;
        self.outbox.clear();
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a sign-out is in flight: the dialog cannot be closed then.
    pub fn busy(&self) -> bool {
        self.request.is_some()
    }

    /// Closes the dialog and records that it was closed (Esc, a click on the overlay). Ignored
    /// while signing out.
    pub fn cancel(&mut self) {
        if !self.open || self.busy() {
            return;
        }
        self.open = false;
        self.outcome = Some(Outcome::Closed);
    }

    /// Closes the dialog without an outcome: the session ended under it.
    pub fn close(&mut self) {
        self.open = false;
        self.request = None;
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::SignOut if !self.busy() => {
                let request = RequestId::next();
                self.request = Some(request);
                self.error = None;
                self.outbox
                    .push(Command::Session(SessionCmd::Logout { request }));
            }
            Message::SetUpBackup if !self.busy() => {
                self.open = false;
                self.outcome = Some(Outcome::SetUpBackup);
            }
            // Signing out: the buttons are disabled, a message that still arrives is dropped.
            Message::SignOut | Message::SetUpBackup => {}
            Message::Close => self.cancel(),
        }
    }

    /// Gives a core answer to the dialog: the logout it asked for ends the sign-out, a failure of
    /// that logout shows the error and gives the buttons back.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Session(SessionEvt::LoggedOut {
                request: Some(request),
            }) if self.request == Some(*request) => {
                self.request = None;
                self.open = false;
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.request == Some(*request) => {
                self.request = None;
                self.error = Some(kind.clone());
            }
            _ => {}
        }
    }

    /// Tells the dialog that its logout was not sent (no core is connected): the dialog stops
    /// waiting and shows the failure.
    pub fn send_failed(&mut self) {
        if self.request.take().is_some() {
            self.error = Some(ErrorKind::Network);
        }
    }

    /// The core stopped under the dialog: a logout in flight will not be answered. The dialog
    /// shows the failure and gives the buttons back.
    pub fn core_stopped(&mut self) {
        if self.request.take().is_some() {
            self.error = Some(ErrorKind::Network);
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

    /// The message of a button: `None` (disabled) while signing out.
    fn enabled<M>(&self, message: Message, wrap: impl Fn(Message) -> M) -> Option<M> {
        (!self.busy()).then(|| wrap(message))
    }

    /// The text, the status line and the footer. With backup active: Cancel and Sign out. Without
    /// it: Set up key backup, the sign-out that accepts losing the encrypted messages, and the
    /// close button (the footer holds two buttons). `wrap` turns the dialog's messages into the
    /// app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let dialog = Dialog::new(t!("w11-sign-out-title"), self.body().map(wrap))
            .close_button(true)
            .width(DIALOG_WIDTH);
        if self.backup_active {
            dialog
                .secondary(
                    t!("w11-sign-out-cancel"),
                    self.enabled(Message::Close, wrap),
                )
                .primary(
                    t!("w11-sign-out-action"),
                    self.enabled(Message::SignOut, wrap),
                )
                .destructive_primary(true)
        } else {
            dialog
                .secondary(
                    t!("w11-sign-out-anyway"),
                    self.enabled(Message::SignOut, wrap),
                )
                .primary(
                    t!("w11-sign-out-set-up-backup"),
                    self.enabled(Message::SetUpBackup, wrap),
                )
        }
    }

    /// The description, then the status: signing out, or the failure of the last attempt.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let description = if self.backup_active {
            t!("w11-sign-out-confirm")
        } else {
            t!("w11-sign-out-no-backup")
        };
        let mut column = column![
            text(description)
                .size(tokens.font.size_body_md)
                .color(colors.text_primary)
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill);
        if self.busy() {
            column = column.push(
                text(t!("w11-sign-out-busy"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        } else if let Some(kind) = &self.error {
            column = column.push(
                text(error_text(kind))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_critical_primary),
            );
        }
        column.into()
    }
}

/// The line of a failed sign-out: a network failure gets its own message.
fn error_text(kind: &ErrorKind) -> String {
    match kind {
        ErrorKind::Network => t!("w11-sign-out-error-network"),
        _ => t!("w11-sign-out-error"),
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;

    use super::*;

    /// The request of the single logout the state queued.
    fn logout_request(state: &mut State) -> RequestId {
        let outbox = state.take_outbox();
        let [Command::Session(SessionCmd::Logout { request })] = outbox.as_slice() else {
            panic!("one logout command, got {outbox:?}");
        };
        *request
    }

    #[test]
    fn sign_out_with_backup_confirms() {
        let mut state = State::default();
        state.open(true);
        let dialog = state.dialog(|m| m);
        assert_eq!(dialog.button_labels(), vec!["Cancel", "Sign out"]);
        assert!(state.is_open());
        assert!(!state.busy());
    }

    #[test]
    fn sign_out_without_backup_warns() {
        let mut state = State::default();
        state.open(false);
        assert_eq!(
            state.dialog(|m| m).button_labels(),
            vec!["I don't want my encrypted messages", "Set up key backup"]
        );
        state.update(Message::SetUpBackup);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::SetUpBackup));
    }

    #[test]
    fn sign_out_sends_logout() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        assert!(state.busy());
        let _ = logout_request(&mut state);
        assert!(state.is_open(), "the dialog waits for the answer");
    }

    #[test]
    fn sign_out_error_reenables() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        let request = logout_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert!(!state.busy(), "the buttons are enabled again");
        assert!(state.is_open());
        state.update(Message::SignOut);
        let _ = logout_request(&mut state);
        assert!(state.busy(), "a new attempt is sent");
    }

    #[test]
    fn sign_out_logged_out_closes_without_outcome() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        let request = logout_request(&mut state);
        state.on_event(&Event::Session(SessionEvt::LoggedOut {
            request: Some(request),
        }));
        assert!(!state.is_open());
        assert!(!state.busy());
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn sign_out_cancel_ignored_while_signing_out() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        let _ = logout_request(&mut state);
        state.update(Message::Close);
        assert!(state.is_open(), "Escape and Cancel do not close it");
        assert_eq!(state.take_outcome(), None);
    }

    #[test]
    fn sign_out_error_for_other_request_ignored() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        let _ = logout_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Session,
            request: Some(RequestId(u64::MAX)),
            kind: ErrorKind::Network,
        });
        assert!(state.busy(), "another request's error changes nothing");
    }

    #[test]
    fn sign_out_send_failed_shows_error() {
        let mut state = State::default();
        state.open(false);
        state.update(Message::SignOut);
        state.send_failed();
        assert!(!state.busy());
        assert!(state.is_open());
        assert!(state.error.is_some(), "the failure is shown");
    }

    #[test]
    fn sign_out_core_stopped_gives_the_buttons_back() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::SignOut);
        let _ = logout_request(&mut state);
        state.core_stopped();
        assert!(
            !state.busy(),
            "a logout in flight is not waited for any more"
        );
        assert!(state.is_open());
        assert!(state.error.is_some(), "the failure is shown");
    }

    #[test]
    fn sign_out_close_sets_closed_outcome() {
        let mut state = State::default();
        state.open(true);
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }
}
