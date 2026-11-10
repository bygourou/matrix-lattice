//! Modal dialogs (W6). Each dialog has its own module; [`State`] holds them.

pub mod create_room;
pub mod quick_switcher;

use iced::{Element, Task};

/// Screen state: one field per dialog.
#[derive(Debug, Default)]
pub struct State {
    /// The Ctrl+K quick switcher (6.3b).
    pub quick_switcher: quick_switcher::State,
    /// The create-a-room dialog (F44a).
    pub create_room: create_room::State,
}

/// Screen messages: one variant per dialog.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of the quick switcher.
    QuickSwitcher(quick_switcher::Message),
    /// A message of the create-a-room dialog.
    CreateRoom(create_room::Message),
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
        }
    }

    /// Renders the open dialog's body (the app wraps it in a modal).
    pub fn view(&self) -> Element<'_, Message> {
        self.quick_switcher.view().map(Message::QuickSwitcher)
    }
}
