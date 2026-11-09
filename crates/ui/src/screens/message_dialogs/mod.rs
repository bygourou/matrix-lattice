//! Message dialogs (W11, F15b): forward a message to a room, view its original JSON, and
//! report it. They are opened from the menu of a message (`screens::room::actions`) and shown
//! over the shell by the app, which wraps the body in a modal.
//!
//! The dialogs never talk to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].

pub mod forward;
pub mod report;
pub mod source;

use iced::Element;
use iced::widget::text;
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::{Command, Event, EventId, RoomId, UserId};

use crate::t;

/// The message a dialog is about: its room and its event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRef {
    /// The room of the message.
    pub room: RoomId,
    /// The message (a remote event).
    pub event: EventId,
    /// The thread root when the message is a thread reply; `None` = the main timeline.
    pub thread: Option<EventId>,
}

/// Which dialog is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Forward,
    Source,
    Report,
}

/// Screen state: the shown dialog, and the state of each dialog.
#[derive(Debug, Default)]
pub struct State {
    /// The dialog shown, `None` when none is.
    shown: Option<Shown>,
    /// The forward dialog.
    forward: forward::State,
    /// The source dialog.
    source: source::State,
    /// The report dialog.
    report: report::State,
}

/// Screen messages: one variant per dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the forward dialog.
    Forward(forward::Message),
    /// A message of the report dialog.
    Report(report::Message),
}

impl State {
    /// Opens the forward dialog for `message`, to one of `rooms` (the joined rooms are kept).
    pub fn open_forward(&mut self, message: MessageRef, rooms: &[RoomSummary]) {
        self.close();
        self.forward.open(message, rooms);
        self.shown = Some(Shown::Forward);
    }

    /// Opens the source dialog for `message`: asks the core for its JSON.
    pub fn open_source(&mut self, message: MessageRef) {
        self.close();
        self.source.open(message);
        self.shown = Some(Shown::Source);
    }

    /// Opens the report dialog for `message`, sent by `sender`.
    pub fn open_report(&mut self, message: MessageRef, sender: UserId) {
        self.close();
        self.report.open(message, sender);
        self.shown = Some(Shown::Report);
    }

    /// Closes the shown dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.shown = None;
        self.forward.close();
        self.source.close();
        self.report.close();
    }

    /// Whether a dialog is shown.
    pub fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Applies a core event to the shown dialog. A report that was sent closes its dialog.
    pub fn on_event(&mut self, event: &Event) {
        match self.shown {
            Some(Shown::Forward) => self.forward.on_event(event),
            Some(Shown::Source) => self.source.on_event(event),
            Some(Shown::Report) => {
                self.report.on_event(event);
                if self.report.is_done() {
                    self.close();
                }
            }
            None => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = self.forward.take_outbox();
        commands.extend(self.source.take_outbox());
        commands.extend(self.report.take_outbox());
        commands
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Forward(m) => self.forward.update(m),
            // Cancel closes the dialog: the parent holds which dialog is shown.
            Message::Report(report::Message::Cancel) => self.close(),
            Message::Report(m) => self.report.update(m),
        }
    }

    /// The title of the shown dialog, empty when none is.
    pub fn title(&self) -> String {
        match self.shown {
            Some(Shown::Forward) => t!("w11-forward-title"),
            Some(Shown::Source) => t!("w11-source-title"),
            Some(Shown::Report) => t!("w11-report-title"),
            None => String::new(),
        }
    }

    /// Renders the body of the shown dialog (the app wraps it in a modal).
    pub fn view(&self) -> Element<'_, Message> {
        match self.shown {
            Some(Shown::Forward) => self.forward.view().map(Message::Forward),
            Some(Shown::Source) => self.source.view(),
            Some(Shown::Report) => self.report.view().map(Message::Report),
            None => text("").into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::RoomsEvt;
    use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
    use lattice_core::api::{Area, ErrorKind, RequestId};

    use super::*;

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!from:example.org"),
            event: EventId::from("$msg"),
            thread: None,
        }
    }

    fn type_reason(state: &mut State, reason: &str) {
        state.update(Message::Report(report::Message::ReasonChanged(
            reason.to_owned(),
        )));
    }

    fn send_report(state: &mut State) {
        state.update(Message::Report(report::Message::Send));
    }

    /// The request of the single command in `state`'s outbox.
    fn sent_request(state: &mut State) -> RequestId {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::Report { request, .. })
            | Command::Timeline(TimelineCmd::GetEventSource { request, .. }) => *request,
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn report_error_stays_open() {
        let mut state = State::default();
        state.open_report(message(), UserId::from("@bob:example.org"));
        type_reason(&mut state, "spam");
        send_report(&mut state);
        let request = sent_request(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert!(state.is_open());
        assert!(!state.report.is_done());
    }

    #[test]
    fn reported_closes_the_report_dialog() {
        let mut state = State::default();
        state.open_report(message(), UserId::from("@bob:example.org"));
        type_reason(&mut state, "spam");
        send_report(&mut state);
        let request = sent_request(&mut state);

        state.on_event(&Event::Timeline(TimelineEvt::Reported { request }));

        assert!(!state.is_open());
    }

    #[test]
    fn cancel_closes_the_shown_dialog() {
        let mut state = State::default();
        state.open_report(message(), UserId::from("@bob:example.org"));
        state.update(Message::Report(report::Message::Cancel));
        assert!(!state.is_open());
    }

    #[test]
    fn opening_a_dialog_drops_the_other_one() {
        let mut state = State::default();
        state.open_source(message());
        let _ = sent_request(&mut state);
        state.open_forward(message(), &[]);
        assert!(state.is_open());
        assert!(!state.source.is_open());
        assert_eq!(state.title(), t!("w11-forward-title"));
    }

    #[test]
    fn unrelated_events_do_not_close_the_dialog() {
        let mut state = State::default();
        state.open_source(message());
        let _ = sent_request(&mut state);
        state.on_event(&Event::Rooms(RoomsEvt::Joined {
            request: RequestId::next(),
            room: RoomId::from("!x:example.org"),
        }));
        assert!(state.is_open());
    }
}
