//! End poll dialog (W11, F33b): asks for a confirmation, then ends an open poll the user sent.
//! Once ended, the poll takes no more votes and shows its final result. A failed end keeps the
//! dialog open with an error.

use crate::theme::fonts::text;
use iced::widget::{Space, row};
use iced::{Element, Length};
use lattice_core::api::timeline::{EventKey, TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::error_text::error_text;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The poll to end, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// Where the end stands.
    phase: Phase,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Where the end stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Waiting for the user to confirm.
    #[default]
    Confirming,
    /// Sent; the core's answer awaited.
    Ending(RequestId),
    /// The core failed to end the poll: the dialog stays open with an error.
    Failed,
    /// The core ended the poll: the dialog is done.
    Done,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user confirmed the end of the poll.
    Confirm,
    /// The cancel button was pressed. The parent closes the dialog.
    Cancel,
}

impl State {
    /// Opens the dialog for the poll `message`.
    pub fn open(&mut self, message: MessageRef) {
        self.reset();
        self.message = Some(message);
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the poll was ended, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Applies a core event: the answer to the end sent.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Done { request })
                if self.phase == Phase::Ending(*request) =>
            {
                self.phase = Phase::Done;
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.phase == Phase::Ending(*request) => self.phase = Phase::Failed,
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
            Message::Confirm => self.confirm(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Renders the dialog body: the explanation and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let ending = matches!(self.phase, Phase::Ending(_));

        let mut body = iced::widget::column![
            text(t!("w11-poll-end-body"))
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
        ]
        .spacing(tokens.space.x3);
        if self.phase == Phase::Failed {
            body = body.push(error_text(t!("w11-poll-end-failed")));
        }

        let actions = row![
            Space::new().width(Length::Fill),
            button::secondary(&t!("w11-poll-cancel"), Some(Message::Cancel)),
            button::destructive_primary(
                &t!("w11-poll-end-confirm"),
                (!ending).then_some(Message::Confirm),
            ),
        ]
        .spacing(tokens.space.x2);

        body.push(actions).into()
    }

    /// Ends the poll, unless an end is being sent or the dialog is done.
    fn confirm(&mut self) {
        if matches!(self.phase, Phase::Ending(_) | Phase::Done) {
            return;
        }
        let Some(message) = self.message.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Timeline(TimelineCmd::EndPoll {
            request,
            room: message.room,
            thread: message.thread.clone(),
            poll: EventKey::Remote(message.event),
        }));
        self.phase = Phase::Ending(request);
    }

    /// Clears the dialog for the next opening. Queued commands are kept.
    fn reset(&mut self) {
        self.message = None;
        self.phase = Phase::Confirming;
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, EventId, RoomId};

    use super::*;

    fn poll() -> MessageRef {
        MessageRef {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$poll"),
            thread: None,
        }
    }

    fn open() -> State {
        let mut state = State::default();
        state.open(poll());
        state
    }

    /// The end command of the outbox: its request and its poll.
    fn end_of(state: &mut State) -> (RequestId, EventKey) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::EndPoll { request, poll, .. }) => {
                (*request, poll.clone())
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn confirm_ends_the_remote_poll() {
        let mut state = open();
        state.update(Message::Confirm);
        let (_, poll) = end_of(&mut state);
        assert_eq!(poll, EventKey::Remote(EventId::from("$poll")));
        assert!(!state.is_done());
    }

    #[test]
    fn thread_end_poll_sends_thread() {
        let mut state = State::default();
        state.open(MessageRef {
            room: RoomId::from("!room:example.org"),
            event: EventId::from("$poll"),
            thread: Some(EventId::from("$root")),
        });
        state.update(Message::Confirm);
        let commands = state.take_outbox();
        match &commands[..] {
            [Command::Timeline(TimelineCmd::EndPoll { thread, .. })] => {
                assert_eq!(*thread, Some(EventId::from("$root")));
            }
            other => panic!("unexpected commands {other:?}"),
        }
    }

    #[test]
    fn done_closes_the_dialog() {
        let mut state = open();
        state.update(Message::Confirm);
        let (request, _) = end_of(&mut state);
        state.on_event(&Event::Timeline(TimelineEvt::Done { request }));
        assert!(state.is_done());
    }

    #[test]
    fn error_keeps_the_dialog_for_a_retry() {
        let mut state = open();
        state.update(Message::Confirm);
        let (request, _) = end_of(&mut state);
        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });
        assert_eq!(state.phase, Phase::Failed);
        assert!(!state.is_done());
        state.update(Message::Confirm);
        let (_, poll) = end_of(&mut state);
        assert_eq!(poll, EventKey::Remote(EventId::from("$poll")));
    }

    #[test]
    fn a_second_confirm_while_ending_is_ignored() {
        let mut state = open();
        state.update(Message::Confirm);
        state.update(Message::Confirm);
        assert_eq!(state.take_outbox().len(), 1);
    }

    #[test]
    fn confirm_without_a_poll_sends_nothing() {
        let mut state = State::default();
        state.update(Message::Confirm);
        assert!(state.take_outbox().is_empty());
    }
}
