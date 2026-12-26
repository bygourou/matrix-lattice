//! Query of the local index (4.11b).

use crate::event_cache_ext::RoomEventCacheExt as _;
use std::collections::HashSet;

use futures_util::{Stream, StreamExt};
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, UInt};
use matrix_sdk::{Client, Room, RoomState};
use matrix_sdk_search::error::IndexError;
use serde_json::Value;

use super::resolve::{
    Text, latest_message, latest_message_with_edit, message_body, original_of, still_matches,
    text_of,
};
use super::{LocalPage, SearchError};
use crate::api::search::{HitSource, SearchHit, SearchLine, SearchScope};
use crate::api::{EventId, RoomId};
use crate::ctx::CoreCtx;

/// Most messages of context the UI can ask around a hit.
const MAX_CONTEXT: u8 = 5;

/// One page of local hits, `limit` at most, starting at `offset` (hits of this source only).
pub(super) async fn search(
    ctx: &CoreCtx,
    query: &str,
    scope: &SearchScope,
    offset: usize,
    limit: usize,
    context: u8,
) -> Result<LocalPage, SearchError> {
    let client = ctx.client().ok_or(SearchError::NoClient)?;
    let context = context.min(MAX_CONTEXT);
    match scope {
        SearchScope::Room(id) => {
            let room = joined_room(&client, id)?;
            let Some(index_query) = to_index_query(query) else {
                return Ok(LocalPage::default());
            };
            if limit == 0 {
                return Ok(LocalPage::default());
            }
            restore_redacted_edits(&client, &room).await;
            let raw = room
                .search(&index_query, limit, Some(offset))
                .await
                .map_err(|err| map_index_error(&err))?;
            let next_offset = next_offset(offset, raw.events.len(), limit);
            let mut hits = Vec::with_capacity(raw.events.len());
            for (_ts, event_id) in raw.events {
                if let Some(hit) = load_hit(&room, &event_id, query, context).await {
                    hits.push(hit);
                }
            }
            Ok(LocalPage { hits, next_offset })
        }
        SearchScope::AllRooms => {
            let Some(index_query) = to_index_query(query) else {
                return Ok(LocalPage::default());
            };
            if limit == 0 {
                return Ok(LocalPage::default());
            }
            for room in client.joined_rooms() {
                restore_redacted_edits(&client, &room).await;
            }
            let pages = Box::pin(client.search_messages(index_query).build());
            let raw = collect_window(pages, offset, limit)
                .await
                .map_err(|err| map_index_error(&err))?;
            let next_offset = next_offset(offset, raw.len(), limit);
            let mut hits = Vec::with_capacity(raw.len());
            for (room_id, _ts, event_id) in raw {
                // A room that left since the index was read: its hit is dropped.
                let Some(room) = client.get_room(&room_id) else {
                    continue;
                };
                if let Some(hit) = load_hit(&room, &event_id, query, context).await {
                    hits.push(hit);
                }
            }
            Ok(LocalPage { hits, next_offset })
        }
    }
}

/// The joined room of a scope: an invalid id is an error, and so is a room the client does not
/// know or has left (its messages are not searched any more).
pub(super) fn joined_room(client: &Client, id: &RoomId) -> Result<Room, SearchError> {
    let room_id = matrix_sdk::ruma::RoomId::parse(id.as_str())
        .map_err(|_| SearchError::InvalidRoom(id.to_string()))?;
    match client.get_room(&room_id) {
        Some(room) if room.state() == RoomState::Joined => Ok(room),
        _ => Err(SearchError::UnknownRoom),
    }
}

