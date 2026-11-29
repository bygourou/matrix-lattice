//! Forward dialog (W11, F15b): sends a copy of a message to a room the user has joined, as
//! element-web's forward dialog does. Each room has its own send button and its own progress
//! (sending, sent, failed); the search field filters the rooms by name.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::timeline::{TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use super::MessageRef;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::error_text::error_text;
use crate::widgets::scroll;
use crate::widgets::spinner;
use crate::widgets::text_field::text_field;

/// Side of the spinner shown while a copy is sent, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Dialog state.
#[derive(Debug, Default)]
pub struct State {
    /// The message forwarded, `None` while the dialog is closed.
    message: Option<MessageRef>,
    /// The rooms the copy can go to: joined rooms, spaces left out.
    rooms: Vec<RoomSummary>,
    /// The text typed in the search field.
    query: String,
    /// The rooms a copy was sent to, with where each copy stands.
    progress: Vec<(RoomId, Progress)>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
}

/// Where the copy to one room stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    /// Sent, the core's answer awaited.
    Sending(RequestId),
    /// The core received the copy.
    Sent,
    /// The core failed to send the copy.
    Failed,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user typed in the search field.
    QueryChanged(String),
    /// The send button of a room was pressed.
    Send(RoomId),
}

impl State {
    /// Opens the dialog for `message`; `rooms` is the room list (spaces and rooms not joined
    /// are left out).
    pub fn open(&mut self, message: MessageRef, rooms: &[RoomSummary]) {
        self.reset();
        self.rooms = rooms
            .iter()
            .filter(|room| !room.is_space && room.membership == Membership::Joined)
            .cloned()
            .collect();
        self.message = Some(message);
    }

    /// Closes the dialog. Commands already queued are still sent.
    pub fn close(&mut self) {
        self.reset();
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.message.is_some()
    }

    /// Applies a core event: the answers to the copies sent.
    pub fn on_event(&mut self, event: &Event) {
        if self.message.is_none() {
            return;
        }
        match event {
            Event::Timeline(TimelineEvt::Forwarded { request, .. }) => {
                if let Some(progress) = self.progress_of(*request) {
                    *progress = Progress::Sent;
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } => {
                if let Some(progress) = self.progress_of(*request) {
                    *progress = Progress::Failed;
                }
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
            Message::QueryChanged(query) => self.query = query,
            Message::Send(room) => self.send(room),
        }
    }

    /// Renders the dialog body: the search field and the rooms.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;

        let placeholder = t!("w11-forward-filter-placeholder");
        let field = text_field(None, &self.query, &placeholder, Message::QueryChanged);

        let rooms = self.shown_rooms();
        let mut list = column![].spacing(tokens.space.x2);
        for room in &rooms {
            list = list.push(row_view(room, self.progress_for(&room.id)));
        }
        if rooms.is_empty() {
            list = list.push(
                text(t!("w11-forward-no-results"))
                    .size(tokens.font.size_root)
                    .color(colors.text_secondary),
            );
        }

        column![
            Element::from(field),
            scroll::vertical(list).width(Length::Fill)
        ]
        .spacing(tokens.space.x3)
        .into()
    }

    /// Clears the dialog: the message, the search and the progress of the copies.
    fn reset(&mut self) {
        self.message = None;
        self.rooms.clear();
        self.query.clear();
        self.progress.clear();
    }

    /// Queues the copy to `to`, unless one is being sent there.
    fn send(&mut self, to: RoomId) {
        if matches!(self.progress_for(&to), Some(Progress::Sending(_))) {
            return;
        }
        let Some(message) = self.message.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Timeline(TimelineCmd::Forward {
            request,
            room: message.room,
            thread: message.thread,
            event: message.event,
            to: to.clone(),
        }));
        let progress = Progress::Sending(request);
        match self.progress.iter_mut().find(|(room, _)| room == &to) {
            Some((_, current)) => *current = progress,
            None => self.progress.push((to, progress)),
        }
    }

    /// The progress of the copy to `room`, `None` when none was sent there.
    fn progress_for(&self, room: &RoomId) -> Option<Progress> {
        self.progress
            .iter()
            .find(|(id, _)| id == room)
            .map(|(_, progress)| *progress)
    }

    /// The progress entry of the copy that waits for `request`.
    fn progress_of(&mut self, request: RequestId) -> Option<&mut Progress> {
        self.progress
            .iter_mut()
            .map(|(_, progress)| progress)
            .find(|progress| **progress == Progress::Sending(request))
    }

    /// The rooms whose name contains the query (case-insensitive), in the room list order.
    fn shown_rooms(&self) -> Vec<&RoomSummary> {
        let term = self.query.trim().to_lowercase();
        self.rooms
            .iter()
            .filter(|room| room.name.to_lowercase().contains(&term))
            .collect()
    }
}

/// The name of a room as the list shows it: masked in the streamer mode.
fn shown_room_name(name: &str) -> String {
    streamer::name(name).into_owned()
}

