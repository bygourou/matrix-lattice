//! Room list panel (W6).
//!
//! Interface used by `app.rs` (keep these signatures): the app feeds the room list stream
//! (`ListKey::RoomList`) to [`State::on_diff`], core events to [`State::on_event`], calls
//! [`State::init`] when the shell is entered, subscribes to [`State::subscription`], and
//! sends what [`State::take_outbox`] returns after each update.
//!
//! The rows are a plain [`virtual_list`]. One row is selected at a time (kept by room ID, so
//! a diff that moves it keeps it selected); Alt+ArrowUp and Alt+ArrowDown move the selection.

mod row;
mod time;

use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Element, Subscription, Task};
use lattice_core::api::rooms::{RoomListQuery, RoomSummary, RoomsCmd};
use lattice_core::api::{Command, Event, ListDiff, RoomId};

use crate::widgets::virtual_list::{self, State as ListState};

/// How many rows before the end of the list the viewport may be when more rooms are asked.
const LOAD_MORE_MARGIN: usize = 20;

/// Screen state.
#[derive(Debug)]
pub struct State {
    /// The rooms, in the order the core sends them.
    list: ListState<RoomSummary>,
    /// The selected room, by ID; `None` when nothing is selected.
    selected: Option<RoomId>,
    /// The query the list starts with (see [`State::init`]).
    query: RoomListQuery,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The list length when more rooms were last asked for; `None` before the first request.
    load_more_len: Option<usize>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            list: ListState::new(Vec::new()),
            selected: None,
            query: RoomListQuery::default(),
            outbox: Vec::new(),
            load_more_len: None,
        }
    }
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the list (scroll, row measures).
    List(virtual_list::Message),
    /// A row was clicked: selects its room.
    Open(RoomId),
    /// Selects the row above the selected one (the first row when nothing is selected).
    SelectPrevious,
    /// Selects the row below the selected one (the first row when nothing is selected).
    SelectNext,
}

/// What the room list asks the app to do: the compose menu's entries, whose dialogs are 6.10a.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// "Start new chat" (start DM / invite dialog).
    StartChat,
    /// "New room" (create room dialog).
    NewRoom,
    /// "Explore public rooms" (room directory).
    ExploreRooms,
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::List(message) => {
                let task = self.list.update(message).map(Message::List);
                self.request_more_if_near_end();
                task
            }
            Message::Open(room) => {
                self.selected = Some(room);
                Task::none()
            }
            Message::SelectPrevious => self.move_selection(false),
            Message::SelectNext => self.move_selection(true),
        }
    }

    /// Queues the commands that start the list (its first query) and clears the selection and
    /// the load-more mark. The app calls it when the shell is entered, again for each session.
    pub fn init(&mut self) {
        self.selected = None;
        self.load_more_len = None;
        self.outbox.push(Command::Rooms(RoomsCmd::SetRoomListQuery(
            self.query.clone(),
        )));
    }

    /// Keyboard shortcuts of the list. The app subscribes to it while the shell is shown.
    pub fn subscription(&self) -> Subscription<Message> {
        iced::event::listen_with(shortcut)
    }

    /// Applies one diff of the room list stream. A reset or a clear starts the list again, so
    /// the next load-more request is allowed.
    pub fn on_diff(&mut self, diff: ListDiff<RoomSummary>) -> Task<Message> {
        if matches!(diff, ListDiff::Reset(_) | ListDiff::Clear) {
            self.load_more_len = None;
        }
        self.list.apply_diff_task(diff).map(Message::List)
    }

    /// Applies a core event. The room list changes only through its stream for now.
    pub fn on_event(&mut self, _event: &Event) {}

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the room list asks the app to do (compose menu). Stub until 6.3a2.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// The selected room, `None` when nothing is selected. The app opens it in the room view.
    pub fn selected(&self) -> Option<&RoomId> {
        self.selected.as_ref()
    }

    /// The rooms loaded so far, in list order (the quick switcher searches them).
    pub fn rooms(&self) -> &[RoomSummary] {
        self.list.items()
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        let now = time::now_ms();
        let selected = self.selected.as_ref();
        virtual_list::virtual_list(
            &self.list,
            move |room| {
                let on_press = Message::Open(room.id.clone());
                row::view(room, selected == Some(&room.id), now, on_press)
            },
            Message::List,
        )
    }

    /// Index of the selected row, `None` when nothing is selected or the selected room left
    /// the list.
    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.list
            .items()
            .iter()
            .position(|room| &room.id == selected)
    }

    /// Moves the selection one row down (`forward`) or up, clamped to the list, and scrolls
    /// the new row into view. Nothing selected goes to the first row. An empty list is left
    /// alone.
    fn move_selection(&mut self, forward: bool) -> Task<Message> {
        let len = self.list.items().len();
        if len == 0 {
            return Task::none();
        }
        let next = match (self.selected_index(), forward) {
            (None, _) => 0,
            (Some(index), true) => (index + 1).min(len - 1),
            (Some(index), false) => index.saturating_sub(1),
        };
        self.selected = self.list.items().get(next).map(|room| room.id.clone());
        self.list.scroll_to(next).map(Message::List)
    }

    /// Asks the core for more rooms when the viewport is near the end of the list. One request
    /// per list length: the next one waits until the list has grown.
    fn request_more_if_near_end(&mut self) {
        let len = self.list.items().len();
        let visible_end = self.list.visible_range().end;
        if wants_more(visible_end, len, self.load_more_len) {
            self.outbox.push(Command::Rooms(RoomsCmd::LoadMoreRooms));
            self.load_more_len = Some(len);
        }
    }
}

