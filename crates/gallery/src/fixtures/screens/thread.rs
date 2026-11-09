//! Fixtures for the thread page (W6, task 6.8): a root message and three replies. Plain
//! `lattice_core::api` rows, no network.

use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, TimelineContent, TimelineItem,
    TimelineItemId, TimelineItemKind,
};
use lattice_core::api::{EventId, RoomId, UserId};

/// The room of the thread.
pub const ROOM_ID: &str = "!design:example.org";

/// The root event of the thread.
pub const ROOT_ID: &str = "$root";

/// The room of the thread.
pub fn room_id() -> RoomId {
    RoomId::from(ROOM_ID)
}

/// The root event of the thread.
pub fn root_id() -> EventId {
    EventId::from(ROOT_ID)
}

/// The rows of the loaded thread: the root first, then its three replies.
pub fn items() -> Vec<TimelineItem> {
    vec![
        message(
            "root",
            "@alice:example.org",
            "Alice",
            "Should we move the sync to Friday?",
            None,
        ),
        message(
            "reply-1",
            "@bob:example.org",
            "Bob",
            "Friday works for me",
            Some(ROOT_ID),
        ),
        message(
            "reply-2",
            "@carol:example.org",
            "Carol",
            "Me too, I can take the notes",
            Some(ROOT_ID),
        ),
        message(
            "reply-3",
            "@alice:example.org",
            "Alice",
            "Great, I will send the invite",
            Some(ROOT_ID),
        ),
    ]
}

/// A text message with the event ID `$id`, in the thread `thread_root` (`None` for the root).
fn message(
    id: &str,
    sender: &str,
    name: &str,
    body: &str,
    thread_root: Option<&str>,
) -> TimelineItem {
    TimelineItem {
        id: TimelineItemId(id.to_owned()),
        kind: TimelineItemKind::Event(Box::new(EventItem {
            key: EventKey::Remote(EventId::from(format!("${id}"))),
            sender: UserId::from(sender),
            sender_name: Some(name.to_owned()),
            sender_avatar: None,
            timestamp_ms: 1_800_000_000_000,
            is_own: false,
            content: TimelineContent::Message(MessageContent {
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
            reactions: Vec::new(),
            read_by: Vec::new(),
            send_state: None,
            edited: false,
            in_reply_to: None,
            thread_root: thread_root.map(EventId::from),
            thread_summary: None,
            shield: None,
            can_edit: false,
            can_reply: true,
        })),
    }
}
