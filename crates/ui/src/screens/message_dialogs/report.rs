//! Report dialog (W11, F15b): reports a message of another user to the server
//! administrators with a reason, as element-web's report dialog does. The user can also ignore
//! the sender: the ignore is sent once the report is received. A failed report keeps the
//! dialog open.

use iced::widget::{Space, column, row, text};
use iced::{Element, Length};
use lattice_core::api::rooms::RoomsCmd;
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId, UserId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::text_field::text_field;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The message reported, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// The user who sent the message: the one ignored when asked.
    sender: Option<UserId>,
    /// The reason typed.
    reason: String,
    /// Whether the sender is ignored once the report is received.
    ignore: bool,
    /// The user tried to send without a reason.
    missing_reason: bool,
    /// Where the report stands.
    phase: Phase,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Where the report stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The form is filled in by the user.
    #[default]
    Editing,
    /// Sent; the core's answer awaited.
    Sending(RequestId),
    /// The core failed to receive the report: the form is shown again with an error.
    Failed,
    /// The core received the report: the dialog is done.
    Done,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed the reason.
    ReasonChanged(String),
    /// The ignore box was ticked or unticked.
    ToggleIgnore(bool),
    /// The report is sent (Enter in the reason field, or the send button).
    Send,
    /// The cancel button was pressed. The parent closes the dialog.
    Cancel,
}

impl State {
    /// Opens the dialog for `message`, sent by `sender`.
    pub fn open(&mut self, message: MessageRef, sender: UserId) {
        self.reset();
        self.message = Some(message);
        self.sender = Some(sender);
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the report was received, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Applies a core event: the answer to the report sent.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Reported { request })
                if self.phase == Phase::Sending(*request) =>
            {
                let ignored = self.sender.clone().filter(|_| self.ignore);
                if let Some(user) = ignored {
                    self.outbox.push(Command::Rooms(RoomsCmd::IgnoreUser {
                        request: RequestId::next(),
                        user,
                    }));
                }
                self.phase = Phase::Done;
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.phase == Phase::Sending(*request) => self.phase = Phase::Failed,
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::ReasonChanged(reason) => {
                self.reason = reason;
                self.missing_reason = false;
            }
            Message::ToggleIgnore(ignore) => self.ignore = ignore,
            Message::Send => self.send(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Renders the dialog body: the explanation, the reason, the ignore box and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let sending = matches!(self.phase, Phase::Sending(_));

        let reason_label = t!("w11-report-reason");
        let mut field = text_field(
            Some(&reason_label),
            &self.reason,
            "",
            Message::ReasonChanged,
        );
        let missing = t!("w11-report-missing-reason");
        if self.missing_reason {
            field = field.error(&missing);
        }
        if sending {
            field = field.disabled();
        } else {
            field = field.on_submit(Message::Send);
        }

        let mut body = column![
            text(t!("w11-report-description"))
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
            Element::from(field),
            checkbox(
                t!("w11-report-ignore-user"),
                self.ignore,
                (!sending).then_some(Message::ToggleIgnore),
            ),
            text(t!("w11-report-ignore-help"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        ]
        .spacing(tokens.space.x3);
        if self.phase == Phase::Failed {
            body = body.push(text(t!("w11-report-failed")).color(colors.text_critical_primary));
        }

        let actions = row![
            Space::new().width(Length::Fill),
            button::secondary(&t!("w11-report-cancel"), Some(Message::Cancel)),
            button::primary(&t!("w11-report-send"), (!sending).then_some(Message::Send)),
        ]
        .spacing(tokens.space.x2);

        body.push(actions).into()
    }

    /// Sends the report, unless one is being sent or the dialog is done. A report needs a
    /// reason: without one, the form asks for it.
    fn send(&mut self) {
        if matches!(self.phase, Phase::Sending(_) | Phase::Done) {
            return;
        }
        let Some(message) = self.message.clone() else {
            return;
        };
        let reason = self.reason.trim().to_owned();
        if reason.is_empty() {
            self.missing_reason = true;
            return;
        }
        let request = RequestId::next();
        self.outbox.push(Command::Timeline(TimelineCmd::Report {
            request,
            room: message.room,
            event: message.event,
            reason,
        }));
        self.phase = Phase::Sending(request);
        self.missing_reason = false;
    }

    /// Clears the dialog for the next opening. Queued commands are kept.
    fn reset(&mut self) {
        self.message = None;
        self.sender = None;
        self.reason.clear();
        self.ignore = false;
        self.missing_reason = false;
        self.phase = Phase::Editing;
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, EventId, RoomId};

    use super::*;

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$spam"),
            thread: None,
        }
    }

    fn open() -> State {
        let mut state = State::default();
        state.open(message(), UserId::from("@bob:example.org"));
        state
    }

    /// The report command of the outbox: its request and its reason.
    fn report_of(state: &mut State) -> (RequestId, String) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::Report {
                request, reason, ..
            }) => (*request, reason.clone()),
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_requires_reason() {
        let mut state = open();
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(state.missing_reason);
        assert_eq!(state.phase, Phase::Editing);

        state.update(Message::ReasonChanged("  spam  ".to_owned()));
        assert!(!state.missing_reason);
        state.update(Message::Send);
        let (_, reason) = report_of(&mut state);
        assert_eq!(reason, "spam");
    }

    #[test]
    fn report_with_ignore_sends_ignore_after_reported() {
        let mut state = open();
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::ToggleIgnore(true));
        state.update(Message::Send);
        let (request, _) = report_of(&mut state);
        assert!(!state.is_done());

        state.on_event(&Event::Timeline(TimelineEvt::Reported { request }));

        assert!(state.is_done());
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "the ignore only: {commands:?}");
        match &commands[0] {
            Command::Rooms(RoomsCmd::IgnoreUser { user, .. }) => {
                assert_eq!(user, &UserId::from("@bob:example.org"));
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_without_ignore_sends_nothing_more() {
        let mut state = open();
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Send);
        let (request, _) = report_of(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::Reported { request }));

        assert!(state.is_done());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn report_error_is_kept_for_a_retry() {
        let mut state = open();
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Send);
        let (request, _) = report_of(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert_eq!(state.phase, Phase::Failed);
        assert!(!state.is_done());
        state.update(Message::Send);
        let (_, reason) = report_of(&mut state);
        assert_eq!(reason, "spam");
    }

    #[test]
    fn a_second_send_while_sending_is_ignored() {
        let mut state = open();
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Send);
        state.update(Message::Send);
        assert_eq!(state.take_outbox().len(), 1);
    }
}