/// One room row: avatar, name, and what the send button became.
fn row_view<'a>(room: &RoomSummary, progress: Option<Progress>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let spacing = tokens.space.x2;

    let avatar = Avatar::new(room.id.as_str(), Some(&room.name))
        .mxc(room.avatar.as_ref())
        .view();
    let name = text(shown_room_name(&room.name))
        .size(tokens.font.size_root)
        .color(colors.text_primary)
        .width(Length::Fill);
    let send = Message::Send(room.id.clone());
    let status: Element<'a, Message> = match progress {
        None => button::primary(&t!("w11-forward-send"), Some(send)).into(),
        Some(Progress::Sending(_)) => row![
            spinner::spinner_static(SPINNER_SIZE),
            text(t!("w11-forward-sending")).color(colors.text_secondary),
        ]
        .spacing(spacing)
        .align_y(Vertical::Center)
        .into(),
        Some(Progress::Sent) => text(t!("w11-forward-sent"))
            .color(colors.text_secondary)
            .into(),
        Some(Progress::Failed) => row![
            error_text(t!("w11-forward-failed")),
            button::secondary(&t!("w11-forward-send"), Some(send)),
        ]
        .spacing(spacing)
        .align_y(Vertical::Center)
        .into(),
    };
    row![avatar, name, status]
        .spacing(spacing)
        .align_y(Vertical::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, EventId};

    use super::*;

    fn room(id: &str, name: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: name.to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: true,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership: Membership::Joined,
        }
    }

    fn message() -> MessageRef {
        MessageRef {
            room: RoomId::from("!from:example.org"),
            event: EventId::from("$msg"),
            thread: None,
        }
    }

    fn open_with_rooms() -> State {
        let mut state = State::default();
        state.open(
            message(),
            &[
                room("!design:example.org", "Design"),
                room("!dev:example.org", "Dev"),
            ],
        );
        state
    }

    /// The forward command of the outbox: its request and its target.
    fn forward_of(state: &mut State) -> (RequestId, RoomId) {
        let commands = state.take_outbox();
        assert_eq!(commands.len(), 1, "one command expected: {commands:?}");
        match &commands[0] {
            Command::Timeline(TimelineCmd::Forward {
                request, to, room, ..
            }) => {
                assert_eq!(room, &RoomId::from("!from:example.org"));
                (*request, to.clone())
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    #[test]
    fn forward_send_marks_row_sent() {
        let mut state = open_with_rooms();
        state.update(Message::Send(RoomId::from("!design:example.org")));
        let (request, to) = forward_of(&mut state);
        assert_eq!(to, RoomId::from("!design:example.org"));

        state.on_event(&Event::Timeline(TimelineEvt::Forwarded {
            request,
            to: to.clone(),
        }));

        assert_eq!(state.progress_for(&to), Some(Progress::Sent));
    }

    #[test]
    fn forward_of_thread_reply_sends_the_thread_root() {
        let mut state = State::default();
        let thread = MessageRef {
            thread: Some(EventId::from("$root")),
            ..message()
        };
        state.open(thread, &[room("!design:example.org", "Design")]);
        state.update(Message::Send(RoomId::from("!design:example.org")));
        let commands = state.take_outbox();
        match commands.as_slice() {
            [Command::Timeline(TimelineCmd::Forward { thread, event, .. })] => {
                assert_eq!(thread, &Some(EventId::from("$root")));
                assert_eq!(event, &EventId::from("$msg"));
            }
            other => panic!("one forward expected: {other:?}"),
        }
    }

    #[test]
    fn forward_failed_marks_row_failed() {
        let mut state = open_with_rooms();
        state.update(Message::Send(RoomId::from("!dev:example.org")));
        let (request, to) = forward_of(&mut state);

        state.on_event(&Event::Error {
            area: Area::Timeline,
            request: Some(request),
            kind: ErrorKind::Network,
        });

        assert_eq!(state.progress_for(&to), Some(Progress::Failed));
    }

    #[test]
    fn forward_search_filters_rooms() {
        let mut state = open_with_rooms();
        state.update(Message::QueryChanged("DES".to_owned()));
        let names: Vec<&str> = state
            .shown_rooms()
            .iter()
            .map(|room| room.name.as_str())
            .collect();
        assert_eq!(names, vec!["Design"]);
    }

    #[test]
    fn forward_skips_rooms_not_joined_and_spaces() {
        let mut invited = room("!invited:example.org", "Invited");
        invited.membership = Membership::Invited;
        let space = RoomSummary {
            is_space: true,
            ..room("!space:example.org", "Space")
        };
        let mut state = State::default();
        state.open(message(), &[invited, space, room("!ok:example.org", "Ok")]);
        assert_eq!(state.shown_rooms().len(), 1);
    }

    #[test]
    fn sending_twice_queues_one_copy() {
        let mut state = open_with_rooms();
        state.update(Message::Send(RoomId::from("!dev:example.org")));
        state.update(Message::Send(RoomId::from("!dev:example.org")));
        assert_eq!(state.take_outbox().len(), 1);
    }

    #[test]
    fn answers_after_close_are_ignored() {
        let mut state = open_with_rooms();
        state.update(Message::Send(RoomId::from("!dev:example.org")));
        let (request, to) = forward_of(&mut state);
        state.close();
        state.on_event(&Event::Timeline(TimelineEvt::Forwarded { request, to }));
        assert!(!state.is_open());
        assert!(state.progress.is_empty());
    }

    #[test]
    fn room_names_are_masked_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        set_streamer_mode(false);
        assert_eq!(shown_room_name("Design"), "Design");
        set_streamer_mode(true);
        assert_eq!(shown_room_name("Design"), streamer::MASK);
        set_streamer_mode(false);
    }
}
