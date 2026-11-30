//! Message dialogs (W11, F15b): forward a message to a room, view its original JSON, and
//! report it. They are opened from the menu of a message (`screens::room::actions`) and shown
//! over the shell by the app, which wraps the body in a modal.
//!
//! The dialogs never talk to the core. `update` queues [`Command`]s, the app sends what
//! [`State::take_outbox`] returns, and the core's answers come back to [`State::on_event`].

pub mod create_poll;
pub mod edit_history;
pub mod end_poll;
pub mod forward;
pub mod help;
pub mod location_picker;
pub mod report;
pub mod share_location;
pub mod source;

use crate::theme::fonts::text;
use iced::Element;
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::timeline::{Poll, TimelineEvt};
use lattice_core::api::{Command, Event, EventId, RoomId, UserId};

use crate::host::{GeoPosition, PositionError};
use crate::t;
use share_location::LiveStart;

pub use crate::message_ref::MessageRef;

/// Which dialog is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Forward,
    Source,
    EditHistory,
    Report,
    CreatePoll,
    EditPoll,
    EndPoll,
    ShareLocation,
    Help,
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
    /// The edit history dialog.
    edit_history: edit_history::State,
    /// The report dialog.
    report: report::State,
    /// The create poll dialog.
    create_poll: create_poll::State,
    /// The end poll dialog.
    end_poll: end_poll::State,
    /// The share location dialog.
    share_location: share_location::State,
    /// The command help dialog's text, built when it opens.
    help: help::Content,
}

/// Screen messages: one variant per dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the forward dialog.
    Forward(forward::Message),
    /// A message of the edit history dialog.
    EditHistory(edit_history::Message),
    /// A message of the report dialog.
    Report(report::Message),
    /// A message of the create poll dialog.
    CreatePoll(create_poll::Message),
    /// A message of the end poll dialog.
    EndPoll(end_poll::Message),
    /// A message of the share location dialog.
    ShareLocation(share_location::Message),
    /// A message of the command help dialog.
    Help(help::Message),
}

impl State {
    /// Opens the command help dialog (`/help`). It has no state of its own.
    pub fn open_help(&mut self) {
        self.close();
        self.help = help::content();
        self.shown = Some(Shown::Help);
    }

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

    /// Opens the edit history dialog for `message`: asks the core for its versions. `twelve_hour`
    /// is the account's clock setting for the times of the versions.
    pub fn open_edit_history(&mut self, message: MessageRef, twelve_hour: bool) {
        self.close();
        self.edit_history.open(message, twelve_hour);
        self.shown = Some(Shown::EditHistory);
    }

    /// Opens the report dialog for `message`, sent by `sender`.
    pub fn open_report(&mut self, message: MessageRef, sender: UserId) {
        self.open_report_target(report::Target::Message { message, sender });
    }

    /// Opens the report dialog for the room `room`: the user can also leave it.
    pub fn open_report_room(&mut self, room: RoomId) {
        self.open_report_target(report::Target::Room(room));
    }

    /// Opens the report dialog for the user `user`: the user can also be ignored.
    pub fn open_report_user(&mut self, user: UserId) {
        self.open_report_target(report::Target::User(user));
    }

    fn open_report_target(&mut self, target: report::Target) {
        self.close();
        self.report.open(target);
        self.shown = Some(Shown::Report);
    }

    /// Opens the create poll dialog, for a new poll in `room` (in the thread `thread` when it is
    /// given).
    pub fn open_create_poll(&mut self, room: RoomId, thread: Option<EventId>) {
        self.close();
        self.create_poll.open(room, thread);
        self.shown = Some(Shown::CreatePoll);
    }

    /// Opens the create poll dialog in edit mode, for the poll `message` the user sent, with
    /// its current content `poll`.
    pub fn open_edit_poll(&mut self, message: &MessageRef, poll: &Poll) {
        self.close();
        self.create_poll.open_edit(message, poll);
        self.shown = Some(Shown::EditPoll);
    }

    /// Opens the end poll dialog for the poll `message` the user sent.
    pub fn open_end_poll(&mut self, message: MessageRef) {
        self.close();
        self.end_poll.open(message);
        self.shown = Some(Shown::EndPoll);
    }

    /// Opens the share location dialog, for a new location in `room` (in the thread `thread`
    /// when it is given).
    pub fn open_share_location(&mut self, room: RoomId, thread: Option<EventId>) {
        self.close();
        self.share_location.open(room, thread);
        self.shown = Some(Shown::ShareLocation);
    }

    /// Sets the tile server of the map of the share location dialog (`config.json`).
    pub fn set_map_tiles(&mut self, tiles: Option<crate::host::MapTiles>) {
        self.share_location.set_map_tiles(tiles);
    }

