//! Fixtures for the message dialogs page (W11, task F15b): plain `lattice_core::api` data, no
//! network. The message is one of the team room, sent by Alina; the rooms are the ones the forward
//! dialog offers.

use lattice_core::api::rooms::{Membership, RoomSummary};
use lattice_core::api::{EventId, RoomId, UserId};
use ui::screens::message_dialogs::MessageRef;

/// The room of the message, and the sender.
pub const MESSAGE_ROOM: &str = "!team:example.org";
/// The room the copy is sent to in the `forward_sent_failed` fixture, and it succeeds.
pub const DESIGN: &str = "!design:example.org";
/// The room the copy is sent to in the `forward_sent_failed` fixture, and it fails.
pub const DEV: &str = "!dev:example.org";

/// The message the dialogs are about.
pub fn message() -> MessageRef {
    MessageRef {
        room: RoomId::from(MESSAGE_ROOM),
        event: EventId::from("$lunch:example.org"),
        thread: None,
    }
}

/// The poll the end poll dialog is about: a poll of the team room, sent by the user.
pub fn poll() -> MessageRef {
    MessageRef {
        room: RoomId::from(MESSAGE_ROOM),
        event: EventId::from("$poll:example.org"),
        thread: None,
    }
}

/// Who sent the message: the user the report ignores when asked.
pub fn sender() -> UserId {
    UserId::from("@alina:example.org")
}

/// The joined rooms the forward dialog offers: the room of the message is one of them.
pub fn rooms() -> Vec<RoomSummary> {
    vec![
        room(MESSAGE_ROOM, "Team Lattice"),
        room(DESIGN, "Design review"),
        room(DEV, "Dev"),
        room("!weekend:example.org", "Weekend plans"),
    ]
}

/// The original JSON of the message, pretty-printed as the core gives it.
pub fn source_json() -> String {
    concat!(
        "{\n",
        "  \"type\": \"m.room.message\",\n",
        "  \"event_id\": \"$lunch:example.org\",\n",
        "  \"room_id\": \"!team:example.org\",\n",
        "  \"sender\": \"@alina:example.org\",\n",
        "  \"origin_server_ts\": 1767960000000,\n",
        "  \"content\": {\n",
        "    \"msgtype\": \"m.text\",\n",
        "    \"body\": \"Lunch at the usual place?\"\n",
        "  }\n",
        "}"
    )
    .to_owned()
}

/// The stored JSON of an encrypted message, as the server holds it, pretty-printed.
pub fn encrypted_json() -> String {
    concat!(
        "{\n",
        "  \"type\": \"m.room.encrypted\",\n",
        "  \"event_id\": \"$lunch:example.org\",\n",
        "  \"room_id\": \"!team:example.org\",\n",
        "  \"sender\": \"@alina:example.org\",\n",
        "  \"origin_server_ts\": 1767960000000,\n",
        "  \"content\": {\n",
        "    \"algorithm\": \"m.megolm.v1.aes-sha2\",\n",
        "    \"ciphertext\": \"AwgAEnACgAkLmt6qF84IK5\",\n",
        "    \"session_id\": \"Xc4hG9bY0dK2jzAcA0nYp2cRjT\"\n",
        "  }\n",
        "}"
    )
    .to_owned()
}

/// A joined room with the given ID and name, and nothing else set.
fn room(id: &str, name: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: true,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}
