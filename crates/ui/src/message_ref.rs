//! A reference to one message: the room, the event and the thread root. Neutral data shared by
//! the widgets (the lightbox's Forward) and the screens (the message dialogs, the thread), so a
//! widget never depends on a screen. `screens::message_dialogs` re-exports it.

use lattice_core::api::{EventId, RoomId};

/// The message a dialog is about: its room and its event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRef {
    /// The room of the message.
    pub room: RoomId,
    /// The message (a remote event).
    pub event: EventId,
    /// The thread root when the message is a thread reply; `None` = the main timeline.
    pub thread: Option<EventId>,
}
