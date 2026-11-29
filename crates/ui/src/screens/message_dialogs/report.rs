//! Report dialog (W11, F15b, F59b): reports a message, a room or a user to the server
//! administrators with a reason, as element-web's report dialog does. The user can also act on
//! the target once the report is received: a message report ignores its sender, a room report
//! leaves the room, a user report ignores the user. The follow-up is sent after the answer. A
//! failed report keeps the dialog open.

use crate::theme::fonts::text;
use iced::widget::{Space, column, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, ErrorKind, Event, RequestId, RoomId, UserId};

use super::MessageRef;
use crate::t;
use crate::theme;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;

/// What the dialog reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A message of another user, sent by `sender`: the checkbox ignores the sender.
    Message {
        /// The message reported.
        message: MessageRef,
        /// The user who sent the message.
        sender: UserId,
    },
    /// A room: the checkbox leaves it.
    Room(RoomId),
    /// A user: the checkbox ignores them.
    User(UserId),
}

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// What is reported, `None` while the dialog is closed.
    target: Option<Target>,
    /// The reason typed.
    reason: String,
    /// The checkbox: ignores the sender or the user, or leaves the room, once the report is
    /// received.
    ticked: bool,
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
    /// `unsupported` is set when the server does not support reporting the user.
    Failed { unsupported: bool },
    /// The core received the report: the dialog is done.
    Done,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed the reason.
    ReasonChanged(String),
    /// The checkbox was ticked or unticked.
    Toggle(bool),
    /// The report is sent (Enter in the reason field, or the send button).
    Send,
    /// The cancel button was pressed. The parent closes the dialog.
    Cancel,
}

