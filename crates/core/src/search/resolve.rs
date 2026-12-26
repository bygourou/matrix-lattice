//! Latest visible version of a message for search hits: follows edits and rejects redacted
//! messages, so a hit always agrees with what the timeline shows.

use crate::event_cache_ext::RoomEventCacheExt as _;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::{Room, check_validity_of_replacement_events};
use serde_json::Value;

use crate::api::UserId;

/// What a hit shows of its event.
#[derive(Debug, PartialEq)]
pub(crate) struct Text {
    /// Who sent it.
    pub sender: UserId,
    /// `origin_server_ts`, 0 when missing.
    pub ts_ms: u64,
    /// The plain text.
    pub body: String,
}

/// Whether the raw event is redacted (`unsigned.redacted_because`, or the top-level field in
/// some server responses).
pub(crate) fn is_redacted(event: &Value) -> bool {
    let redacted_because = event
        .get("redacted_because")
        .or_else(|| event.get("unsigned")?.get("redacted_because"));
    redacted_because.is_some_and(|value| !value.is_null())
}

/// The original event an edit replaces, when `value` is a replacement event.
#[cfg(feature = "search-index")]
pub(super) fn original_of(value: &Value) -> Option<OwnedEventId> {
    let relates = value.get("content")?.get("m.relates_to")?;
    if relates.get("rel_type")?.as_str()? != "m.replace" {
        return None;
    }
    OwnedEventId::try_from(relates.get("event_id")?.as_str()?).ok()
}

/// Whether every word of `query` appears in `body`, using the same simple tokenization as the
/// index (letters and digits, case-insensitive, punctuation splits tokens). A word is a phrase:
/// its tokens must appear consecutively. Words without a letter or digit are ignored, as in
/// the local index query builder.
pub(super) fn body_matches_query(body: &str, query: &str) -> bool {
    let body_tokens = tokens(body);
    let mut has_word = false;
    let matches = query
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .all(|word| {
            has_word = true;
            let wanted = tokens(word);
            wanted.is_empty() || contains_phrase(&body_tokens, &wanted)
        });
    has_word && matches
}

fn tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.extend(c.to_lowercase());
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Lenient on purpose: a query token matches a body token it starts, like the servers' prefix
/// search ("hel" finds "hello").
fn contains_phrase(haystack: &[String], phrase: &[String]) -> bool {
    haystack.windows(phrase.len()).any(|window| {
        window
            .iter()
            .zip(phrase)
            .all(|(body, wanted)| body.starts_with(wanted.as_str()))
    })
}

/// Whether a hit whose indexed text was `indexed` still answers `query` once its latest text
/// is `latest`. Unchanged text is trusted (the index matched it, maybe by stemming); only a
/// text an edit replaced is checked again.
pub(super) fn still_matches(indexed: Option<&str>, latest: &str, query: &str) -> bool {
    indexed == Some(latest) || body_matches_query(latest, query)
}

/// The original event and its replacement (edit) relations, from the event cache when it has
/// them, otherwise fetched from the homeserver.
async fn load_with_relations(
    room: &Room,
    event_id: &OwnedEventId,
) -> Result<(TimelineEvent, Vec<TimelineEvent>), matrix_sdk::Error> {
    if let Ok((cache, _drop_handles)) = room.event_cache().await {
        match cache
            .find_event_with_relations(event_id, Some(vec![RelationType::Replacement]))
            .await
        {
            Ok(Some(found)) => return Ok(found),
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    room = %room.room_id(),
                    event = %event_id,
                    error = %err,
                    "search: event cache relations not readable"
                );
            }
        }
    }
    room.load_or_fetch_event_with_relations(event_id, Some(vec![RelationType::Replacement]), None)
        .await
}

/// The message to show for `original_id`: `None` when the original (or the event itself, if it
/// is already an original) is redacted. Edits are applied in timestamp order; a redacted edit
/// is skipped, so the previous edit or the original text comes back.
pub(crate) async fn latest_message(
    room: &Room,
    original_id: &OwnedEventId,
) -> Result<Option<Text>, matrix_sdk::Error> {
    Ok(latest_message_with_edit(room, original_id)
        .await?
        .map(|(text, _)| text))
}

