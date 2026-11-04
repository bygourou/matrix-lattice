//! Main layout: space bar, room list, room, right panel (W6).

use iced::widget::Column;
use iced::{Element, Task};

/// Screen state.
#[derive(Debug, Default)]
pub struct State;

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {}
    }

    /// Renders the screen.
    pub fn view(&self) -> Element<'_, Message> {
        Column::new().into()
    }
}
