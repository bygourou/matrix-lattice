//! Timeline tiles (W6): one element per timeline item.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.4b2 fills it in (state
//! tiles with grouped membership summary, UTD, redacted, W0.7 tile overlays). The room view
//! (6.4a) calls `regroup` after each diff and `view` for each visible row: keep these signatures.

use iced::Element;
use iced::widget::Column;
use lattice_core::api::RoomId;
use lattice_core::api::timeline::TimelineItem;

use crate::app;
use crate::extensions::{ExtCtx, Extensions};

/// Tile state: the membership groups and which of them are expanded.
#[derive(Debug, Default)]
pub struct State;

/// Tile messages.
#[derive(Debug, Clone)]
pub enum Message {}

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {}
    }

    /// Recomputes the groups of consecutive membership / profile events from the whole list.
    /// The room view calls it after each diff.
    pub fn regroup(&mut self, _items: &[TimelineItem]) {}

    /// Renders the tile of `item` in `room`, with the W0.7 tile overlays. Returns an empty
    /// element for a row hidden in a collapsed group.
    pub fn view<'a>(
        &'a self,
        _item: &'a TimelineItem,
        _room: &'a RoomId,
        _ext: &'a Extensions,
        _ctx: &ExtCtx<'a>,
    ) -> Element<'a, app::Message> {
        Column::new().into()
    }
}