/// [`latest_message`], with the event id of the edit that supplies the text (`None` when the
/// original event itself is the latest visible version). The local search index uses it to know
/// which document should stand for the message.
pub(super) async fn latest_message_with_edit(
    room: &Room,
    original_id: &OwnedEventId,
) -> Result<Option<(Text, Option<OwnedEventId>)>, matrix_sdk::Error> {
    let (original_event, relations) = load_with_relations(room, original_id).await?;
    let original_value: Value = match serde_json::from_str(original_event.raw().json().get()) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    if is_redacted(&original_value) {
        return Ok(None);
    }
    let Some(original) = text_of(&original_value) else {
        return Ok(None);
    };

    let mut latest_edit: Option<(u64, String, OwnedEventId)> = None;
    for relation in relations {
        if relation.kind.is_utd() {
            continue;
        }
        let Ok(edit_value) = serde_json::from_str::<Value>(relation.raw().json().get()) else {
            continue;
        };
        if is_redacted(&edit_value) {
            // A redacted edit has lost its text and must not hide the previous version.
            continue;
        }
        if edit_value
            .pointer("/content/m.new_content")
            .and_then(Value::as_object)
            .is_none()
        {
            continue;
        }
        if check_validity_of_replacement_events(
            original_event.raw(),
            original_event.encryption_info().map(|info| &**info),
            relation.raw(),
            relation.encryption_info().map(|info| &**info),
        )
        .is_err()
        {
            continue;
        }
        let Some(body) = message_body(&edit_value) else {
            continue;
        };
        let Some(edit_id) = edit_value
            .get("event_id")
            .and_then(Value::as_str)
            .and_then(|id| OwnedEventId::try_from(id).ok())
        else {
            continue;
        };
        let ts = edit_value
            .get("origin_server_ts")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if latest_edit
            .as_ref()
            .is_none_or(|(latest_ts, _, _)| ts >= *latest_ts)
        {
            latest_edit = Some((ts, body, edit_id));
        }
    }

    let (body, edit_id) = match latest_edit {
        Some((_, body, edit_id)) => (body, Some(edit_id)),
        None => (original.body, None),
    };
    Ok(Some((
        Text {
            sender: original.sender,
            ts_ms: original.ts_ms,
            body,
        },
        edit_id,
    )))
}

/// The sender, time and text of a raw event. `None` without a sender or without text.
pub(super) fn text_of(event: &Value) -> Option<Text> {
    let sender = event.get("sender")?.as_str()?;
    let body = message_body(event)?;
    let ts_ms = event
        .get("origin_server_ts")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Some(Text {
        sender: UserId::from(sender),
        ts_ms,
        body,
    })
}

/// The text of a message event (`m.room.message`, `m.sticker`), from its raw JSON. An edit shows
/// its new text (`m.new_content`). Media shows its caption, or its file name. `None` when there
/// is no text (redacted, encrypted, empty).
pub(crate) fn message_body(event: &Value) -> Option<String> {
    let event_type = event.get("type")?.as_str()?;
    if !matches!(event_type, "m.room.message" | "m.sticker") {
        return None;
    }
    let content = event.get("content")?;
    let content = content
        .get("m.new_content")
        .filter(|new| new.is_object())
        .unwrap_or(content);
    let msgtype = content
        .get("msgtype")
        .and_then(Value::as_str)
        .unwrap_or("m.text");
    let text = match msgtype {
        "m.image" | "m.video" | "m.audio" | "m.file" => media_text(content),
        _ => text_field(content, "body"),
    };
    text.filter(|text| !text.trim().is_empty())
}

/// Media: per the spec `body` is the caption when `filename` is set, and the file name otherwise.
fn media_text(content: &Value) -> Option<String> {
    let body = text_field(content, "body");
    let filename = text_field(content, "filename").filter(|name| !name.trim().is_empty());
    match filename {
        Some(filename) => body
            .filter(|caption| *caption != filename)
            .or(Some(filename)),
        None => body,
    }
}

fn text_field(content: &Value, key: &str) -> Option<String> {
    content.get(key)?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_matches_query_requires_every_word_as_a_phrase() {
        let body = "rq6-30 newword-beta";
        assert!(body_matches_query(body, "newword-beta"));
        assert!(body_matches_query(body, "NEWWORD beta"));
        assert!(!body_matches_query(body, "oldword-alpha"));
        assert!(body_matches_query(body, "newword beta"));
        assert!(!body_matches_query(body, "beta-newword"));
        assert!(!body_matches_query(body, "rq6-30 missing"));
    }

    #[test]
    fn unchanged_text_is_trusted_and_edited_text_is_checked_by_prefix() {
        // The server matched it by stemming: the unchanged text is kept.
        assert!(still_matches(Some("running late"), "running late", "runs"));
        // An edit replaced the matched word.
        assert!(!still_matches(Some("old word"), "new text", "old"));
        // Prefix search, as the servers do.
        assert!(still_matches(Some("old"), "hello there", "hel"));
    }

    #[test]
    fn body_matches_query_ignores_punctuation_only_words() {
        assert!(body_matches_query("hello", "hello -- !"));
        assert!(!body_matches_query("hello", "-- !"));
    }

    #[test]
    fn redacted_events_are_detected_from_both_fields() {
        let unsigned = json!({
            "type": "m.room.message",
            "unsigned": { "redacted_because": { "event_id": "$r" } },
        });
        let top_level = json!({
            "type": "m.room.message",
            "redacted_because": { "event_id": "$r" },
        });
        let live = json!({ "type": "m.room.message", "content": {} });
        assert!(is_redacted(&unsigned));
        assert!(is_redacted(&top_level));
        assert!(!is_redacted(&live));
    }
}