    /// Applies a core event to the map of the share location dialog: the tiles it asked for. The
    /// task decodes them off the UI thread.
    pub fn on_media(&mut self, event: &Event) -> iced::Task<Message> {
        self.share_location
            .on_media(event)
            .map(Message::ShareLocation)
    }

    /// Closes the shown dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.shown = None;
        self.forward.close();
        self.source.close();
        self.edit_history.close();
        self.report.close();
        self.create_poll.close();
        self.end_poll.close();
        self.share_location.close();
    }

    /// Whether a dialog is shown.
    pub fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether the command help dialog is the one shown: its list takes the keyboard scroll.
    pub fn help_is_open(&self) -> bool {
        matches!(self.shown, Some(Shown::Help))
    }

    /// Applies a core event to the shown dialog. A report or a poll change that was sent closes
    /// its dialog.
    pub fn on_event(&mut self, event: &Event) {
        // A live share answer is kept even when its dialog was closed: the share may be confirmed.
        if let Event::Timeline(TimelineEvt::LiveLocationAnswer { .. }) = event {
            self.share_location.on_event(event);
        }
        match self.shown {
            Some(Shown::Forward) => self.forward.on_event(event),
            Some(Shown::Source) => self.source.on_event(event),
            Some(Shown::EditHistory) => self.edit_history.on_event(event),
            Some(Shown::Report) => {
                self.report.on_event(event);
                if self.report.is_done() {
                    self.close();
                }
            }
            Some(Shown::CreatePoll) | Some(Shown::EditPoll) => {
                self.create_poll.on_event(event);
                if self.create_poll.is_done() {
                    self.close();
                }
            }
            Some(Shown::EndPoll) => {
                self.end_poll.on_event(event);
                if self.end_poll.is_done() {
                    self.close();
                }
            }
            Some(Shown::ShareLocation) => {
                self.share_location.on_event(event);
                if self.share_location.is_done() {
                    self.close();
                }
            }
            Some(Shown::Help) | None => {}
        }
    }

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = self.forward.take_outbox();
        commands.extend(self.source.take_outbox());
        commands.extend(self.edit_history.take_outbox());
        commands.extend(self.report.take_outbox());
        commands.extend(self.create_poll.take_outbox());
        commands.extend(self.end_poll.take_outbox());
        commands.extend(self.share_location.take_outbox());
        commands
    }

    /// The device position the share location dialog wants: the app asks the host once, with the
    /// returned number, and hands the answer back to [`State::on_position`] with it.
    pub fn take_position_request(&mut self) -> Option<u64> {
        self.share_location.take_position_request()
    }

    /// Applies the host's answer to the position ask `ask` of the share location dialog.
    pub fn on_position(&mut self, ask: u64, result: Result<GeoPosition, PositionError>) {
        self.share_location.on_position(ask, result);
    }

    /// The live share the share location dialog started, if the app has not taken it yet.
    pub fn take_live_start(&mut self) -> Option<LiveStart> {
        self.share_location.take_live_start()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Forward(m) => self.forward.update(m),
            Message::EditHistory(m) => self.edit_history.update(m),
            // Cancel closes the dialog: the parent holds which dialog is shown.
            Message::Report(report::Message::Cancel)
            | Message::CreatePoll(create_poll::Message::Cancel)
            | Message::EndPoll(end_poll::Message::Cancel)
            | Message::ShareLocation(share_location::Message::Cancel)
            | Message::Help(help::Message::Close) => self.close(),
            Message::Report(m) => self.report.update(m),
            Message::CreatePoll(m) => self.create_poll.update(m),
            Message::EndPoll(m) => self.end_poll.update(m),
            Message::ShareLocation(m) => self.share_location.update(m),
        }
    }

    /// The title of the shown dialog, empty when none is.
    pub fn title(&self) -> String {
        match self.shown {
            Some(Shown::Forward) => t!("w11-forward-title"),
            Some(Shown::Source) => t!("w11-source-title"),
            Some(Shown::EditHistory) => t!("w11-edit-history-title"),
            Some(Shown::Report) => self.report.title(),
            Some(Shown::CreatePoll) => t!("w11-poll-create-title"),
            Some(Shown::EditPoll) => t!("w11-poll-edit-title"),
            Some(Shown::EndPoll) => t!("w11-poll-end-title"),
            Some(Shown::ShareLocation) => t!("w11-location-share-title"),
            Some(Shown::Help) => t!("w11-slash-help-title"),
            None => String::new(),
        }
    }

    /// Renders the body of the shown dialog (the app wraps it in a modal).
    pub fn view(&self) -> Element<'_, Message> {
        match self.shown {
            Some(Shown::Forward) => self.forward.view().map(Message::Forward),
            Some(Shown::Source) => self.source.view(),
            Some(Shown::EditHistory) => self.edit_history.view().map(Message::EditHistory),
            Some(Shown::Report) => self.report.view().map(Message::Report),
            Some(Shown::CreatePoll) | Some(Shown::EditPoll) => {
                self.create_poll.view().map(Message::CreatePoll)
            }
            Some(Shown::EndPoll) => self.end_poll.view().map(Message::EndPoll),
            Some(Shown::ShareLocation) => self.share_location.view().map(Message::ShareLocation),
            Some(Shown::Help) => help::view(&self.help).map(Message::Help),
            None => text("").into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
    use lattice_core::api::timeline::{PollAnswer, PollKind, TimelineCmd, TimelineEvt};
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
    fn done_closes_the_end_poll_dialog() {
        let mut state = State::default();
        state.open_end_poll(message());
        state.update(Message::EndPoll(end_poll::Message::Confirm));
        let commands = state.take_outbox();
        let request = match &commands[..] {
            [Command::Timeline(TimelineCmd::EndPoll { request, .. })] => *request,
            other => panic!("unexpected commands {other:?}"),
        };
        assert!(state.is_open());
        state.on_event(&Event::Timeline(TimelineEvt::Done { request }));
        assert!(!state.is_open());
    }

    #[test]
    fn edit_poll_dialog_has_its_title_and_closes_when_done() {
        let answer = |text: &str| PollAnswer {
            id: text.to_owned(),
            text: text.to_owned(),
            votes: 0,
        };
        let poll = Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections: 1,
            answers: vec![answer("pizza"), answer("sushi")],
            total_votes: 0,
            own_votes: Vec::new(),
            ended: false,
            edited: false,
        };
        let mut state = State::default();
        state.open_edit_poll(&message(), &poll);
        assert_eq!(state.title(), t!("w11-poll-edit-title"));
        state.update(Message::CreatePoll(create_poll::Message::Send));
        let commands = state.take_outbox();
        let request = match &commands[..] {
            [Command::Timeline(TimelineCmd::EditPoll { request, .. })] => *request,
            other => panic!("unexpected commands {other:?}"),
        };
        state.on_event(&Event::Timeline(TimelineEvt::Done { request }));
        assert!(!state.is_open());
    }

    #[test]
    fn help_close_closes_dialog() {
        let mut state = State::default();
        state.open_help();
        assert!(state.is_open());
        assert!(state.help_is_open());
        state.update(Message::Help(help::Message::Close));
        assert!(!state.is_open());
    }

    #[test]
    fn create_poll_cancel_closes_the_dialog() {
        let mut state = State::default();
        state.open_create_poll(RoomId::from("!room:example.org"), None);
        assert_eq!(state.title(), t!("w11-poll-create-title"));
        state.update(Message::CreatePoll(create_poll::Message::Cancel));
        assert!(!state.is_open());
    }

    #[test]
    fn share_location_cancel_closes_the_dialog() {
        let mut state = State::default();
        state.open_share_location(RoomId::from("!room:example.org"), None);
        assert_eq!(state.title(), t!("w11-location-share-title"));
        state.update(Message::ShareLocation(share_location::Message::Cancel));
        assert!(!state.is_open());
    }

    #[test]
    fn shared_location_closes_the_dialog() {
        let mut state = State::default();
        state.open_share_location(RoomId::from("!room:example.org"), None);
        state.update(Message::ShareLocation(
            share_location::Message::PlaceChanged("1, 2".to_owned()),
        ));
        state.update(Message::ShareLocation(share_location::Message::Send));
        let commands = state.take_outbox();
        let request = match &commands[..] {
            [Command::Timeline(TimelineCmd::SendLocation { request, .. })] => *request,
            other => panic!("unexpected commands {other:?}"),
        };
        state.on_event(&Event::Timeline(TimelineEvt::Queued {
            request,
            room: RoomId::from("!room:example.org"),
        }));
        assert!(!state.is_open());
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

    #[test]
    fn report_room_dialog_has_its_title_and_closes_when_done() {
        let mut state = State::default();
        state.open_report_room(RoomId::from("!spam:example.org"));
        assert_eq!(state.title(), t!("w11-report-room-title"));
        state.update(Message::Report(report::Message::ReasonChanged(
            "spam".to_owned(),
        )));
        send_report(&mut state);
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::ReportRoom { request, .. })] => *request,
            other => panic!("unexpected commands {other:?}"),
        };
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        assert!(!state.is_open());
    }

    #[test]
    fn report_user_dialog_has_its_title_and_stays_open_on_failure() {
        let mut state = State::default();
        state.open_report_user(UserId::from("@bob:example.org"));
        assert_eq!(state.title(), t!("w11-report-user-title"));
        state.update(Message::Report(report::Message::ReasonChanged(
            "spam".to_owned(),
        )));
        send_report(&mut state);
        let request = match state.take_outbox().as_slice() {
            [Command::Rooms(RoomsCmd::ReportUser { request, .. })] => *request,
            other => panic!("unexpected commands {other:?}"),
        };
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::NotFound,
        });
        assert!(state.is_open());
    }
}
