//! The Notifications panel: one page of the account's past notifications, read from the server
//! (`GET /notifications`). The server keeps the history; the core only converts it.
//!
//! The Mentions tab also merges the highlights the client counts in the encrypted rooms. The
//! server cannot read the content of an encrypted event, so a pill there never reaches its list.

use crate::event_cache_ext::RoomEventCacheExt as _;
use std::cmp::Reverse;
use std::collections::HashSet;

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::push::get_notifications::v3::{Notification, Request};
use matrix_sdk::ruma::push::Action;
use matrix_sdk::{Client, Room};

use crate::api::rooms::{NotificationEntry, RoomsEvt};
use crate::api::{Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::notify::{OTHER_BODY, body_of, readable, sender_name};
use super::{RoomsError, report};

/// Notifications asked per page.
const PAGE_SIZE: u32 = 20;
/// The server filter that keeps only the highlighting notifications.
const HIGHLIGHT_ONLY: &str = "highlight";
/// Local highlights kept per call, newest first: the bound on the scan of the event caches.
const LOCAL_CAP: usize = 100;

/// Answers `RoomsEvt::Notifications` with one page, or reports the failure.
pub(super) async fn list(
    request: RequestId,
    from: Option<String>,
    only_highlight: bool,
    ctx: &CoreCtx,
) {
    match read_page(from, only_highlight, ctx).await {
        Ok((items, next)) => ctx.emit(Event::Rooms(RoomsEvt::Notifications {
            request,
            items,
            next,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "notifications list failed");
            report(request, &err, ctx);
        }
    }
}

/// One page of entries, and the token of the next page.
async fn read_page(
    from: Option<String>,
    only_highlight: bool,
    ctx: &CoreCtx,
) -> Result<(Vec<NotificationEntry>, Option<String>), RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let first_page = from.is_none();
    let mut request = Request::new();
    request.from = from;
    request.limit = Some(UInt::from(PAGE_SIZE));
    if only_highlight {
        request.only = Some(HIGHLIGHT_ONLY.to_owned());
    }
    let response = client.send(request).await?;
    let mut items = Vec::with_capacity(response.notifications.len());
    for notification in &response.notifications {
        if let Some(entry) = to_vm(notification, &client).await {
            items.push(entry);
        }
    }
    if only_highlight {
        let local = local_highlights(&client).await;
        items = merge(local, items, first_page);
    }
    Ok((items, response.next_token))
}

/// Merges the local highlights into a server page, newest first. The first page shows every local
/// highlight; a server entry of the same event stands for it. Later pages drop the server entries
/// whose event the first page already showed, so no event is listed twice.
fn merge(
    local: Vec<NotificationEntry>,
    server: Vec<NotificationEntry>,
    first_page: bool,
) -> Vec<NotificationEntry> {
    let mut items = if first_page {
        let server_ids: HashSet<EventId> = server.iter().map(|entry| entry.event.clone()).collect();
        let mut items = server;
        items.extend(
            local
                .into_iter()
                .filter(|entry| !server_ids.contains(&entry.event)),
        );
        items
    } else {
        let local_ids: HashSet<EventId> = local.iter().map(|entry| entry.event.clone()).collect();
        server
            .into_iter()
            .filter(|entry| !local_ids.contains(&entry.event))
            .collect()
    };
    items.sort_by_key(|entry| Reverse(entry.ts));
    items
}

/// The highlights the client counts in the encrypted rooms, newest first, at most `LOCAL_CAP`.
/// Only the encrypted rooms are read: the server sees the content of the others. The newest
/// highlights are the unread ones: `num_unread_mentions` counts those after the read receipt.
/// Only the events the event cache has loaded are read, so an old highlight may be missing.
async fn local_highlights(client: &Client) -> Vec<NotificationEntry> {
    let mut found = Vec::new();
    for room in client.joined_rooms() {
        if !room.encryption_state().is_encrypted() {
            continue;
        }
        let Ok((cache, _handles)) = room.event_cache().await else {
            continue;
        };
        let unread = usize::try_from(room.num_unread_mentions()).unwrap_or(usize::MAX);
        let mut highlights = Vec::new();
        // The predicate keeps walking, so this reads the whole loaded chunk, newest first.
        let walked = cache
            .rfind_map_event_in_memory_by(|event| {
                if highlights.len() < LOCAL_CAP && is_highlight(event) {
                    highlights.push(event.clone());
                }
                None::<()>
            })
            .await;
        if walked.is_err() {
            continue;
        }
        for (index, event) in highlights.iter().enumerate() {
            if let Some(entry) = to_local_entry(&room, event, index >= unread).await {
                found.push(entry);
            }
        }
    }
    found.sort_by_key(|entry| Reverse(entry.ts));
    found.truncate(LOCAL_CAP);
    found
}

/// Whether the SDK counts the event as a highlight: its push actions include one.
fn is_highlight(event: &TimelineEvent) -> bool {
    event
        .push_actions()
        .is_some_and(|actions| actions.iter().any(Action::is_highlight))
}

/// The entry of a local highlight, read through its room. `None` when the event does not parse.
async fn to_local_entry(
    room: &Room,
    event: &TimelineEvent,
    read: bool,
) -> Option<NotificationEntry> {
    let parsed = event.raw().deserialize().ok()?;
    let sender = parsed.sender().to_owned();
    let room_name = room
        .display_name()
        .await
        .map_or_else(|_| room.room_id().to_string(), |name| name.to_string());
    let sender_name = sender_name(room, &sender).await;
    let body = body_of(&parsed).unwrap_or_else(|| OTHER_BODY.to_owned());
    Some(NotificationEntry {
        room: RoomId::from(room.room_id().as_str()),
        room_name,
        event: EventId::from(parsed.event_id().as_str()),
        sender: UserId::from(sender.as_str()),
        sender_name,
        body,
        ts: u64::from(parsed.origin_server_ts().0),
        is_highlight: true,
        read,
    })
}

/// The contract's view of one notification; `None` when its event does not deserialize.
/// The room and the sender are named from the local state when the room is known, and an
/// encrypted event is read through its room when the keys are known.
async fn to_vm(notification: &Notification, client: &Client) -> Option<NotificationEntry> {
    let event = notification.event.deserialize().ok()?;
    let sender = event.sender().to_owned();
    let event_id = EventId::from(event.event_id().as_str());
    let room = client.get_room(&notification.room_id);
    let (room_name, sender_name, body) = match room {
        Some(room) => {
            let room_name = room
                .display_name()
                .await
                .map_or_else(|_| room.room_id().to_string(), |name| name.to_string());
            let sender_name = sender_name(&room, &sender).await;
            let body = body_of(&readable(&room, &notification.event, event).await)
                .unwrap_or_else(|| OTHER_BODY.to_owned());
            (room_name, sender_name, body)
        }
        None => (
            notification.room_id.to_string(),
            sender.to_string(),
            body_of(&event).unwrap_or_else(|| OTHER_BODY.to_owned()),
        ),
    };

    Some(NotificationEntry {
        room: RoomId::from(notification.room_id.as_str()),
        room_name,
        event: event_id,
        sender: UserId::from(sender.as_str()),
        sender_name,
        body,
        ts: u64::from(notification.ts.0),
        is_highlight: notification.actions.iter().any(Action::is_highlight),
        read: notification.read,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::push::Ruleset;
    use matrix_sdk::ruma::{OwnedDeviceId, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::calls::test_support::{joined_room_of, serve_sync};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const ALICE: &str = "@alice:localhost";
    const TS: u64 = 1_700_000_000_000;
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A logged-in client on a mock server, and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness() -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// A plain text message from Alice in the test room.
    fn text(event_id: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": event_id,
            "sender": ALICE,
            "origin_server_ts": TS,
            "room_id": ROOM,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// A notification of `event`, highlighting or not.
    fn notification(event: Value, highlight: bool, read: bool) -> Value {
        let actions = if highlight {
            json!(["notify", { "set_tweak": "highlight", "value": true }])
        } else {
            json!(["notify"])
        };
        json!({
            "actions": actions,
            "event": event,
            "read": read,
            "room_id": ROOM,
            "ts": TS,
        })
    }

    /// The first answer to a request: the event that carries it.
    async fn answer(h: &mut Harness) -> Event {
        await_event(&mut h.rx, TIMEOUT, |event| {
            matches!(
                event,
                Event::Rooms(RoomsEvt::Notifications { .. }) | Event::Error { .. }
            )
        })
        .await
        .expect("an answer to the request")
    }

    #[tokio::test]
    async fn list_notifications_maps_entries() {
        let mut h = harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .and(query_param("from", "t1"))
            .and(query_param("limit", "20"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_token": "t2",
                "notifications": [notification(text("$msg:localhost", "hello"), true, false)],
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, Some("t1".to_owned()), false, &h.ctx).await;

        let Event::Rooms(RoomsEvt::Notifications {
            request: answered,
            items,
            next,
        }) = answer(&mut h).await
        else {
            panic!("expected the notifications page");
        };
        assert_eq!(answered, request);
        assert_eq!(next.as_deref(), Some("t2"));
        let [item] = items.as_slice() else {
            panic!("expected one entry, got {items:?}");
        };
        assert_eq!(item.room.as_str(), ROOM);
        assert_eq!(item.room_name, ROOM, "unknown room: its ID is shown");
        assert_eq!(item.event.as_str(), "$msg:localhost");
        assert_eq!(item.sender.as_str(), ALICE);
        assert_eq!(
            item.sender_name, ALICE,
            "no display name: the user ID is used"
        );
        assert_eq!(item.body, "hello");
        assert_eq!(item.ts, TS);
        assert!(item.is_highlight);
        assert!(!item.read);
    }

    #[tokio::test]
    async fn list_notifications_sends_only_highlight() {
        let mut h = harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .and(query_param("only", "highlight"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "notifications": [],
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, None, true, &h.ctx).await;

        let Event::Rooms(RoomsEvt::Notifications {
            request: answered,
            items,
            next,
        }) = answer(&mut h).await
        else {
            panic!("expected the notifications page");
        };
        assert_eq!(answered, request);
        assert!(items.is_empty(), "{items:?}");
        assert_eq!(next, None);
    }

    #[tokio::test]
    async fn list_notifications_skips_undecodable_events() {
        let mut h = harness().await;
        // Missing its event ID, so it does not deserialize.
        let broken = json!({ "type": "m.room.message", "sender": ALICE });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "notifications": [
                    notification(broken, false, false),
                    notification(text("$ok:localhost", "fine"), false, true),
                ],
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, None, false, &h.ctx).await;

        let Event::Rooms(RoomsEvt::Notifications { items, .. }) = answer(&mut h).await else {
            panic!("expected the notifications page");
        };
        let [item] = items.as_slice() else {
            panic!("expected one entry, got {items:?}");
        };
        assert_eq!(item.event.as_str(), "$ok:localhost");
        assert!(item.read);
        assert!(!item.is_highlight);
    }

    #[tokio::test]
    async fn list_notifications_reports_server_error() {
        let mut h = harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({
                "errcode": "M_UNKNOWN",
                "error": "boom",
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, None, false, &h.ctx).await;

        let Event::Error {
            area,
            request: answered,
            kind,
        } = answer(&mut h).await
        else {
            panic!("expected an error answer");
        };
        assert_eq!(area, Area::Rooms);
        assert_eq!(answered, Some(request));
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    const BOB: &str = "@bob:localhost";

    /// An entry for the merge tests: only the event, its time and its read state matter.
    fn entry(event_id: &str, ts: u64, read: bool) -> NotificationEntry {
        NotificationEntry {
            room: RoomId::from(ROOM),
            room_name: ROOM.to_owned(),
            event: EventId::from(event_id),
            sender: UserId::from(ALICE),
            sender_name: ALICE.to_owned(),
            body: "hi".to_owned(),
            ts,
            is_highlight: true,
            read,
        }
    }

    fn ids(items: &[NotificationEntry]) -> Vec<&str> {
        items.iter().map(|item| item.event.as_str()).collect()
    }

    #[test]
    fn merge_first_page_lists_local_highlights_newest_first() {
        let local = vec![entry("$local", 300, false)];
        let server = vec![entry("$server", 200, true)];

        let items = merge(local, server, true);

        assert_eq!(ids(&items), ["$local", "$server"]);
    }

    #[test]
    fn merge_first_page_keeps_the_server_copy_of_a_shared_event() {
        let local = vec![entry("$shared", 300, false)];
        let server = vec![entry("$shared", 300, true)];

        let items = merge(local, server, true);

        let [item] = items.as_slice() else {
            panic!("expected one entry, got {items:?}");
        };
        assert!(item.read, "the server copy wins");
    }

    #[test]
    fn merge_later_page_drops_events_the_first_page_showed() {
        let local = vec![entry("$local", 300, false)];
        let server = vec![entry("$local", 300, false), entry("$older", 100, true)];

        let items = merge(local, server, false);

        assert_eq!(ids(&items), ["$older"]);
    }

    fn default_push_rules() -> Value {
        let global = serde_json::to_value(Ruleset::server_default(user_id!("@alice:localhost")))
            .expect("the default rules serialize");
        json!({"type": "m.push_rules", "content": {"global": global}})
    }

    /// Bob's message `$mention` to alice in the encrypted room, with a pill of her.
    fn mention_of_alice() -> Value {
        json!({
            "type": "m.room.message",
            "event_id": "$mention",
            "sender": BOB,
            "origin_server_ts": 2000,
            "content": {
                "msgtype": "m.text",
                "body": "hello @alice",
                "m.mentions": {"user_ids": ["@alice:localhost"]},
            },
        })
    }

    /// A logged-in client in an encrypted room where Bob mentioned alice. The SDK counts the
    /// mention in the event cache, so the counts are waited for; the server has no highlight.
    async fn encrypted_mention_harness() -> Harness {
        let server = MatrixMockServer::new().await;
        let user = user_id!("@alice:localhost").to_owned();
        let device: OwnedDeviceId = "DEVICEID".into();
        let client = server
            .client_builder()
            .logged_in_with_token("1234".to_owned(), user, device)
            .build()
            .await;
        let state = vec![
            json!({
                "type": "m.room.create", "event_id": "$create:b.c", "sender": BOB,
                "origin_server_ts": 1000, "state_key": "",
                "content": {"creator": BOB, "room_version": "11"},
            }),
            json!({
                "type": "m.room.encryption", "event_id": "$enc:b.c", "sender": BOB,
                "origin_server_ts": 1000, "state_key": "",
                "content": {"algorithm": "m.megolm.v1.aes-sha2"},
            }),
            json!({
                "type": "m.room.member", "event_id": "$bob-member", "sender": BOB,
                "origin_server_ts": 1000, "state_key": BOB,
                "content": {"membership": "join"},
            }),
            json!({
                "type": "m.room.member", "event_id": "$alice-member", "sender": ALICE,
                "origin_server_ts": 1000, "state_key": ALICE,
                "content": {"membership": "join"},
            }),
        ];
        let (client, room) = joined_room_of(&server, client, state).await;

        // The push rules come first, in their own sync, so the mention is judged against them.
        serve_sync(
            &server,
            &client,
            json!({"next_batch": "s2", "account_data": {"events": [default_push_rules()]}}),
        )
        .await;
        serve_sync(
            &server,
            &client,
            json!({"next_batch": "s3", "rooms": {"join": {ROOM: {
                "state": {"events": []},
                "timeline": {"events": [mention_of_alice()], "limited": false, "prev_batch": "p1"},
            }}}}),
        )
        .await;
        let counted = tokio::time::timeout(TIMEOUT, async {
            while room.num_unread_mentions() == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(counted.is_ok(), "the SDK counts the mention");

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    #[tokio::test]
    async fn mentions_list_shows_an_encrypted_room_highlight_the_server_lacks() {
        let mut h = encrypted_mention_harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .and(query_param("only", "highlight"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "notifications": [],
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, None, true, &h.ctx).await;

        let Event::Rooms(RoomsEvt::Notifications { items, .. }) = answer(&mut h).await else {
            panic!("expected the notifications page");
        };
        let [item] = items.as_slice() else {
            panic!("expected one entry, got {items:?}");
        };
        assert_eq!(item.event.as_str(), "$mention");
        assert_eq!(item.sender.as_str(), BOB);
        assert_eq!(item.body, "hello @alice");
        assert!(item.is_highlight);
        assert!(!item.read, "the mention is unread");
    }

    #[tokio::test]
    async fn mentions_list_lists_a_shared_highlight_once() {
        let mut h = encrypted_mention_harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/notifications"))
            .and(query_param("only", "highlight"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "notifications": [notification(mention_of_alice(), true, false)],
            })))
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        list(request, None, true, &h.ctx).await;

        let Event::Rooms(RoomsEvt::Notifications { items, .. }) = answer(&mut h).await else {
            panic!("expected the notifications page");
        };
        assert_eq!(ids(&items), ["$mention"]);
    }
}
