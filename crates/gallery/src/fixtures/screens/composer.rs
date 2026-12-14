//! Fixtures for the composer page (W6, task 6.5a): plain `lattice_core::api` data, no network.
//! The page opens a room, fills the composer or starts a reply or an edit on one of the two
//! messages below.

use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, TimelineContent,
};
use lattice_core::api::{EventId, RoomId, UserId};
use ui::screens::composer::RecordingView;

/// The room the composer writes to.
pub fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

/// A voice recording under way: 12 seconds in, the meter at 60 %.
pub fn recording() -> RecordingView {
    RecordingView {
        duration_ms: 12_000,
        level: 0.6,
    }
}

/// A message of the other user: the target of a reply.
pub fn alice_message() -> EventItem {
    message(
        EventKey::Remote(EventId::from("$alice")),
        "@alice:example.org",
        "Alice",
        "Hi, how are you?",
        false,
    )
}

/// The root of the thread the composer writes to in the `thread` fixture.
pub fn thread_root() -> EventId {
    EventId::from("$thread-root")
}

/// A message of the logged-in user: the target of an edit.
pub fn own_message() -> EventItem {
    message(
        EventKey::Remote(EventId::from("$own")),
        "@em:example.org",
        "Em",
        "Fine, thanks! And you?",
        true,
    )
}

/// The message of `own_message` with formatting: its HTML has bold and italic words, so a rich
/// edit loads them as styles.
pub fn own_formatted_message() -> EventItem {
    let mut item = own_message();
    if let TimelineContent::Message(content) = &mut item.content {
        content.formatted_html =
            Some("<strong>Fine</strong>, thanks! <em>And</em> you?".to_owned());
    }
    item
}

fn message(key: EventKey, sender: &str, name: &str, body: &str, own: bool) -> EventItem {
    EventItem {
        key,
        sender: UserId::from(sender),
        sender_name: Some(name.to_owned()),
        sender_avatar: None,
        timestamp_ms: 1_700_000_000_000,
        is_own: own,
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
        thread_root: None,
        thread_summary: None,
        shield: None,
        can_edit: own,
        can_reply: true,
        redaction_pending: false,
        redaction: None,
    }
}