/// Turns the user's words into a tantivy query. Each word becomes a quoted phrase, so no
/// syntax character of the input is an operator or a parse error (`AND`, `-`, `"`, `body:`…),
/// and every word is required (`+`). A word without any letter or digit cannot match anything
/// (the index drops punctuation), so it is left out. `None` when no word is left.
pub(super) fn to_index_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .map(|word| format!("+{}", quote(word)))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// A word as a tantivy quoted phrase: `"` and `\` are escaped, nothing else is special.
pub(super) fn quote(word: &str) -> String {
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('"');
    for c in word.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// Offset of the next page: the raw page was full, so there may be more. `raw_len` counts the
/// index results, before the ones whose event cannot be shown are dropped.
pub(super) fn next_offset(offset: usize, raw_len: usize, limit: usize) -> Option<usize> {
    (limit > 0 && raw_len == limit).then(|| offset.saturating_add(raw_len))
}

/// The items `offset..offset + limit` of a stream of pages. Reads only the pages it needs.
async fn collect_window<T, E, S>(mut pages: S, offset: usize, limit: usize) -> Result<Vec<T>, E>
where
    S: Stream<Item = Result<Vec<T>, E>> + Unpin,
{
    let wanted = offset.saturating_add(limit);
    let mut seen: Vec<T> = Vec::new();
    while seen.len() < wanted {
        match pages.next().await {
            Some(page) => seen.extend(page?),
            None => break,
        }
    }
    Ok(seen.into_iter().skip(offset).take(limit).collect())
}

/// Maps an index failure: a store that cannot be opened or read is `IndexUnreadable` (a wrong
/// key shows as a MAC error), a query the parser rejects is `InvalidQuery`.
pub(super) fn map_index_error(err: &IndexError) -> SearchError {
    match err {
        // Its text quotes the query, which must not reach the logs.
        IndexError::QueryParserError(_) => {
            SearchError::InvalidQuery("refused by the index".to_owned())
        }
        other => SearchError::IndexUnreadable(other.to_string()),
    }
}

/// Puts back the text of messages whose latest edit was redacted.
///
/// matrix-sdk 0.19.1 handles a redaction of an edit without finding the original message
/// (the redacted edit loses its `m.relates_to`), so it leaves the redacted edit's document in
/// the index and the previous text is no longer searchable. We re-add the latest visible text
/// under the original event id, as a plain document of the index, whenever the index no longer
/// has the document that stands for that message. Only rooms with a redaction in the event
/// cache are scanned; the check is idempotent.
pub(super) async fn restore_redacted_edits(client: &Client, room: &Room) {
    let Ok((cache, _handles)) = room.event_cache().await else {
        return;
    };
    let Ok(events) = cache.events().await else {
        return;
    };
    let mut has_redaction = false;
    let mut originals: Vec<OwnedEventId> = Vec::new();
    for event in &events {
        let raw = event.raw().json().get();
        if raw.contains("\"m.room.redaction\"") {
            has_redaction = true;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if original_of(&value).is_some() || message_body(&value).is_none() {
            continue;
        }
        let Some(id) = value
            .get("event_id")
            .and_then(Value::as_str)
            .and_then(|id| OwnedEventId::try_from(id).ok())
        else {
            continue;
        };
        if !originals.contains(&id) {
            originals.push(id);
        }
    }
    if !has_redaction || originals.is_empty() {
        return;
    }
    let Some(present) = index_has_ids(room, &originals).await else {
        return;
    };
    let missing: Vec<OwnedEventId> = originals
        .into_iter()
        .filter(|id| !present.contains(id))
        .collect();
    if missing.is_empty() {
        return;
    }
    let mut restorations: Vec<(OwnedEventId, Text)> = Vec::new();
    let mut edits: Vec<(OwnedEventId, OwnedEventId, Text)> = Vec::new();
    for original_id in missing {
        let Ok(Some((text, edit))) = latest_message_with_edit(room, &original_id).await else {
            continue;
        };
        match edit {
            Some(edit_id) => edits.push((edit_id, original_id, text)),
            None => restorations.push((original_id, text)),
        }
    }
    if !edits.is_empty() {
        let edit_ids: Vec<OwnedEventId> = edits.iter().map(|(id, _, _)| id.clone()).collect();
        let Some(present) = index_has_ids(room, &edit_ids).await else {
            return;
        };
        for (edit_id, original_id, text) in edits {
            if !present.contains(&edit_id) {
                restorations.push((original_id, text));
            }
        }
    }
    if restorations.is_empty() {
        return;
    }
    let rules = room.clone_info().room_version_rules_or_default().redaction;
    let mut index = client.search_index().lock().await;
    for (original_id, text) in restorations {
        let Some(event) = restored_event(&original_id, &text) else {
            continue;
        };
        if let Err(err) = index
            .handle_timeline_event(event, &cache, room.room_id(), &rules)
            .await
        {
            tracing::warn!(
                room = %room.room_id(),
                event = %original_id,
                error = %err,
                "search: restoring a redacted edit failed"
            );
        }
    }
}

/// Which of `ids` are primary keys of documents of the room's index.
async fn index_has_ids(room: &Room, ids: &[OwnedEventId]) -> Option<HashSet<OwnedEventId>> {
    let mut present = HashSet::new();
    for chunk in ids.chunks(50) {
        let query = chunk
            .iter()
            .map(|id| {
                let escaped = id.as_str().replace('\\', "\\\\").replace('"', "\\\"");
                format!("event_id:\"{escaped}\"")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let found = room.search(&query, chunk.len(), None).await.ok()?;
        present.extend(found.events.into_iter().map(|(_, id)| id));
    }
    Some(present)
}

/// A timeline event the SDK indexer files under `original_id` with `text`, without resolving
/// the room's edit relations: a sticker event is indexed from its own body alone.
fn restored_event(original_id: &OwnedEventId, text: &Text) -> Option<TimelineEvent> {
    let value = serde_json::json!({
        "type": "m.sticker",
        "event_id": original_id.as_str(),
        "sender": text.sender.as_str(),
        "origin_server_ts": text.ts_ms,
        "content": {
            "body": text.body,
            "info": {},
            "url": "mxc://lattice.invalid/restored",
        },
    });
    let raw = serde_json::from_value::<Raw<AnySyncTimelineEvent>>(value).ok()?;
    Some(TimelineEvent::from_plaintext(raw))
}

/// One hit, or `None` when its event cannot be loaded, is redacted, or its latest text no
/// longer matches the query.
async fn load_hit(
    room: &Room,
    event_id: &OwnedEventId,
    query: &str,
    context: u8,
) -> Option<SearchHit> {
    let mut hit = load_message(room, event_id, query, |_| true).await?;
    if context > 0 {
        let target_id = OwnedEventId::try_from(hit.event.as_str()).ok()?;
        (hit.before, hit.after) = context_of(room, &target_id, context).await;
    }
    Some(hit)
}

/// The hit behind `event_id`, without the messages around it. `None` in the cases of [`load_hit`],
/// and when `wanted` refuses the indexed event: that is asked first, before its edits are read.
/// An empty `query` matches every text.
pub(super) async fn load_message(
    room: &Room,
    event_id: &OwnedEventId,
    query: &str,
    wanted: impl FnOnce(&Value) -> bool,
) -> Option<SearchHit> {
    let event = match room.load_or_fetch_event(event_id, None).await {
        Ok(event) => event,
        Err(err) => {
            tracing::warn!(room = %room.room_id(), event = %event_id, error = %err, "search hit dropped: event not loaded");
            return None;
        }
    };
    let value: Value = serde_json::from_str(event.raw().json().get()).ok()?;
    if !wanted(&value) {
        return None;
    }
    let target_id = original_of(&value).unwrap_or_else(|| event_id.to_owned());
    let text = match latest_message(room, &target_id).await {
        Ok(Some(text)) => text,
        Ok(None) => {
            tracing::warn!(room = %room.room_id(), event = %event_id, target = %target_id, "search hit dropped: message is redacted or has no text");
            return None;
        }
        Err(err) => {
            tracing::warn!(room = %room.room_id(), event = %event_id, target = %target_id, error = %err, "search hit dropped: event not loaded");
            return None;
        }
    };
    let indexed = message_body(&value);
    if !query.is_empty() && !still_matches(indexed.as_deref(), &text.body, query) {
        tracing::debug!(room = %room.room_id(), event = %event_id, target = %target_id, "search hit dropped: latest text does not match the query");
        return None;
    }
    Some(SearchHit {
        room: RoomId::from(room.room_id().as_str()),
        event: EventId::from(target_id.as_str()),
        sender: text.sender,
        // Filled by `names::fill` once the hits are merged.
        sender_name: None,
        ts_ms: text.ts_ms,
        body: text.body,
        // Since matrix-sdk 0.20 the index gives timestamps, not relevance scores.
        score: None,
        source: HitSource::Local,
        before: Vec::new(),
        after: Vec::new(),
    })
}

/// The messages around `event_id`, oldest first. A failed request leaves both empty.
async fn context_of(
    room: &Room,
    event_id: &OwnedEventId,
    context: u8,
) -> (Vec<SearchLine>, Vec<SearchLine>) {
    let Ok(response) = room
        .event_with_context(event_id, false, UInt::from(context), None)
        .await
    else {
        return (Vec::new(), Vec::new());
    };
    // The SDK returns the events before the target newest first.
    let before = response
        .events_before
        .iter()
        .rev()
        .filter_map(|event| line_of(event.raw().json().get()))
        .collect();
    let after = response
        .events_after
        .iter()
        .filter_map(|event| line_of(event.raw().json().get()))
        .collect();
    (before, after)
}

fn line_of(raw_json: &str) -> Option<SearchLine> {
    let text = text_of(&serde_json::from_str::<Value>(raw_json).ok()?)?;
    Some(SearchLine {
        sender: text.sender,
        sender_name: None,
        body: text.body,
    })
}

#[cfg(test)]
mod tests {
    use futures_util::stream;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::resolve::{Text, message_body};
    use super::*;
    use crate::api::UserId;
    use crate::test_util::test_config;

    // --- Query -----------------------------------------------------------------------------

    #[test]
    fn query_quotes_each_word_and_requires_it() {
        assert_eq!(
            to_index_query("hello world").as_deref(),
            Some(r#"+"hello" +"world""#)
        );
    }

    #[test]
    fn query_keeps_and_as_a_plain_word() {
        assert_eq!(
            to_index_query("a AND b").as_deref(),
            Some(r#"+"a" +"AND" +"b""#)
        );
    }

    #[test]
    fn query_keeps_leading_minus_inside_the_phrase() {
        assert_eq!(to_index_query("-x").as_deref(), Some(r#"+"-x""#));
    }

    #[test]
    fn query_escapes_an_unclosed_quote() {
        assert_eq!(
            to_index_query("\"unclosed").as_deref(),
            Some(r#"+"\"unclosed""#)
        );
    }

    #[test]
    fn query_keeps_a_field_name_inside_the_phrase() {
        assert_eq!(
            to_index_query("body:foo").as_deref(),
            Some(r#"+"body:foo""#)
        );
    }

    #[test]
    fn query_escapes_backslashes() {
        assert_eq!(to_index_query(r"a\b").as_deref(), Some(r#"+"a\\b""#));
    }

    #[test]
    fn query_drops_words_without_letters_or_digits() {
        assert_eq!(
            to_index_query("(x) [y] {z} ^ ~ * ? / !").as_deref(),
            Some(r#"+"(x)" +"[y]" +"{z}""#)
        );
    }

    #[test]
    fn query_is_none_when_nothing_is_left() {
        assert_eq!(to_index_query(""), None);
        assert_eq!(to_index_query("   \t\n "), None);
        assert_eq!(to_index_query("!! -- ..."), None);
    }

    #[test]
    fn query_keeps_unicode_words() {
        assert_eq!(
            to_index_query("Café 名前").as_deref(),
            Some(r#"+"Café" +"名前""#)
        );
    }

    #[test]
    fn query_collapses_extra_whitespace() {
        assert_eq!(
            to_index_query("  one \u{a0} two  ").as_deref(),
            Some(r#"+"one" +"two""#)
        );
    }

    // --- Offsets ---------------------------------------------------------------------------

    #[test]
    fn next_offset_is_set_for_a_full_page() {
        assert_eq!(next_offset(0, 20, 20), Some(20));
        assert_eq!(next_offset(40, 20, 20), Some(60));
    }

    #[test]
    fn next_offset_is_none_for_a_short_page() {
        assert_eq!(next_offset(0, 5, 20), None);
        assert_eq!(next_offset(40, 0, 20), None);
    }

    #[test]
    fn next_offset_is_none_for_zero_limit() {
        assert_eq!(next_offset(0, 0, 0), None);
    }

    #[tokio::test]
    async fn window_skips_offset_and_takes_limit() {
        let pages = stream::iter(vec![Ok::<_, String>(vec![1, 2]), Ok(vec![3, 4])]);
        assert_eq!(collect_window(pages, 1, 2).await, Ok(vec![2, 3]));
    }

    #[tokio::test]
    async fn window_returns_a_short_window_at_the_end() {
        let pages = stream::iter(vec![Ok::<_, String>(vec![1, 2]), Ok(vec![3])]);
        assert_eq!(collect_window(pages, 2, 5).await, Ok(vec![3]));
    }

    #[tokio::test]
    async fn window_past_the_end_is_empty() {
        let pages = stream::iter(vec![Ok::<_, String>(vec![1])]);
        assert_eq!(collect_window(pages, 10, 5).await, Ok(vec![]));
    }

    #[tokio::test]
    async fn window_propagates_a_page_error() {
        let pages = stream::iter(vec![Ok(vec![1]), Err("boom".to_owned())]);
        assert_eq!(
            collect_window::<i32, String, _>(pages, 1, 5).await,
            Err("boom".to_owned())
        );
    }

    // --- Errors ----------------------------------------------------------------------------

    #[test]
    fn index_error_without_query_problem_is_unreadable() {
        let mapped = map_index_error(&IndexError::MessageTypeNotSupported);
        assert!(
            matches!(&mapped, SearchError::IndexUnreadable(msg) if msg.contains("not supported")),
            "{mapped:?}"
        );
    }

    // --- Message text ----------------------------------------------------------------------

    #[test]
    fn body_of_a_text_message() {
        let event = json!({
            "type": "m.room.message", "sender": "@a:x",
            "content": { "msgtype": "m.text", "body": "hello" }
        });
        assert_eq!(message_body(&event).as_deref(), Some("hello"));
    }

    #[test]
    fn body_of_a_notice_and_an_emote() {
        for msgtype in ["m.notice", "m.emote"] {
            let event = json!({
                "type": "m.room.message",
                "content": { "msgtype": msgtype, "body": "text" }
            });
            assert_eq!(message_body(&event).as_deref(), Some("text"), "{msgtype}");
        }
    }

    #[test]
    fn body_of_an_edit_is_the_new_text() {
        let event = json!({
            "type": "m.room.message",
            "content": {
                "msgtype": "m.text",
                "body": "* fixd",
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$orig" },
                "m.new_content": { "msgtype": "m.text", "body": "fixed" }
            }
        });
        assert_eq!(message_body(&event).as_deref(), Some("fixed"));
    }

    #[test]
    fn body_of_an_image_with_a_caption_is_the_caption() {
        let event = json!({
            "type": "m.room.message",
            "content": { "msgtype": "m.image", "body": "a cat", "filename": "cat.jpg" }
        });
        assert_eq!(message_body(&event).as_deref(), Some("a cat"));
    }

    #[test]
    fn body_of_a_file_without_caption_is_the_file_name() {
        let event = json!({
            "type": "m.room.message",
            "content": { "msgtype": "m.file", "body": "cat.jpg", "filename": "cat.jpg" }
        });
        assert_eq!(message_body(&event).as_deref(), Some("cat.jpg"));
    }

    #[test]
    fn body_of_an_old_style_file_is_its_body() {
        let event = json!({
            "type": "m.room.message",
            "content": { "msgtype": "m.file", "body": "doc.pdf" }
        });
        assert_eq!(message_body(&event).as_deref(), Some("doc.pdf"));
    }

    #[test]
    fn body_of_a_sticker_is_its_body() {
        let event = json!({ "type": "m.sticker", "content": { "body": "wave" } });
        assert_eq!(message_body(&event).as_deref(), Some("wave"));
    }

    #[test]
    fn body_is_none_for_a_redacted_message() {
        let event = json!({ "type": "m.room.message", "content": {} });
        assert_eq!(message_body(&event), None);
    }

    #[test]
    fn body_is_none_for_an_encrypted_event() {
        let event = json!({
            "type": "m.room.encrypted",
            "content": { "algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "xyz" }
        });
        assert_eq!(message_body(&event), None);
    }

    #[test]
    fn body_is_none_for_a_state_event_and_a_blank_text() {
        let state = json!({ "type": "m.room.name", "content": { "name": "room" } });
        let blank = json!({
            "type": "m.room.message",
            "content": { "msgtype": "m.text", "body": "   " }
        });
        assert_eq!(message_body(&state), None);
        assert_eq!(message_body(&blank), None);
    }

    #[test]
    fn text_of_reads_sender_and_time() {
        let event = json!({
            "type": "m.room.message", "sender": "@alice:x",
            "origin_server_ts": 1_700_000_000_123u64,
            "content": { "msgtype": "m.text", "body": "hi" }
        });
        assert_eq!(
            text_of(&event),
            Some(Text {
                sender: UserId::from("@alice:x"),
                ts_ms: 1_700_000_000_123,
                body: "hi".to_owned(),
            })
        );
    }

    #[test]
    fn text_of_without_timestamp_is_zero() {
        let event = json!({
            "type": "m.room.message", "sender": "@alice:x",
            "content": { "msgtype": "m.text", "body": "hi" }
        });
        assert_eq!(text_of(&event).map(|text| text.ts_ms), Some(0));
    }

    #[test]
    fn text_of_without_sender_is_none() {
        let event = json!({
            "type": "m.room.message",
            "content": { "msgtype": "m.text", "body": "hi" }
        });
        assert_eq!(text_of(&event), None);
    }

    // --- Entry points ----------------------------------------------------------------------

    /// A logged-in mock client on a fresh mock server (the server must outlive the client).
    async fn mock_client() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        (server, client)
    }

    fn ctx_with(dir: &std::path::Path, client: Option<Client>) -> CoreCtx {
        let (events, _rx) = tokio::sync::broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir), events);
        ctx.set_client(client);
        ctx
    }

    #[tokio::test]
    async fn search_fails_without_client() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_with(dir.path(), None);

        let result = search(&ctx, "hello", &SearchScope::AllRooms, 0, 20, 0).await;

        assert!(matches!(result, Err(SearchError::NoClient)), "{result:?}");
    }

    #[tokio::test]
    async fn search_unknown_room_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = mock_client().await;
        let ctx = ctx_with(dir.path(), Some(client));
        let scope = SearchScope::Room(RoomId::from("!nope:localhost"));

        let result = search(&ctx, "hello", &scope, 0, 20, 0).await;

        assert!(
            matches!(result, Err(SearchError::UnknownRoom)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn search_invalid_room_id_is_other() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = mock_client().await;
        let ctx = ctx_with(dir.path(), Some(client));
        let scope = SearchScope::Room(RoomId::from("not a room"));

        let result = search(&ctx, "hello", &scope, 0, 20, 0).await;

        assert!(
            matches!(&result, Err(SearchError::InvalidRoom(id)) if id == "not a room"),
            "{result:?}"
        );
        assert!(matches!(
            result.err().map(|err| err.kind()),
            Some(crate::api::ErrorKind::Other(_))
        ));
    }

    #[tokio::test]
    async fn search_empty_query_is_an_empty_page() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = mock_client().await;
        let ctx = ctx_with(dir.path(), Some(client));

        let page = search(&ctx, "  ", &SearchScope::AllRooms, 0, 20, 0)
            .await
            .unwrap();

        assert!(page.hits.is_empty());
        assert_eq!(page.next_offset, None);
    }

    #[tokio::test]
    async fn search_all_rooms_without_joined_rooms_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = mock_client().await;
        let ctx = ctx_with(dir.path(), Some(client));

        let page = search(&ctx, "hello", &SearchScope::AllRooms, 0, 20, 0)
            .await
            .unwrap();

        assert!(page.hits.is_empty());
        assert_eq!(page.next_offset, None);
    }

    #[tokio::test]
    async fn search_room_the_user_left_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client) = mock_client().await;
        sync_room(&server, &client, "leave", LEFT_ROOM).await;
        let ctx = ctx_with(dir.path(), Some(client));
        let scope = SearchScope::Room(RoomId::from(LEFT_ROOM));

        let result = search(&ctx, "hello", &scope, 0, 20, 0).await;

        assert!(
            matches!(result, Err(SearchError::UnknownRoom)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn search_room_that_was_never_indexed_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client) = mock_client().await;
        sync_joined_room(&server, &client).await;
        let ctx = ctx_with(dir.path(), Some(client));
        let scope = SearchScope::Room(RoomId::from(ROOM));

        let page = search(&ctx, "hello", &scope, 0, 20, 0).await.unwrap();

        assert!(page.hits.is_empty());
        assert_eq!(page.next_offset, None);
    }

    /// A text message event as a sync timeline item.
    fn text_event(n: usize, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": format!("$e{n}:localhost"),
            "sender": "@bob:localhost",
            "origin_server_ts": 1_700_000_000_000u64 + n as u64,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// An edit of the message `original` with `body`.
    fn edit_event(id: &str, original: &str, body: &str, ts: u64) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@bob:localhost",
            "origin_server_ts": ts,
            "content": {
                "msgtype": "m.text",
                "body": format!("* {body}"),
                "m.new_content": { "msgtype": "m.text", "body": body },
                "m.relates_to": { "rel_type": "m.replace", "event_id": original },
            },
        })
    }

    /// A redaction of `target`.
    fn redaction_event(id: &str, target: &str, ts: u64) -> Value {
        json!({
            "type": "m.room.redaction",
            "event_id": id,
            "sender": "@bob:localhost",
            "origin_server_ts": ts,
            "redacts": target,
            "content": {},
        })
    }

    /// A plain text message as the homeserver returns it in a `/search` result.
    fn server_text_event(id: &str, body: &str, ts: u64) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "room_id": ROOM,
            "sender": "@bob:localhost",
            "origin_server_ts": ts,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// An edit of the message `original` as the homeserver returns it in a `/search` result.
    fn server_edit_event(id: &str, original: &str, body: &str, ts: u64) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "room_id": ROOM,
            "sender": "@bob:localhost",
            "origin_server_ts": ts,
            "content": {
                "msgtype": "m.text",
                "body": format!("* {body}"),
                "m.new_content": { "msgtype": "m.text", "body": body },
                "m.relates_to": { "rel_type": "m.replace", "event_id": original },
            },
        })
    }

    /// Mounts a `/search` answer with `results` as the matching events.
    async fn mock_server_search(server: &MatrixMockServer, results: Vec<Value>) {
        server.server().reset().await;
        let count = results.len();
        let results: Vec<Value> = results
            .into_iter()
            .map(|event| json!({ "rank": 1.0, "result": event, "context": {} }))
            .collect();
        let body = json!({
            "search_categories": { "room_events": { "count": count, "results": results } }
        });
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
    }

    /// Syncs once with `events` as the timeline of the joined `ROOM`.
    async fn sync_timeline(server: &MatrixMockServer, client: &Client, events: Vec<Value>) {
        sync_timeline_batch(server, client, "s1", events).await;
    }

    /// Syncs once, `batch` as the next batch, with `events` as the timeline of the joined `ROOM`.
    async fn sync_timeline_batch(
        server: &MatrixMockServer,
        client: &Client,
        batch: &str,
        events: Vec<Value>,
    ) {
        let body = json!({
            "next_batch": batch,
            "rooms": { "join": { ROOM: {
                "state": { "events": [] },
                "timeline": { "events": events, "limited": false, "prev_batch": "p0" },
            } } }
        });
        server.server().reset().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
    }

    /// The local hits of `query` in `ROOM`, on a fresh core context.
    async fn local_hits(dir: &std::path::Path, client: Client, query: &str) -> Vec<SearchHit> {
        let ctx = ctx_with(dir, Some(client));
        let scope = SearchScope::Room(RoomId::from(ROOM));
        search(&ctx, query, &scope, 0, 20, 0).await.unwrap().hits
    }

    #[tokio::test]
    async fn live_edit_replaces_the_original_text_and_id() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(&server, &client, vec![text_event(1, "rescfind old")]).await;
        let edited_ts = 1_700_100_000_000u64;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rescfind new",
                edited_ts,
            )],
        )
        .await;

        let old = local_hits(dir.path(), client.clone(), "old").await;
        assert!(old.is_empty(), "the old text still matches: {old:?}");
        let hits = local_hits(dir.path(), client, "rescfind").await;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].event, EventId::from("$e1:localhost"));
        assert_eq!(hits[0].body, "rescfind new");
        assert_eq!(hits[0].ts_ms, 1_700_000_000_001);
    }

    #[tokio::test]
    async fn edit_seen_before_original_is_indexed_once_with_latest_text() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        let edited_ts = 1_700_100_000_000u64;
        sync_timeline(
            &server,
            &client,
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rescfind new",
                edited_ts,
            )],
        )
        .await;
        sync_timeline_batch(&server, &client, "s2", vec![text_event(1, "rescfind old")]).await;

        let old = local_hits(dir.path(), client.clone(), "old").await;
        assert!(old.is_empty(), "the old text still matches: {old:?}");
        let hits = local_hits(dir.path(), client, "rescfind").await;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].event, EventId::from("$e1:localhost"));
        assert_eq!(hits[0].body, "rescfind new");
    }

    #[tokio::test]
    async fn redaction_removes_an_edited_message() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(&server, &client, vec![text_event(1, "rescfind old")]).await;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rescfind new",
                1_700_100_000_000,
            )],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s3",
            vec![redaction_event(
                "$red:localhost",
                "$e1:localhost",
                1_700_200_000_000,
            )],
        )
        .await;

        let hits = local_hits(dir.path(), client, "rescfind").await;
        assert!(hits.is_empty(), "{hits:?}");
    }

    #[tokio::test]
    async fn edited_message_old_word_dropped_from_server_hits() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(
            &server,
            &client,
            vec![text_event(1, "rq6-30 oldword-alpha")],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rq6-30 newword-beta",
                1_700_100_000_000,
            )],
        )
        .await;

        // The server still returns the original event for the old word after the edit.
        mock_server_search(
            &server,
            vec![server_text_event(
                "$e1:localhost",
                "rq6-30 oldword-alpha",
                1_700_000_000_001,
            )],
        )
        .await;
        let ctx = ctx_with(dir.path(), Some(client.clone()));
        let scope = SearchScope::Room(RoomId::from(ROOM));
        let old = super::super::server::search(&ctx, "oldword-alpha", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert!(
            old.is_empty(),
            "the old word still matched a server hit after edit: {old:?}"
        );

        // The same stale server hit for the new word is kept, with the latest text.
        mock_server_search(
            &server,
            vec![server_text_event(
                "$e1:localhost",
                "rq6-30 oldword-alpha",
                1_700_000_000_001,
            )],
        )
        .await;
        let hits = super::super::server::search(&ctx, "newword-beta", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].event, EventId::from("$e1:localhost"));
        assert_eq!(hits[0].body, "rq6-30 newword-beta");

        let local_old = local_hits(dir.path(), client.clone(), "oldword-alpha").await;
        assert!(local_old.is_empty(), "{local_old:?}");
        let local_new = local_hits(dir.path(), client, "newword-beta").await;
        assert_eq!(local_new.len(), 1, "{local_new:?}");
        assert_eq!(local_new[0].event, EventId::from("$e1:localhost"));
        assert_eq!(local_new[0].body, "rq6-30 newword-beta");
    }

    #[tokio::test]
    async fn redacted_original_drops_edited_message_for_both_words() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(
            &server,
            &client,
            vec![text_event(1, "rq6-30 oldword-alpha")],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rq6-30 newword-beta",
                1_700_100_000_000,
            )],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s3",
            vec![redaction_event(
                "$red:localhost",
                "$e1:localhost",
                1_700_200_000_000,
            )],
        )
        .await;

        let ctx = ctx_with(dir.path(), Some(client.clone()));
        let scope = SearchScope::Room(RoomId::from(ROOM));
        mock_server_search(
            &server,
            vec![server_text_event(
                "$e1:localhost",
                "rq6-30 oldword-alpha",
                1_700_000_000_001,
            )],
        )
        .await;
        let old = super::super::server::search(&ctx, "oldword-alpha", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert!(old.is_empty(), "redacted message matched old word: {old:?}");

        mock_server_search(
            &server,
            vec![server_edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rq6-30 newword-beta",
                1_700_100_000_000,
            )],
        )
        .await;
        let new = super::super::server::search(&ctx, "newword-beta", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert!(new.is_empty(), "redacted message matched new word: {new:?}");

        let local_old = local_hits(dir.path(), client.clone(), "oldword-alpha").await;
        assert!(local_old.is_empty(), "{local_old:?}");
        let local_new = local_hits(dir.path(), client, "newword-beta").await;
        assert!(local_new.is_empty(), "{local_new:?}");
    }

    #[tokio::test]
    async fn redacted_edit_falls_back_to_the_previous_text() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(
            &server,
            &client,
            vec![text_event(1, "rq6-30 oldword-alpha")],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rq6-30 newword-beta",
                1_700_100_000_000,
            )],
        )
        .await;
        sync_timeline_batch(
            &server,
            &client,
            "s3",
            vec![redaction_event(
                "$red:localhost",
                "$edit:localhost",
                1_700_200_000_000,
            )],
        )
        .await;

        // A stale server hit on the edit no longer matches the new word, and searching the
        // previous word shows the previous text again.
        mock_server_search(
            &server,
            vec![server_edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rq6-30 newword-beta",
                1_700_100_000_000,
            )],
        )
        .await;
        let ctx = ctx_with(dir.path(), Some(client.clone()));
        let scope = SearchScope::Room(RoomId::from(ROOM));
        let new = super::super::server::search(&ctx, "newword-beta", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert!(new.is_empty(), "redacted edit still matched: {new:?}");

        let old = super::super::server::search(&ctx, "oldword-alpha", &scope, None, 0)
            .await
            .unwrap()
            .hits;
        assert_eq!(old.len(), 1, "{old:?}");
        assert_eq!(old[0].event, EventId::from("$e1:localhost"));
        assert_eq!(old[0].body, "rq6-30 oldword-alpha");

        let local_new = local_hits(dir.path(), client.clone(), "newword-beta").await;
        assert!(
            local_new.is_empty(),
            "redacted edit still indexed: {local_new:?}"
        );
        let local_old = local_hits(dir.path(), client, "oldword-alpha").await;
        assert_eq!(local_old.len(), 1, "{local_old:?}");
        assert_eq!(local_old[0].event, EventId::from("$e1:localhost"));
        assert_eq!(local_old[0].body, "rq6-30 oldword-alpha");
    }

    #[tokio::test]
    async fn backfill_after_an_edit_keeps_one_hit_with_the_latest_text() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        let body = json!({
            "next_batch": "s1",
            "rooms": { "join": { ROOM: {
                "state": { "events": [] },
                "timeline": {
                    "events": [edit_event(
                        "$edit:localhost",
                        "$e1:localhost",
                        "rescfind new",
                        1_700_100_000_000,
                    )],
                    "limited": true,
                    "prev_batch": "p0",
                },
            } } }
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        let chunk = json!({
            "start": "p0",
            "chunk": [text_event(1, "rescfind old")],
            "state": [],
        });
        Mock::given(method("GET"))
            .and(path(format!("/_matrix/client/v3/rooms/{ROOM}/messages")))
            .respond_with(ResponseTemplate::new(200).set_body_json(chunk))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
        let room = client
            .get_room(&matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
            .unwrap();
        super::super::crawler::crawl_room_for_test(&client, &room).await;

        let old = local_hits(dir.path(), client.clone(), "old").await;
        assert!(old.is_empty(), "the old text still matches: {old:?}");
        let hits = local_hits(dir.path(), client, "rescfind").await;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].event, EventId::from("$e1:localhost"));
        assert_eq!(hits[0].body, "rescfind new");
    }

    #[tokio::test]
    async fn crawl_after_a_live_edit_keeps_one_hit() {
        let (server, client) = mock_client().await;
        let dir = tempfile::tempdir().unwrap();
        sync_timeline(&server, &client, vec![text_event(1, "rescfind old")]).await;
        sync_timeline_batch(
            &server,
            &client,
            "s2",
            vec![edit_event(
                "$edit:localhost",
                "$e1:localhost",
                "rescfind new",
                1_700_100_000_000,
            )],
        )
        .await;
        Mock::given(method("GET"))
            .and(path(format!("/_matrix/client/v3/rooms/{ROOM}/messages")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "start": "p0", "chunk": [], "state": []
            })))
            .mount(server.server())
            .await;
        let room = client
            .get_room(&matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
            .unwrap();
        super::super::crawler::crawl_room_for_test(&client, &room).await;

        let old = local_hits(dir.path(), client.clone(), "old").await;
        assert!(old.is_empty(), "the old text still matches: {old:?}");
        let hits = local_hits(dir.path(), client, "rescfind").await;
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].event, EventId::from("$e1:localhost"));
        assert_eq!(hits[0].body, "rescfind new");
    }

    #[tokio::test]
    async fn index_holds_every_message_of_one_sync() {
        let (server, client) = mock_client().await;
        let events = (1..=4)
            .map(|n| text_event(n, &format!("rescfind {n}")))
            .collect();
        sync_timeline(&server, &client, events).await;
        let room = client
            .get_room(&matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
            .unwrap();

        let hits = room.search("rescfind", 20, None).await.unwrap();

        assert_eq!(hits.events.len(), 4, "{hits:?}");
    }

    #[tokio::test]
    async fn index_holds_every_message_after_back_pagination() {
        let (server, client) = mock_client().await;
        let body = json!({
            "next_batch": "s1",
            "rooms": { "join": { ROOM: {
                "state": { "events": [] },
                "timeline": { "events": [text_event(4, "rescfind 4")], "limited": true, "prev_batch": "p0" },
            } } }
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        let chunk = json!({
            "start": "p0",
            "chunk": [
                text_event(3, "rescfind 3"), text_event(2, "rescfind 2"), text_event(1, "rescfind 1"),
                { "type": "m.room.create", "event_id": "$c:localhost", "sender": "@bob:localhost", "state_key": "", "origin_server_ts": 1, "content": {} },
            ],
            "state": [],
        });
        Mock::given(method("GET"))
            .and(path(format!("/_matrix/client/v3/rooms/{ROOM}/messages")))
            .respond_with(ResponseTemplate::new(200).set_body_json(chunk))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
        let room = client
            .get_room(&matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
            .unwrap();
        super::super::crawler::crawl_room_for_test(&client, &room).await;

        let hits = room.search("rescfind", 20, None).await.unwrap();

        assert_eq!(hits.events.len(), 4, "{hits:?}");
    }

    /// Events the room cache already holds when the index does not (a lost update, an index
    /// deleted or rebuilt): the crawl indexes them.
    #[tokio::test]
    async fn crawl_indexes_events_cached_but_not_indexed() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("store");
        let first = server
            .client_builder()
            .on_builder(|b| b.sqlite_store(&store, None))
            .build()
            .await;
        let events = (1..=4)
            .map(|n| text_event(n, &format!("rescfind {n}")))
            .collect();
        sync_timeline(&server, &first, events).await;
        {
            let room = first
                .get_room(&matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
                .unwrap();
            let (cache, _h) = room.event_cache().await.unwrap();
            eprintln!("DBG first cached {}", cache.events().await.unwrap().len());
        }
        drop(first);
        eprintln!(
            "DBG files {:?}",
            std::fs::read_dir(&store)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect::<Vec<_>>()
        );
        // Same stores, a new client: its search index (in memory) starts empty.
        let client = server
            .client_builder()
            .on_builder(|b| b.sqlite_store(&store, None))
            .build()
            .await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        let room = client
            .get_room(&room_id)
            .expect("room kept by the state store");
        Mock::given(method("GET"))
            .and(path(format!("/_matrix/client/v3/rooms/{ROOM}/messages")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "start": "p0", "chunk": [], "state": []
            })))
            .mount(server.server())
            .await;
        assert!(
            room.search("rescfind", 20, None)
                .await
                .unwrap()
                .events
                .is_empty()
        );

        super::super::crawler::crawl_room_for_test(&client, &room).await;

        let hits = room.search("rescfind", 20, None).await.unwrap();
        assert_eq!(hits.events.len(), 4, "{hits:?}");
    }

    const ROOM: &str = "!room:localhost";
    const LEFT_ROOM: &str = "!left:localhost";

    /// Syncs `client` once with one joined room (no timeline), so the room is known to it.
    async fn sync_joined_room(server: &MatrixMockServer, client: &Client) {
        sync_room(server, client, "join", ROOM).await;
    }

    /// Syncs `client` once with `room` under `section` (`join` or `leave`), no timeline events.
    async fn sync_room(server: &MatrixMockServer, client: &Client, section: &str, room: &str) {
        let body = json!({
            "next_batch": "s1",
            "rooms": {
                section: {
                    room: {
                        "state": { "events": [] },
                        "timeline": { "events": [], "limited": false, "prev_batch": "p0" },
                    }
                }
            }
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
    }
}
