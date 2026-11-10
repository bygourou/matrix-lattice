//! Modal dialogs (W6). Each dialog has its own module; [`State`] holds them.

pub mod create_room;
pub mod explore_rooms;
pub mod quick_switcher;
pub mod start_dm;

use iced::{Element, Task};

/// Screen state: one field per dialog.
#[derive(Debug, Default)]
pub struct State {
    /// The Ctrl+K quick switcher (6.3b).
    pub quick_switcher: quick_switcher::State,
    /// The create-a-room dialog (F44a).
    pub create_room: create_room::State,
    /// The start-chat dialog (F44b).
    pub start_dm: start_dm::State,
    /// The explore-rooms dialog (F44c).
    pub explore_rooms: explore_rooms::State,
}

/// Screen messages: one variant per dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the quick switcher.
    QuickSwitcher(quick_switcher::Message),
    /// A message of the create-a-room dialog.
    CreateRoom(create_room::Message),
    /// A message of the start-chat dialog.
    StartDm(start_dm::Message),
    /// A message of the explore-rooms dialog.
    ExploreRooms(explore_rooms::Message),
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QuickSwitcher(m) => self.quick_switcher.update(m).map(Message::QuickSwitcher),
            Message::CreateRoom(m) => {
                self.create_room.update(m);
                Task::none()
            }
            Message::StartDm(m) => self.start_dm.update(m).map(Message::StartDm),
            Message::ExploreRooms(m) => self.explore_rooms.update(m).map(Message::ExploreRooms),
        }
    }

    /// Renders the open dialog's body (the app wraps it in a modal).
    pub fn view(&self) -> Element<'_, Message> {
        self.quick_switcher.view().map(Message::QuickSwitcher)
    }
}
