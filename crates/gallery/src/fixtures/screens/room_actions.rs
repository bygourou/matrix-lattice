//! Fixtures for the tile actions page (W6, task 6.4c1): plain `lattice_core::api` data, no
//! network. Every fixture holds the same five tiles; the page opens the menu or the removal
//! confirmation on one of them, or shows the hover bars.

use lattice_core::api::timeline::{
    EventItem, EventKey, MessageContent, MessageKind, SendState, StateChange, TimelineContent,
};
use lattice_core::api::{EventId, RoomId, UserId};

/// Index of the logged-in user's own message in [`scene`].
pub const OWN: usize = 1;
/// Index of the failed local echo in [`scene`].
pub const FAILED: usize = 2;

/// A room with its tiles, in timeline order.
pub struct Scene {
    /// The room of the events.
    pub room: RoomId,
    /// The tiles: another user's message, the own message, a failed local echo, a state
    /// event and a redacted message.
    pub tiles: Vec<Tile>,
}

/// One tile of the scene: the event and the texts the tile shows around its body.
pub struct Tile {
    /// The event the actions apply to.
    pub event: EventItem,
    /// The sender's name, shown above the body.
    pub sender: String,
    /// The text of the event: the body, or the placeholder of a state or redacted event.
    pub body: String,
    /// The send status, shown under the body (empty when the event is sent).
    pub status: String,
}

/// The scene of the named fixture. The fixtures differ by the state the page sets on the
/// tiles (menu, confirmation, bars), not by the tiles themselves, so every name gives the same
/// scene.
pub fn scene(_fixture: &str) -> Scene {
    Scene {
        room: RoomId::from("!room:example.org"),
        tiles: vec![
            Tile {
                event: remote("$alice", "Hi, how are you?", false),
                sender: "Alice".to_owned(),
                body: "Hi, how are you?".to_owned(),
                status: String::new(),
            },
            Tile {
                event: remote("$own", "Fine, thanks! And you?", true),
                sender: "Em".to_owned(),
                body: "Fine, thanks! And you?".to_owned(),
                status: String::new(),
            },
            Tile {
                event: failed_echo("Lost message"),
                sender: "Em".to_owned(),
                body: "Lost message".to_owned(),
                status: "Not sent: Network error".to_owned(),
            },
            Tile {
                event: state_event(),
                sender: "Alice".to_owned(),
                body: "Alice created the room".to_owned(),
                status: String::new(),
            },
            Tile {
                event: redacted(),
                sender: "Alice".to_owned(),
                body: "Message deleted".to_owned(),
                status: String::new(),
            },
        ],
    }
}

fn base(key: EventKey, sender: &str, content: TimelineContent, own: bool) -> EventItem {
    EventItem {
        key,
        sender: UserId::from(sender),
        sender_name: Some(if own { "Em" } else { "Alice" }.to_owned()),
        sender_avatar: None,
        timestamp_ms: 1_700_000_000_000,
        is_own: own,
        content,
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

fn text(body: &str) -> TimelineContent {
    TimelineContent::Message(MessageContent {
        mentions_room: false,
        body: body.to_owned(),
        formatted_html: None,
        kind: MessageKind::Text,
    })
}

/// A message of the other user (`own` false) or of the logged-in user (`own` true).
fn remote(id: &str, body: &str, own: bool) -> EventItem {
    let sender = if own {
        "@em:example.org"
    } else {
        "@alice:example.org"
    };
    base(EventKey::Remote(EventId::from(id)), sender, text(body), own)
}

/// A local echo whose send failed: it can be retried or cancelled.
fn failed_echo(body: &str) -> EventItem {
    let mut event = base(
        EventKey::Local("txn-1".to_owned()),
        "@em:example.org",
        text(body),
        true,
    );
    event.send_state = Some(SendState::Failed {
        recoverable: true,
        reason: "Network error".to_owned(),
    });
    event.can_edit = false;
    event.can_reply = false;
    event
}

/// A state event (the room was created): it has no actions.
fn state_event() -> EventItem {
    let mut event = base(
        EventKey::Remote(EventId::from("$state")),
        "@alice:example.org",
        TimelineContent::State(StateChange::Created),
        false,
    );
    event.can_reply = false;
    event
}

/// A redacted message: it has no actions.
fn redacted() -> EventItem {
    let mut event = base(
        EventKey::Remote(EventId::from("$redacted")),
        "@alice:example.org",
        TimelineContent::Redacted,
        false,
    );
    event.can_reply = false;
    event
}
