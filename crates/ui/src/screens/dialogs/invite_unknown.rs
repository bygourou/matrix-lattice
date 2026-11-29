//! Invite-anyway dialog (W11): the `/invite` of a person whose profile the core did not find.
//! With the Preferences switch on, the composer's invite looks the profile up first; the app
//! opens this dialog when the core answers "not found", and sends the invite on "Invite anyway".
//! The dialog never talks to the core: the app takes its outcome and sends (or not) the invite.

use crate::theme::fonts::text;
use iced::widget::column;
use iced::{Element, Length};
use lattice_core::api::{RoomId, UserId};

use crate::t;
use crate::theme;
use crate::widgets::modal::Dialog;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// An invite waiting for the user's answer: the room, the person and the reason typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// The room the person is invited to.
    pub room: RoomId,
    /// The person to invite.
    pub user: UserId,
    /// The reason typed after the person, if any.
    pub reason: Option<String>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Invite the person anyway.
    InviteAnyway,
    /// Close the dialog (Cancel, the close button, Escape).
    Close,
}

/// How the dialog ended, for the app to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The user chose to invite the person anyway: the app sends the invite.
    Invite(Invite),
    /// Closed without inviting.
    Closed,
}

/// The dialog's state: whether it is open, the invite waiting for an answer, and how it ended.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The invite the warning is about.
    invite: Option<Invite>,
    /// How the dialog ended, until the app takes it.
    outcome: Option<Outcome>,
}

impl State {
    /// Opens the warning about the person of `invite`, who was not found.
    pub fn open(&mut self, invite: Invite) {
        self.open = true;
        self.invite = Some(invite);
        self.outcome = None;
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the dialog and records that it was closed (Escape, a click on the overlay).
    pub fn cancel(&mut self) {
        self.update(Message::Close);
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::InviteAnyway => {
                if let Some(invite) = self.invite.take() {
                    self.open = false;
                    self.outcome = Some(Outcome::Invite(invite));
                }
            }
            Message::Close => {
                self.open = false;
                self.invite = None;
                self.outcome = Some(Outcome::Closed);
            }
        }
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The dialog over the app's modal: the title, the warning, Cancel and Invite anyway. `wrap`
    /// turns the dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        Dialog::new(t!("w11-invite-unknown-title"), self.body().map(wrap))
            .secondary(t!("w11-start-dm-cancel"), Some(wrap(Message::Close)))
            .primary(t!("w11-invite-anyway"), Some(wrap(Message::InviteAnyway)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// The warning: the person's ID, and that the account may not exist.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let warning = self.invite.as_ref().map_or_else(String::new, |invite| {
            t!("w11-invite-unknown", users = invite.user.as_str())
        });
        column![
            text(warning)
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_warning_primary)
        ]
        .width(Length::Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> Invite {
        Invite {
            room: RoomId::from("!room:lattice.test"),
            user: UserId::from("@ann:lattice.test"),
            reason: Some("welcome".to_owned()),
        }
    }

    #[test]
    fn the_warning_offers_cancel_and_invite_anyway() {
        let mut state = State::default();
        state.open(invite());
        assert_eq!(
            state.dialog(|m| m).button_labels(),
            vec!["Cancel", "Invite anyway"]
        );
    }

    #[test]
    fn invite_anyway_hands_the_invite_over_and_closes() {
        let mut state = State::default();
        state.open(invite());
        state.update(Message::InviteAnyway);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Invite(invite())));
    }

    #[test]
    fn cancel_closes_without_inviting() {
        let mut state = State::default();
        state.open(invite());
        state.cancel();
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn a_closed_dialog_ignores_its_messages() {
        let mut state = State::default();
        state.update(Message::InviteAnyway);
        assert_eq!(state.take_outcome(), None);
    }
}
