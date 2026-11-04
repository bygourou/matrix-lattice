//! Builds the content of an outgoing text message (W3.2a). Stub written by the
//! orchestrator: task 3.2a replaces the body, keeping the signature.

use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;

use crate::api::timeline::{TextFormat, TextKind};

/// Plain or Markdown text as a `m.text` / `m.emote` / `m.notice` content.
pub(super) fn build(
    body: &str,
    format: TextFormat,
    kind: TextKind,
) -> RoomMessageEventContentWithoutRelation {
    let _ = (format, kind);
    RoomMessageEventContentWithoutRelation::text_plain(body)
}
