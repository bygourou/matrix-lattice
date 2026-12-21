//! Server-side search, `POST /search` (4.12): unencrypted rooms only.

use matrix_sdk::ruma::api::client::search::search_events::v3::{
    Categories, Criteria, OrderBy, Request, SearchKeys,
};
use matrix_sdk::ruma::events::AnyTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId, UInt};
use matrix_sdk::{Client, Room};
use serde_json::Value;

use super::resolve::{latest_message, still_matches};
use super::{SearchError, ServerPage};
use crate::api::search::{HitSource, SearchHit, SearchLine, SearchScope};
use crate::api::{EventId, RoomId, UserId};
use crate::ctx::CoreCtx;

/// Most messages asked before and after each hit (the contract caps it at 5 too).
const MAX_CONTEXT: u8 = 5;

/// One page of server hits; `token` is the previous page's `next_token`.
pub(super) async fn search(
    ctx: &CoreCtx,
    query: &str,
    scope: &SearchScope,
    token: Option<&str>,
    context: u8,
) -> Result<ServerPage, SearchError> {
    let client = ctx.client().ok_or(SearchError::NoClient)?;
    let request = request_of(query, scope, token, context)?;
    let response = client.send(request).await?;
    let room_events = response.search_categories.room_events;
    let hits: Vec<SearchHit> = room_events
        .results
        .iter()
        .filter_map(|result| {
            let event = result.result.as_ref()?.deserialize_as::<Value>().ok()?;
            let before = values_of(&result.context.events_before);
            let after = values_of(&result.context.events_after);
            hit_of(&event, result.rank, &before, &after)
        })
        .collect();
    let hits = keep_latest_hits(&client, query, hits).await;
    Ok(ServerPage {
        hits,
        next_token: room_events.next_batch,
    })
}

/// Drops server hits whose message is redacted or whose latest edit no longer matches the
/// query, and refreshes the others with the latest text. The server indexes raw events (the
/// original text stays matched after an edit, and an edit survives the redaction of its
/// original), so the hit is checked against the room's current state when the room is known.
async fn keep_latest_hits(client: &Client, query: &str, hits: Vec<SearchHit>) -> Vec<SearchHit> {
    let checked = hits.into_iter().map(|hit| keep_latest(client, query, hit));
    futures_util::future::join_all(checked)
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// One server hit refreshed with its latest text, or `None` when it must be dropped. A hit
/// whose event cannot be loaded is kept as the server sent it.
async fn keep_latest(client: &Client, query: &str, mut hit: SearchHit) -> Option<SearchHit> {
    let Some(room) = room_of(client, &hit.room) else {
        return Some(hit);
    };
    let event_id = OwnedEventId::try_from(hit.event.as_str()).ok()?;
    match latest_message(&room, &event_id).await {
        Ok(Some(text)) if still_matches(Some(&hit.body), &text.body, query) => {
            hit.sender = text.sender;
            hit.ts_ms = text.ts_ms;
            hit.body = text.body;
            Some(hit)
        }
        Ok(Some(_)) => {
            tracing::debug!(room = %room.room_id(), event = %event_id, "server hit dropped: latest text does not match the query");
            None
        }
        Ok(None) => {
            tracing::debug!(room = %room.room_id(), event = %event_id, "server hit dropped: event is redacted");
            None
        }
        Err(err) => {
            tracing::warn!(room = %room.room_id(), event = %event_id, error = %err, "server hit kept unchecked: event not loaded");
            Some(hit)
        }
    }
}

/// The room of a hit when the client knows it.
fn room_of(client: &Client, room_id: &RoomId) -> Option<Room> {
    let room_id = matrix_sdk::ruma::RoomId::parse(room_id.as_str()).ok()?;
    client.get_room(&room_id)
}

/// Builds the `/search` request: plain-text bodies, newest first, in one room when the scope
/// names one, with `context` messages around each hit.
fn request_of(
    query: &str,
    scope: &SearchScope,
    token: Option<&str>,
    context: u8,
) -> Result<Request, SearchError> {
    let mut criteria = Criteria::new(query.to_owned());
    criteria.keys = Some(vec![SearchKeys::ContentBody]);
    criteria.order_by = Some(OrderBy::Recent);
    criteria.filter.rooms = match scope {
        SearchScope::Room(room) => {
            let id = OwnedRoomId::try_from(room.as_str())
                .map_err(|_| SearchError::InvalidRoom(room.as_str().to_owned()))?;
            Some(vec![id])
        }
        SearchScope::AllRooms => None,
    };
    let limit = UInt::from(u32::from(context.min(MAX_CONTEXT)));
    criteria.event_context.before_limit = limit;
    criteria.event_context.after_limit = limit;
    let mut categories = Categories::new();
    categories.room_events = Some(criteria);
    let mut request = Request::new(categories);
    request.next_batch = token.map(str::to_owned);
    Ok(request)
}

/// The events of a context, as JSON. Events that do not parse are dropped.
fn values_of(events: &[Raw<AnyTimelineEvent>]) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| event.deserialize_as::<Value>().ok())
        .collect()
}

