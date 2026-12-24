//! Fixtures for the thread page (W6, task 6.8): a root message and three replies. Plain
//! `core_api` rows, no network.

use core_api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, Poll, PollAnswer, PollKind, TimelineContent,
    TimelineItem, TimelineItemId, TimelineItemKind,
};
use core_api::{EventId, RoomId, UserId};

/// The room of the thread.
pub const ROOM_ID: &str = "!design:example.org";

/// A long reply of the `long` fixture: several lines wrap inside the thread panel so its right
/// horizontal padding can be checked.
pub const LONG_REPLY: &str = "This thread reply is long enough to wrap across several lines and still keep a clear margin from the right edge of the panel, including its last words";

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

/// The rows of the fixture `name`: the loaded thread, `poll` adds a poll reply from Bob (F37b),
/// `long` adds a long reply that wraps in the panel.
pub fn items_of(name: &str) -> Vec<TimelineItem> {
    let mut rows = items();
    if name == "poll" {
        rows.push(poll_reply());
    }
    if name == "long" {
        rows.push(message(
            "long-reply",
            "@carol:example.org",
            "Carol",
            LONG_REPLY,
            Some(ROOT_ID),
        ));
    }
    rows
}

/// A poll reply of Bob in the thread: "Which day?", Friday with two votes, Monday with one.
fn poll_reply() -> TimelineItem {
    let answer = |id: &str, text: &str, votes: u64| PollAnswer {
        id: id.to_owned(),
        text: text.to_owned(),
        votes,
    };
    let poll = Poll {
        question: "Which day?".to_owned(),
        kind: PollKind::Disclosed,
        max_selections: 1,
        answers: vec![answer("fri", "Friday", 2), answer("mon", "Monday", 1)],
        total_votes: 3,
        own_votes: Vec::new(),
        ended: false,
        edited: false,
    };
    let mut row = message("poll", "@bob:example.org", "Bob", "", Some(ROOT_ID));
    if let TimelineItemKind::Event(event) = &mut row.kind {
        event.content = TimelineContent::Poll(poll);
    }
    row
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
                mentions_room: false,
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
            redaction_pending: false,
            redaction: None,
        })),
    }
}