/// Whether to ask for more rooms: the list is not empty, its visible rows end within
/// [`LOAD_MORE_MARGIN`] of its end, and no request was made for this length (`last`).
fn wants_more(visible_end: usize, len: usize, last: Option<usize>) -> bool {
    len > 0 && visible_end + LOAD_MORE_MARGIN >= len && last != Some(len)
}

/// The subscription's handler: Alt+ArrowUp and Alt+ArrowDown, unless a widget already took
/// the key press.
fn shortcut(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    if !matches!(status, iced::event::Status::Ignored) {
        return None;
    }
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            shortcut_message(&key, modifiers)
        }
        _ => None,
    }
}

/// The message of a key press: Alt with ArrowUp or ArrowDown selects a row, anything else
/// means nothing.
fn shortcut_message(key: &Key, modifiers: Modifiers) -> Option<Message> {
    if !modifiers.alt() {
        return None;
    }
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::SelectPrevious),
        Key::Named(Named::ArrowDown) => Some(Message::SelectNext),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::rooms::Membership;

    use super::*;

    /// A joined room with the given ID.
    fn room(id: &str) -> RoomSummary {
        RoomSummary {
            id: RoomId::from(id),
            name: id.to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            membership: Membership::Joined,
        }
    }

    /// A state holding the rooms `ids`, in that order.
    fn with_rooms(ids: &[&str]) -> State {
        let mut state = State::default();
        let rooms = ids.iter().map(|id| room(id)).collect();
        let _task = state.on_diff(ListDiff::Reset(rooms));
        state
    }

    /// The ID of the selected room, as text.
    fn selected(state: &State) -> Option<&str> {
        state.selected.as_ref().map(RoomId::as_str)
    }

    #[test]
    fn init_queues_the_room_list_query() {
        let mut state = State::default();
        state.init();
        let outbox = state.take_outbox();
        assert_eq!(
            outbox,
            [Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            ))]
        );
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn diffs_fill_the_list_in_order() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.on_diff(ListDiff::PushBack(room("!c:x")));
        let ids: Vec<&str> = state.list.items().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["!a:x", "!b:x", "!c:x"]);
    }

    #[test]
    fn select_next_from_nothing_selects_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn select_previous_from_nothing_selects_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn selection_moves_down_and_stops_at_the_last_row() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!b:x"));
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!b:x"));
    }

    #[test]
    fn selection_moves_up_and_stops_at_the_first_row() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!b:x"));
        let _task = state.update(Message::SelectPrevious);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), Some("!a:x"));
    }

    #[test]
    fn selection_on_an_empty_list_stays_empty() {
        let mut state = State::default();
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectPrevious);
        assert_eq!(selected(&state), None);
    }

    #[test]
    fn selection_follows_its_room_through_a_diff() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.update(Message::SelectNext);
        // A room arrives above the selected one: the selection stays on "!b:x".
        let _task = state.on_diff(ListDiff::Insert {
            index: 0,
            value: room("!new:x"),
        });
        assert_eq!(selected(&state), Some("!b:x"));
        assert_eq!(state.selected_index(), Some(2));
    }

    #[test]
    fn selection_of_a_room_that_left_the_list_is_none() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::SelectNext);
        let _task = state.on_diff(ListDiff::Clear);
        assert_eq!(state.selected_index(), None);
        let _task = state.on_diff(ListDiff::Append(vec![room("!c:x")]));
        let _task = state.update(Message::SelectNext);
        assert_eq!(selected(&state), Some("!c:x"));
    }

    #[test]
    fn open_sets_selected() {
        let mut state = with_rooms(&["!a:x", "!b:x"]);
        let _task = state.update(Message::Open(RoomId::from("!b:x")));
        assert_eq!(selected(&state), Some("!b:x"));
    }

    #[test]
    fn load_more_queued_once_near_end() {
        assert!(wants_more(3, 3, None));
        assert!(wants_more(1, 21, None));
        assert!(!wants_more(0, 100, None));
        assert!(!wants_more(3, 3, Some(3)));
        assert!(wants_more(3, 3, Some(2)));
        assert!(!wants_more(3, 0, None));

        // A short list: every row is visible, so the first pass asks and the next one does not.
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        state.request_more_if_near_end();
        state.request_more_if_near_end();
        let outbox = state.take_outbox();
        assert_eq!(outbox, [Command::Rooms(RoomsCmd::LoadMoreRooms)]);

        // Once the list has grown, the next request is allowed.
        let _task = state.on_diff(ListDiff::Append(vec![room("!d:x")]));
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::LoadMoreRooms)]
        );
    }

    #[test]
    fn init_clears_selection_and_load_more() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        let _task = state.update(Message::SelectNext);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        state.init();
        assert_eq!(selected(&state), None);
        assert_eq!(state.load_more_len, None);
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::SetRoomListQuery(
                RoomListQuery::default()
            ))]
        );
    }

    #[test]
    fn reset_diff_allows_load_more_again() {
        let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
        state.request_more_if_near_end();
        let _ = state.take_outbox();
        state.request_more_if_near_end();
        assert!(state.take_outbox().is_empty());
        let _task = state.on_diff(ListDiff::Reset(vec![
            room("!a:x"),
            room("!b:x"),
            room("!c:x"),
        ]));
        state.request_more_if_near_end();
        assert_eq!(
            state.take_outbox(),
            [Command::Rooms(RoomsCmd::LoadMoreRooms)]
        );
    }

    #[test]
    fn alt_arrows_are_the_list_shortcuts() {
        let alt = Modifiers::ALT;
        assert!(matches!(
            shortcut_message(&Key::Named(Named::ArrowUp), alt),
            Some(Message::SelectPrevious)
        ));
        assert!(matches!(
            shortcut_message(&Key::Named(Named::ArrowDown), alt),
            Some(Message::SelectNext)
        ));
        assert!(shortcut_message(&Key::Named(Named::ArrowDown), Modifiers::empty()).is_none());
        assert!(shortcut_message(&Key::Named(Named::Enter), alt).is_none());
    }
}