/// Maps one result to a hit. `before` is in server order (reverse-chronological, closest
/// first); `after` is chronological. `None` when the hit is not a plain text message.
fn hit_of(
    event: &Value,
    rank: Option<f64>,
    before: &[Value],
    after: &[Value],
) -> Option<SearchHit> {
    let text = text_of(event)?;
    Some(SearchHit {
        room: RoomId::from(text.room),
        event: EventId::from(text.event),
        sender: UserId::from(text.sender),
        // Filled by `names::fill` once the hits are merged.
        sender_name: None,
        ts_ms: text.ts_ms,
        body: text.body,
        // The rank is only comparable inside this search, not across sources.
        score: rank.map(|rank| rank as f32),
        source: HitSource::Server,
        before: before.iter().rev().filter_map(line_of).collect(),
        after: after.iter().filter_map(line_of).collect(),
    })
}

/// One context message, or `None` when it is not a plain text message.
fn line_of(event: &Value) -> Option<SearchLine> {
    let text = text_of(event)?;
    Some(SearchLine {
        sender: UserId::from(text.sender),
        sender_name: None,
        body: text.body,
    })
}

/// The fields of a plain text message that a hit needs.
struct Text {
    room: String,
    event: String,
    sender: String,
    ts_ms: u64,
    body: String,
}

