//! Quick switcher (W6, 6.3b): the Ctrl+K "spotlight" dialog searching rooms, people and
//! public rooms.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.3b fills it in. `app.rs`
//! is wired against these signatures: keep them.

use iced::widget::Column;
use iced::{Element, Task};
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::{Command, Event, RoomId};

/// Dialog state.
#[derive(Debug, Default)]
pub struct State;

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Open this room (selected in the room list).
    OpenRoom(RoomId),
    /// Closed without a choice (Escape).
    Closed,
}

impl State {
    /// Opens the dialog with an empty query; `rooms` is the room list to search locally.
    pub fn open(&mut self, _rooms: &[RoomSummary]) {}

    /// Closes the dialog without an outcome (the app's modal was dismissed).
    pub fn close(&mut self) {}

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        false
    }

    /// Applies a core event (user search and directory results, joined rooms, DMs).
    pub fn on_event(&mut self, _event: &Event) {}

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        Vec::new()
    }

    /// Takes the outcome once the dialog is done.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        None
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {}
    }

    /// Renders the dialog body (search field and results).
    pub fn view(&self) -> Element<'_, Message> {
        Column::new().into()
    }
}
