//! Native mods (features tab, mod UIs) (W10).

use iced::widget::Column;
use iced::{Element, Task};
use lattice_core::api::{Command, Event, EventId, RoomId};

/// Screen state.
#[derive(Debug, Default)]
pub struct State;

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {}

/// What the mods ask the app to do (drained by the app after each update).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Opens a room (pinned room button).
    OpenRoom(RoomId),
    /// Opens a room scrolled to an event (saved message, subscription match).
    JumpToEvent {
        /// Room holding the event.
        room: RoomId,
        /// Event to show.
        event: EventId,
    },
}

impl State {
    /// Called when the shell is entered (after login): asks the core for the mods' state.
    pub fn init(&mut self) {}

    /// Reads every core event; the mods keep what they need (features, room names, …).
    pub fn on_event(&mut self, event: &Event) {
        let _ = event;
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        Vec::new()
    }

    /// Takes what the mods ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {}
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        Column::new().into()
    }
}