/// Reads a plain text message: an `m.room.message` with a text, emote or notice `msgtype`.
/// An edit gives its new body and the id of the original event, as the local index does.
/// Encrypted events, media and other types give `None`.
fn text_of(event: &Value) -> Option<Text> {
    if event.get("type")?.as_str()? != "m.room.message" {
        return None;
    }
    let content = event.get("content")?;
    if !matches!(
        content.get("msgtype")?.as_str()?,
        "m.text" | "m.emote" | "m.notice"
    ) {
        return None;
    }
    let (body, event_id) = match content.get("m.new_content") {
        Some(new_content) => {
            let original = content.get("m.relates_to")?.get("event_id")?.as_str()?;
            (new_content.get("body")?.as_str()?, original)
        }
        None => (
            content.get("body")?.as_str()?,
            event.get("event_id")?.as_str()?,
        ),
    };
    Some(Text {
        room: event.get("room_id")?.as_str()?.to_owned(),
        event: event_id.to_owned(),
        sender: event.get("sender")?.as_str()?.to_owned(),
        ts_ms: event.get("origin_server_ts")?.as_u64()?,
        body: body.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{
        body_partial_json, method, path, query_param, query_param_is_missing,
    };
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_util;

    const ROOM: &str = "!room:example.org";
    const SEARCH_PATH: &str = "/_matrix/client/v3/search";

    /// A context whose client is logged in against the mock server.
    async fn logged_in_ctx(server: &MatrixMockServer, dir: &Path) -> CoreCtx {
        let client = server.client_builder().build().await;
        let (tx, _rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        ctx
    }

    /// A plain text message as the server returns it inside a result.
    fn text_event(id: &str, ts: u64, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "room_id": ROOM,
            "sender": "@alice:example.org",
            "origin_server_ts": ts,
            "content": {"msgtype": "m.text", "body": body}
        })
    }

    /// A `/search` answer: one hit with context, one unresolved result, one encrypted event.
    fn canned_response(next_batch: Option<&str>) -> Value {
        let mut room_events = json!({
            "count": 3,
            "results": [
                {
                    "rank": 0.5,
                    "result": text_event("$hit", 2000, "the rust hit"),
                    "context": {
                        "events_before": [
                            text_event("$newer", 1900, "newer before"),
                            text_event("$older", 1800, "older before")
                        ],
                        "events_after": [text_event("$after", 2100, "after")],
                        "profile_info": {}
                    }
                },
                {"rank": 0.2, "result": null, "context": {}},
                {
                    "rank": 0.1,
                    "result": {
                        "type": "m.room.encrypted",
                        "event_id": "$enc",
                        "room_id": ROOM,
                        "sender": "@alice:example.org",
                        "origin_server_ts": 2200,
                        "content": {
                            "algorithm": "m.megolm.v1.aes-sha2",
                            "ciphertext": "AAAA",
                            "session_id": "s",
                            "sender_key": "k"
                        }
                    },
                    "context": {}
                }
            ]
        });
        if let Some(token) = next_batch {
            room_events["next_batch"] = json!(token);
        }
        json!({ "search_categories": { "room_events": room_events } })
    }

    #[tokio::test]
    async fn search_sends_term_room_filter_order_and_token() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .and(query_param("next_batch", "tok1"))
            .and(body_partial_json(json!({
                "search_categories": {"room_events": {
                    "search_term": "rust",
                    "keys": ["content.body"],
                    "order_by": "recent",
                    "filter": {"rooms": [ROOM]},
                    "event_context": {"before_limit": 2, "after_limit": 2}
                }}
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(canned_response(None)))
            .expect(1)
            .mount(server.server())
            .await;
        let scope = SearchScope::Room(RoomId::from(ROOM));

        let page = search(&ctx, "rust", &scope, Some("tok1"), 2).await.unwrap();

        assert_eq!(page.hits.len(), 1);
    }

    #[tokio::test]
    async fn search_maps_hit_with_context_and_next_batch() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(canned_response(Some("n2"))))
            .mount(server.server())
            .await;

        let page = search(&ctx, "rust", &SearchScope::AllRooms, None, 5)
            .await
            .unwrap();

        // The unresolved result and the encrypted event are skipped.
        assert_eq!(page.hits.len(), 1);
        let hit = &page.hits[0];
        assert_eq!(hit.room, RoomId::from(ROOM));
        assert_eq!(hit.event, EventId::from("$hit"));
        assert_eq!(hit.sender, UserId::from("@alice:example.org"));
        assert_eq!(hit.ts_ms, 2000);
        assert_eq!(hit.body, "the rust hit");
        assert_eq!(hit.score, Some(0.5));
        assert_eq!(hit.source, HitSource::Server);
        // Server order is reverse-chronological; the hit lists the oldest first.
        let before: Vec<&str> = hit.before.iter().map(|line| line.body.as_str()).collect();
        assert_eq!(before, ["older before", "newer before"]);
        let after: Vec<&str> = hit.after.iter().map(|line| line.body.as_str()).collect();
        assert_eq!(after, ["after"]);
        assert_eq!(page.next_token.as_deref(), Some("n2"));
    }

    #[tokio::test]
    async fn search_without_next_batch_sends_no_token_and_ends() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .and(query_param_is_missing("next_batch"))
            .respond_with(ResponseTemplate::new(200).set_body_json(canned_response(None)))
            .expect(1)
            .mount(server.server())
            .await;

        let page = search(&ctx, "rust", &SearchScope::AllRooms, None, 0)
            .await
            .unwrap();

        assert_eq!(page.next_token, None);
    }

    #[tokio::test]
    async fn search_http_error_is_http() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let ctx = logged_in_ctx(&server, dir.path()).await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .mount(server.server())
            .await;

        let err = search(&ctx, "rust", &SearchScope::AllRooms, None, 0)
            .await
            .unwrap_err();

        assert!(matches!(err, SearchError::Http(_)), "{err:?}");
    }

    #[tokio::test]
    async fn search_without_client_is_not_logged_in() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);

        let err = search(&ctx, "rust", &SearchScope::AllRooms, None, 0)
            .await
            .unwrap_err();

        assert!(matches!(err, SearchError::NoClient), "{err:?}");
    }

    #[test]
    fn request_rejects_invalid_room_scope() {
        let scope = SearchScope::Room(RoomId::from("not a room"));

        let err = request_of("rust", &scope, None, 0).unwrap_err();

        assert!(matches!(err, SearchError::InvalidRoom(room) if room == "not a room"));
    }

    #[test]
    fn request_clamps_context_to_five() {
        let request = request_of("rust", &SearchScope::AllRooms, None, 9).unwrap();

        let criteria = request.search_categories.room_events.unwrap();
        assert_eq!(criteria.event_context.before_limit, UInt::from(5u32));
        assert_eq!(criteria.event_context.after_limit, UInt::from(5u32));
    }

    #[test]
    fn request_all_rooms_has_no_room_filter_and_carries_token() {
        let request = request_of("rust", &SearchScope::AllRooms, Some("t"), 0).unwrap();

        assert_eq!(request.next_batch.as_deref(), Some("t"));
        let criteria = request.search_categories.room_events.unwrap();
        assert_eq!(criteria.filter.rooms, None);
        assert_eq!(criteria.event_context.before_limit, UInt::from(0u32));
    }

    #[test]
    fn hit_of_edit_uses_new_body_and_original_id() {
        let edit = json!({
            "type": "m.room.message",
            "event_id": "$edit",
            "room_id": ROOM,
            "sender": "@alice:example.org",
            "origin_server_ts": 3000,
            "content": {
                "msgtype": "m.text",
                "body": "* fixed rust",
                "m.new_content": {"msgtype": "m.text", "body": "fixed rust"},
                "m.relates_to": {"rel_type": "m.replace", "event_id": "$orig"}
            }
        });

        let hit = hit_of(&edit, None, &[], &[]).unwrap();

        assert_eq!(hit.body, "fixed rust");
        assert_eq!(hit.event, EventId::from("$orig"));
        assert_eq!(hit.score, None);
    }

    #[test]
    fn hit_of_skips_encrypted_media_and_incomplete_events() {
        let encrypted = json!({"type": "m.room.encrypted", "event_id": "$e", "room_id": ROOM,
            "sender": "@a:example.org", "origin_server_ts": 1, "content": {}});
        let image = json!({"type": "m.room.message", "event_id": "$i", "room_id": ROOM,
            "sender": "@a:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.image", "body": "cat.png"}});
        let no_id = json!({"type": "m.room.message", "room_id": ROOM,
            "sender": "@a:example.org", "origin_server_ts": 1,
            "content": {"msgtype": "m.text", "body": "hi"}});

        assert!(hit_of(&encrypted, None, &[], &[]).is_none());
        assert!(hit_of(&image, None, &[], &[]).is_none());
        assert!(hit_of(&no_id, None, &[], &[]).is_none());
    }
}
