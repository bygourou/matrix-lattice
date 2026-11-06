//! Tile actions (W6): the hover action bar and the context menu of a timeline event.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.4c1 fills it in. The room
//! view (6.4a) wraps each event tile with `decorate`, shows `overlay` over the room, and
//! merges `take_outbox` / `take_intents` into its own: keep these signatures.

use iced::Element;
use lattice_core::api::timeline::{EventItem, EventKey};
use lattice_core::api::{Command, RoomId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions};

/// Action state: the open context menu and the pending confirmation.
#[derive(Debug, Default)]
pub struct State;

/// Action messages.
#[derive(Debug, Clone)]
pub enum Message {}

/// What an action asks the app to do (the room view forwards these as its own intents).
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Reply to the event.
    Reply(EventKey),
    /// Edit the event.
    Edit(EventKey),
}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {}
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        Vec::new()
    }

    /// Takes what the actions ask the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// Wraps the tile of `event` in `room` with the hover action bar and the context menu.
    pub fn decorate<'a>(
        &'a self,
        _room: &'a RoomId,
        _event: &'a EventItem,
        tile: Element<'a, app::Message>,
        _ext: &'a Extensions,
        _ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        tile
    }

    /// A dialog to show over the room (the remove confirmation), if any.
    pub fn overlay(&self) -> Option<Element<'_, app::Message>> {
        None
    }
}