impl State {
    /// Opens the dialog for `target`.
    pub fn open(&mut self, target: Target) {
        self.reset();
        self.target = Some(target);
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the report was received, so the dialog closes.
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// The title of the dialog, by what it reports.
    pub fn title(&self) -> String {
        match self.target {
            Some(Target::Room(_)) => t!("w11-report-room-title"),
            Some(Target::User(_)) => t!("w11-report-user-title"),
            Some(Target::Message { .. }) | None => t!("w11-report-title"),
        }
    }

    /// Applies a core event: the answer to the report sent.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Timeline(TimelineEvt::Reported { request })
            | Event::Rooms(RoomsEvt::ActionDone { request })
                if self.phase == Phase::Sending(*request) =>
            {
                self.received();
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } if self.phase == Phase::Sending(*request) => {
                let unsupported =
                    *kind == ErrorKind::NotFound && matches!(self.target, Some(Target::User(_)));
                self.phase = Phase::Failed { unsupported };
            }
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
            Message::Toggle(ticked) => self.ticked = ticked,
            Message::Send => self.send(),
            // The parent closes the dialog.
            Message::Cancel => {}
        }
    }

    /// Renders the dialog body: the explanation, the reason, the checkbox and the buttons.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let sending = matches!(self.phase, Phase::Sending(_));

        let description = match self.target {
            Some(Target::Room(_)) => t!("w11-report-room-description"),
            Some(Target::User(_)) => t!("w11-report-user-description"),
            Some(Target::Message { .. }) | None => t!("w11-report-description"),
        };
        let reason_label = match self.target {
            Some(Target::Room(_)) => t!("w11-report-room-reason"),
            Some(Target::Message { .. }) | Some(Target::User(_)) | None => t!("w11-report-reason"),
        };
        let checkbox_label = match self.target {
            Some(Target::Room(_)) => t!("w11-report-room-leave"),
            Some(Target::Message { .. }) | Some(Target::User(_)) | None => {
                t!("w11-report-ignore-user")
            }
        };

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
            text(description)
                .size(tokens.font.size_root)
                .color(colors.text_secondary),
            Element::from(field),
            checkbox(
                checkbox_label,
                self.ticked,
                (!sending).then_some(Message::Toggle)
            ),
        ]
        .spacing(tokens.space.x3);
        // The leave checkbox has no help line: the room is left, not hidden.
        if !matches!(self.target, Some(Target::Room(_))) {
            body = body.push(
                text(t!("w11-report-ignore-help"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        if let Phase::Failed { unsupported } = self.phase {
            let failure = if unsupported {
                t!("w11-report-user-unsupported")
            } else {
                t!("w11-report-failed")
            };
            body = body.push(error_text(failure));
        }

        let actions = row![
            Space::new().width(Length::Fill),
            // Closing while sending would drop the answer, and with it the leave or ignore.
            button::secondary(
                &t!("w11-report-cancel"),
                (!sending).then_some(Message::Cancel)
            ),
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
        let Some(target) = self.target.clone() else {
            return;
        };
        let reason = self.reason.trim().to_owned();
        if reason.is_empty() {
            self.missing_reason = true;
            return;
        }
        let request = RequestId::next();
        let command = match target {
            Target::Message { message, .. } => Command::Timeline(TimelineCmd::Report {
                request,
                room: message.room,
                event: message.event,
                reason,
            }),
            Target::Room(room) => Command::Rooms(RoomsCmd::ReportRoom {
                request,
                room,
                reason,
            }),
            Target::User(user) => Command::Rooms(RoomsCmd::ReportUser {
                request,
                user,
                reason,
            }),
        };
        self.outbox.push(command);
        self.phase = Phase::Sending(request);
        self.missing_reason = false;
    }

    /// The report was received: queues the follow-up the checkbox asked for, and ends the
    /// dialog.
    fn received(&mut self) {
        let follow_up = match &self.target {
            Some(Target::Message { sender, .. }) | Some(Target::User(sender)) if self.ticked => {
                Some(Command::Rooms(RoomsCmd::IgnoreUser {
                    request: RequestId::next(),
                    user: sender.clone(),
                }))
            }
            Some(Target::Room(room)) if self.ticked => Some(Command::Rooms(RoomsCmd::Leave {
                request: RequestId::next(),
                room: room.clone(),
            })),
            _ => None,
        };
        self.outbox.extend(follow_up);
        self.phase = Phase::Done;
    }

    /// Clears the dialog for the next opening. Queued commands are kept.
    fn reset(&mut self) {
        self.target = None;
        self.reason.clear();
        self.ticked = false;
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

    fn bob() -> UserId {
        UserId::from("@bob:example.org")
    }

    fn room() -> RoomId {
        RoomId::from("!spam:example.org")
    }

    fn open() -> State {
        let mut state = State::default();
        state.open(Target::Message {
            message: message(),
            sender: bob(),
        });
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

    /// The only command of the outbox.
    fn only(state: &mut State) -> Command {
        let mut commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        commands.remove(0)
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
        state.update(Message::Toggle(true));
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

        assert_eq!(state.phase, Phase::Failed { unsupported: false });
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

    #[test]
    fn report_room_sends_reason() {
        let mut state = State::default();
        state.open(Target::Room(room()));
        state.update(Message::ReasonChanged("  spam ".to_owned()));
        state.update(Message::Send);
        match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportRoom {
                room: sent, reason, ..
            }) => {
                assert_eq!(sent, room());
                assert_eq!(reason, "spam");
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_room_leave_checked_leaves_after_success() {
        let mut state = State::default();
        state.open(Target::Room(room()));
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Toggle(true));
        state.update(Message::Send);
        let request = match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportRoom { request, .. }) => request,
            other => panic!("unexpected command {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));

        assert!(state.is_done());
        match only(&mut state) {
            Command::Rooms(RoomsCmd::Leave { room: left, .. }) => assert_eq!(left, room()),
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_room_failure_shows_error_and_does_not_leave() {
        let mut state = State::default();
        state.open(Target::Room(room()));
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Toggle(true));
        state.update(Message::Send);
        let request = match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportRoom { request, .. }) => request,
            other => panic!("unexpected command {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert_eq!(state.phase, Phase::Failed { unsupported: false });
        assert!(!state.is_done());
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn report_user_sends_reason() {
        let mut state = State::default();
        state.open(Target::User(bob()));
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Send);
        match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportUser { user, reason, .. }) => {
                assert_eq!(user, bob());
                assert_eq!(reason, "spam");
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_user_ignore_after_success() {
        let mut state = State::default();
        state.open(Target::User(bob()));
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Toggle(true));
        state.update(Message::Send);
        let request = match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportUser { request, .. }) => request,
            other => panic!("unexpected command {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));

        assert!(state.is_done());
        match only(&mut state) {
            Command::Rooms(RoomsCmd::IgnoreUser { user, .. }) => assert_eq!(user, bob()),
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_user_unsupported_message_on_not_found() {
        let mut state = State::default();
        state.open(Target::User(bob()));
        state.update(Message::ReasonChanged("spam".to_owned()));
        state.update(Message::Send);
        let request = match only(&mut state) {
            Command::Rooms(RoomsCmd::ReportUser { request, .. }) => request,
            other => panic!("unexpected command {other:?}"),
        };

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });

        assert_eq!(state.phase, Phase::Failed { unsupported: true });
        assert!(!state.is_done());
    }

    #[test]
    fn report_empty_reason_not_sent_for_room() {
        let mut state = State::default();
        state.open(Target::Room(room()));
        state.update(Message::Toggle(true));
        state.update(Message::Send);
        assert!(state.take_outbox().is_empty());
        assert!(state.missing_reason);
        assert_eq!(state.phase, Phase::Editing);
    }
}
