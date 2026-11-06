//! Room view (W6): header, timeline, jump-to-bottom, typing indicator, invite / join screen.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.4a fills it in. The
//! signatures of the `pub fn`s, `Message`, `Intent` and the submodules are the contract with
//! `app.rs` and the tile tasks (6.4b*, 6.4c*): keep them.

pub mod actions;
pub mod tiles;

use iced::widget::Column;
use iced::{Element, Subscription, Task};
use lattice_core::api::rooms::RoomSummary;
use lattice_core::api::timeline::{EventKey, TimelineItem};
use lattice_core::api::{Command, Event, ListDiff, RoomId};

use crate::app;
use crate::extensions::{ExtCtx, Extensions};

/// Screen state.
#[derive(Debug, Default)]
pub struct State {
    /// The tiles of the timeline (6.4b2).
    pub tiles: tiles::State,
    /// The tile actions: hover bar and context menu (6.4c1).
    pub actions: actions::State,
}

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// A message of a tile (6.4b2).
    Tile(tiles::Message),
    /// A message of the tile actions (6.4c1).
    Action(actions::Message),
}

/// What the room view asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// Open or close the right panel (the header's room info button).
    ToggleRightPanel,
    /// Files were dropped on the room: upload them (the upload dialog is 6.5b).
    UploadFiles(Vec<std::path::PathBuf>),
    /// Reply to an event (the composer is 6.5a).
    Reply(EventKey),
    /// Edit one of the user's events (the composer is 6.5a).
    Edit(EventKey),
}

impl State {
    /// Opens `room`: clears the previous room's timeline and queues the commands it needs.
    pub fn open(&mut self, _room: RoomSummary) {}

    /// Closes the open room (logout, room left).
    pub fn close(&mut self) {}

    /// The open room, `None` when no room is open.
    pub fn current(&self) -> Option<&RoomId> {
        None
    }

    /// The room whose timeline stream the app must subscribe to: the open room once joined.
    pub fn timeline_room(&self) -> Option<&RoomId> {
        None
    }

    /// Refreshes the open room's summary (name, avatar, membership) from the room list.
    pub fn set_summary(&mut self, _room: RoomSummary) {}

    /// Applies one diff of the open room's timeline stream.
    pub fn on_diff(&mut self, _diff: ListDiff<TimelineItem>) -> Task<Message> {
        Task::none()
    }

    /// Applies a core event.
    pub fn on_event(&mut self, _event: &Event) {}

    /// Takes the commands to send to the core. The app calls this after each update.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        Vec::new()
    }

    /// Takes what the room view asks the app to do. The app calls this after each update.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// Window events of the room view (file drops, keys). The app subscribes while a room is open.
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::none()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tile(m) => self.tiles.update(m),
            Message::Action(m) => self.actions.update(m),
        }
        Task::none()
    }

    /// Renders the screen. Extension entries (tile overlays) render as app messages, so the
    /// whole view is in `app::Message`; the room's own messages are `app::Message::Room`.
    pub fn view<'a>(
        &'a self,
        _ext: &'a Extensions,
        _ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        Column::new().into()
    }
}
