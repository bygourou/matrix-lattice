//! The Notifications panel: one page of the account's past notifications, read from the server
//! (`GET /notifications`). The server keeps the history; the core only converts it.

use matrix_sdk::Client;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::push::get_notifications::v3::{Notification, Request};
use matrix_sdk::ruma::push::Action;

use crate::api::rooms::{NotificationEntry, RoomsEvt};
use crate::api::{Event, EventId, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::notify::{OTHER_BODY, body_of, readable, sender_name};
use super::{RoomsError, report};

/// Notifications asked per page.
const PAGE_SIZE: u32 = 20;
/// The server filter that keeps only the highlighting notifications.
const HIGHLIGHT_ONLY: &str = "highlight";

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
    Ok((items, response.next_token))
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

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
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
}
