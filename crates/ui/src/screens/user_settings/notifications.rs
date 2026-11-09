//! User settings tab "Notifications" (6.12a): a stub. The notifications task fills it.

use iced::Element;
use iced::widget::text;
use lattice_core::api::{Command, Event};

use crate::t;
use crate::theme;

/// Tab state.
#[derive(Debug, Default)]
pub struct State;

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {}

impl State {
    /// A tab with nothing loaded.
    pub fn new() -> Self {
        Self
    }

    /// Queues the commands that load the tab.
    pub fn load(&mut self, _outbox: &mut Vec<Command>) {}

    /// Applies a core event to the tab.
    pub fn on_event(&mut self, _event: &Event) {}

    /// Handles a message.
    pub fn update(&mut self, message: Message, _outbox: &mut Vec<Command>) {
        match message {}
    }

    /// Renders the tab.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        text(t!("w6-user-settings-soon"))
            .size(tokens.font.size_root)
            .color(tokens.colors.text_secondary)
            .into()
    }
}
