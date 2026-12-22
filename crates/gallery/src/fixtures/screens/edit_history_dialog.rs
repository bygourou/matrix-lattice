//! Fixtures for the edit history dialog page (W11, task F51): plain `lattice_core::api` data, no
//! network. The message is one of the team room, sent by Alina; the versions are the ones the core
//! gives, oldest first.

use lattice_core::api::timeline::EditRevision;
use lattice_core::api::{EventId, RoomId};
use ui::screens::message_dialogs::MessageRef;

/// The room of the message.
pub const MESSAGE_ROOM: &str = "!team:example.org";

/// When the message was first sent, ms since the epoch.
const SENT_MS: u64 = 1_767_960_000_000;

/// One minute, in ms.
const MINUTE_MS: u64 = 60_000;

/// The edited message the dialog is about.
pub fn message() -> MessageRef {
    MessageRef {
        room: RoomId::from(MESSAGE_ROOM),
        event: EventId::from("$lunch:example.org"),
        thread: None,
    }
}

/// Three versions: the original, a time added, then the place changed.
pub fn three_versions() -> Vec<EditRevision> {
    vec![
        revision("Lunch at the usual place?", None, 0),
        revision("Lunch at the usual place, 12:30?", None, 10),
        revision("Lunch at Ramen Ya, 12:30?", None, 70),
    ]
}

/// Two versions, the newest formatted: the original is plain, the edit has bold and italic text.
pub fn rich_versions() -> Vec<EditRevision> {
    vec![
        revision("Lunch at the usual place?", None, 0),
        revision(
            "Lunch at Ramen Ya, 12:30? Bring the team.",
            Some("Lunch at <strong>Ramen Ya</strong>, 12:30? Bring the <em>team</em>."),
            5,
        ),
    ]
}

/// Two versions mentioning the room: the plain original and a formatted edit. Both draw `@room`
/// as a pill like the timeline.
pub fn mention_versions() -> Vec<EditRevision> {
    vec![
        EditRevision {
            mentions_room: true,
            ..revision("@room lunch at the usual place?", None, 0)
        },
        EditRevision {
            mentions_room: true,
            ..revision(
                "@room lunch at Ramen Ya?",
                Some("<p>@room lunch at <strong>Ramen Ya</strong>?</p>"),
                5,
            )
        },
    ]
}

/// Twelve versions, each a little longer than the dialog can show at once, so the list scrolls.
pub fn long_versions() -> Vec<EditRevision> {
    (1..=12)
        .map(|number| {
            revision(
                &format!(
                    "Version {number}: lunch at the usual place, or at the new ramen place next \
                     to the office if everyone can make it, around half past twelve."
                ),
                None,
                number * 30,
            )
        })
        .collect()
}

/// A version sent `minutes` after the message was first sent.
fn revision(body: &str, formatted_html: Option<&str>, minutes: u64) -> EditRevision {
    EditRevision {
        body: body.to_owned(),
        formatted_html: formatted_html.map(str::to_owned),
        mentions_room: false,
        timestamp_ms: SENT_MS + minutes * MINUTE_MS,
    }
}
