//! Decorations of a message tile (6.4c2): reply preview above the body, edited marker and
//! shield next to it, reactions row, send status and read receipt avatars under it.
//!
//! The message tile calls `above`, `inline` and `below`; each returns `None` when the event
//! has nothing to show. Clicks produce a [`Message`], which the tiles turn into a core command
//! with [`command`].

use iced::Element;
use lattice_core::api::timeline::{EventItem, EventKey, TimelineCmd};
use lattice_core::api::{Command, EventId, RequestId, RoomId};

use crate::app;
use crate::theme::Tokens;

/// What a click on a decoration asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Adds or removes the user's reaction `key` on the event.
    ToggleReaction(EventKey, String),
    /// Retries a failed local echo.
    RetrySend(EventKey),
    /// Cancels a failed local echo.
    CancelSend(EventKey),
    /// Opens the replied-to event (the reply preview was clicked).
    JumpTo(EventId),
}

/// The core command for `message` in `room`.
pub fn command(message: Message, room: &RoomId) -> Command {
    let request = RequestId::next();
    let room = room.clone();
    Command::Timeline(match message {
        Message::ToggleReaction(key, reaction) => TimelineCmd::ToggleReaction {
            request,
            room,
            key,
            reaction,
        },
        Message::RetrySend(key) => TimelineCmd::RetrySend { request, room, key },
        Message::CancelSend(key) => TimelineCmd::CancelSend { request, room, key },
        Message::JumpTo(event) => TimelineCmd::Focus {
            request,
            room,
            event: Some(event),
        },
    })
}

/// The reply preview, drawn above the body.
pub fn above<'a>(event: &EventItem, tokens: &Tokens) -> Option<Element<'a, app::Message>> {
    let _ = (event, tokens);
    None
}

/// The edited marker and the shield, drawn on the line of the body.
pub fn inline<'a>(event: &EventItem, tokens: &Tokens) -> Option<Element<'a, app::Message>> {
    let _ = (event, tokens);
    None
}

/// The reactions row, the send status and the read receipt avatars, drawn under the body.
pub fn below<'a>(event: &EventItem, tokens: &Tokens) -> Option<Element<'a, app::Message>> {
    let _ = (event, tokens);
    None
}
