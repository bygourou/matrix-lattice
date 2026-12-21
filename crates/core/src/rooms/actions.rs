//! 2.4 Room actions: favourite, low priority, read/unread, leave, forget.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::stream;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedRoomId};

use crate::api::rooms::SpaceScope;
use crate::api::{Event, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

use super::spaces::{SpaceChildren, scope_filter, space_children};
use super::state::ThreadUnread;
use super::{RoomsError, mark_room_read_locally, report};

/// How many rooms `mark_all_read` marks at once.
const MARK_ALL_CONCURRENCY: usize = 4;

/// How long one room of `mark_all_read` may take before it counts as failed (rate limits can
/// hold a request for a long time).
const MARK_ONE_TIMEOUT: Duration = Duration::from_secs(30);

/// Sets or clears the favourite tag.
pub(super) async fn set_favourite(request: RequestId, room: RoomId, value: bool, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_is_favourite(value, None)
            .await
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Sets or clears the low-priority tag.
pub(super) async fn set_low_priority(request: RequestId, room: RoomId, value: bool, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room
            .set_is_low_priority(value, None)
            .await
            .map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Marks a room read or unread. The receipt sent when marking read is private when `private` is
/// set: the caller decides, the account setting is not read here.
pub(super) async fn set_unread(
    request: RequestId,
    room: RoomId,
    unread: bool,
    private: bool,
    ctx: &CoreCtx,
) {
    let outcome = match find(&room, ctx) {
        Ok(room) if unread => room
            .set_unread_flag(true)
            .await
            .map_err(RoomsError::from_sdk),
        Ok(room) => mark_read(&room, !private).await,
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Marks every unread room of `scope` read. Home ignores `show_all_rooms`. The rooms are marked
/// `MARK_ALL_CONCURRENCY` at a time: a failure does not stop the others, and the first one is
/// reported once they are all done. `thread_unread` is the shared thread-unread state: a room
/// whose only unread is thread replies is marked read as well.
pub(super) async fn mark_all_read(
    request: RequestId,
    scope: SpaceScope,
    private: bool,
    thread_unread: Arc<ThreadUnread>,
    ctx: &CoreCtx,
) {
    let outcome = mark_all(scope, private, &thread_unread, ctx).await;
    answer(request, outcome, ctx);
}

/// Marks the unread, joined, non-space, non-hidden rooms of `scope` read. A space that is not
/// joined, or whose children cannot be read, is an error: its rooms are not known.
async fn mark_all(
    scope: SpaceScope,
    private: bool,
    thread_unread: &ThreadUnread,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let scope = match scope {
        SpaceScope::Home { .. } => SpaceScope::Home {
            show_all_rooms: true,
        },
        space => space,
    };
    let rule = match &scope {
        SpaceScope::Space(space) => {
            let children = space_children(&client).await;
            let known = OwnedRoomId::try_from(space.as_str())
                .is_ok_and(|space| children.contains_key(&space));
            if !known {
                return Err(RoomsError::SpaceUnreadable);
            }
            scope_filter(&scope, &children)
        }
        // Home shows all rooms here: no children are needed.
        SpaceScope::Home { .. } => scope_filter(&scope, &SpaceChildren::new()),
    };
    let hidden = ctx.hidden_rooms().borrow().clone();
    let rooms: Vec<Room> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space() && rule.keeps(room.room_id()))
        .filter(|room| !hidden.contains(&RoomId::from(room.room_id().as_str())))
        .filter(|room| is_unread(room, thread_unread))
        .collect();
    let outcomes: Vec<Result<(), RoomsError>> = stream::iter(rooms)
        .map(|room| async move { mark_one(&room, !private).await })
        .buffer_unordered(MARK_ALL_CONCURRENCY)
        .collect()
        .await;
    outcomes
        .into_iter()
        .find(|outcome| outcome.is_err())
        .unwrap_or(Ok(()))
}

/// Marks one room of a `mark_all_read` run read, within `MARK_ONE_TIMEOUT`. A room with unread
/// messages or notifications but no latest event has nothing to send a receipt on: that is a
/// failure, it is not silently left unread.
async fn mark_one(room: &Room, public: bool) -> Result<(), RoomsError> {
    if latest_target(room).await.is_none() && has_counts(room) {
        return Err(RoomsError::NoReceiptTarget);
    }
    match tokio::time::timeout(MARK_ONE_TIMEOUT, mark_read(room, public)).await {
        Ok(outcome) => outcome,
        Err(_) => Err(RoomsError::Timeout),
    }
}

/// Whether a room has something to mark read: unread messages, notifications, the flag or
/// unread threads.
fn is_unread(room: &Room, thread_unread: &ThreadUnread) -> bool {
    has_counts(room)
        || room.is_marked_unread()
        || thread_unread.contains(&RoomId::from(room.room_id().as_str()))
}

/// Whether a room has unread messages or notifications, as the server counts them.
fn has_counts(room: &Room) -> bool {
    let counts = room.unread_notification_counts();
    room.num_unread_messages() > 0 || counts.notification_count > 0 || counts.highlight_count > 0
}

/// Leaves a room.
pub(super) async fn leave(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room.leave().await.map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Forgets a room.
pub(super) async fn forget(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    let outcome = match find(&room, ctx) {
        Ok(room) => room.forget().await.map_err(RoomsError::from_sdk),
        Err(err) => Err(err),
    };
    answer(request, outcome, ctx);
}

/// Finds the room in the logged-in client.
fn find(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id =
        matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

/// Where marking a room read sends its receipt and what the local read-receipt state
/// records: the latest event of the room (a thread reply included, so the unthreaded
/// receipt clears every thread server-side too), its timestamp, and the latest event of
/// the main timeline (the only one the SDK's client-side unread count can match).
struct ReadTarget {
    event: OwnedEventId,
    timestamp: Option<MilliSecondsSinceUnixEpoch>,
    main: OwnedEventId,
}

/// The events of `room` to target when marking it read. Reads the room's event cache,
/// which keeps every synced event including undecryptable ones the latest-event preview
/// filters out, and falls back to the preview when the cache is empty.
async fn latest_target(room: &Room) -> Option<ReadTarget> {
    let mut latest: Option<(OwnedEventId, Option<MilliSecondsSinceUnixEpoch>)> = None;
    let mut main_event = None;
    if let Ok((cache, _handles)) = room.event_cache().await
        && let Ok(events) = cache.events().await
    {
        for event in events.iter().rev() {
            let Some(event_id) = event.event_id() else {
                continue;
            };
            if latest.is_none() {
                latest = Some((event_id.to_owned(), event.timestamp()));
            }
            if main_event.is_none() && !in_thread(event) {
                main_event = Some(event_id.to_owned());
            }
            if latest.is_some() && main_event.is_some() {
                break;
            }
        }
    }
    let (event, timestamp) = match latest {
        Some((event, timestamp)) => (event, timestamp),
        None => (room.latest_event().event_id()?, None),
    };
    let main = main_event.unwrap_or_else(|| event.clone());
    Some(ReadTarget {
        event,
        timestamp,
        main,
    })
}

/// Whether `event` is a thread reply (its relation is `m.thread`).
fn in_thread(event: &TimelineEvent) -> bool {
    event
        .raw()
        .deserialize_as::<serde_json::Value>()
        .ok()
        .and_then(|json| {
            json.pointer("/content/m.relates_to")
                .and_then(|relates| relates.get("rel_type"))
                .and_then(serde_json::Value::as_str)
                .map(|kind| kind == "m.thread")
        })
        .unwrap_or(false)
}

/// Marks a room read: an unthreaded read receipt on the latest event (public, or private
/// when `public` is false), which clears the unread flag and all notifications including
/// the threads server-side, then the same local state so it stays clear while sync echoes
/// or when the server does not echo receipts for the room. Without a known latest event,
/// only the flag is cleared.
async fn mark_read(room: &Room, public: bool) -> Result<(), RoomsError> {
    let receipt = if public {
        ReceiptType::Read
    } else {
        ReceiptType::ReadPrivate
    };
    match latest_target(room).await {
        Some(target) => {
            let sent = room
                .send_single_receipt(
                    receipt.clone(),
                    ReceiptThread::Unthreaded,
                    target.event.clone(),
                )
                .await
                .map_err(RoomsError::from_sdk);
            if sent.is_ok() {
                mark_room_read_locally(room, target.event, target.main, target.timestamp, receipt)
                    .await;
            }
            sent
        }
        None => room
            .set_unread_flag(false)
            .await
            .map_err(RoomsError::from_sdk),
    }
}

/// Emits `ActionDone` on success, or the reported failure.
fn answer(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "room action failed");
            report(request, &err, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use matrix_sdk::Client;
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A context whose client is logged in and has joined `ROOM`.
    async fn joined_ctx(
        server: &MatrixMockServer,
        dir: &Path,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        server.sync_joined_room(&client, &room_id).await;
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    #[tokio::test]
    async fn favourite_sets_tag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/tags/m\.favourite$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_favourite(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn leave_emits_action_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        server.mock_room_leave().ok(&room_id).mount().await;
        let request = RequestId::next();

        leave(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
    }

    #[tokio::test]
    async fn unknown_room_reports_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        let request = RequestId::next();

        set_favourite(request, RoomId::from("!missing:localhost"), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn no_client_reports_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();

        set_favourite(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }

    #[tokio::test]
    async fn low_priority_sets_tag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/tags/m\.lowpriority$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_low_priority(request, RoomId::from(ROOM), true, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_unread_true_sets_flag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = joined_ctx(&server, dir.path()).await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/account_data/m\.marked_unread$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        set_unread(request, RoomId::from(ROOM), true, false, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_unread_false_sends_receipt() {
        mark_read_sends(false, ReceiptType::Read).await;
    }

    #[tokio::test]
    async fn set_unread_false_sends_private_receipt_when_private() {
        mark_read_sends(true, ReceiptType::ReadPrivate).await;
    }

    /// Marks a room read with `private` set as given and checks the receipt sent is `expected`.
    async fn mark_read_sends(private: bool, expected: ReceiptType) {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        // A joined room whose last message is `$last:localhost`: the receipt goes on it.
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": [] },
                    "timeline": {
                        "limited": false,
                        "prev_batch": "p",
                        "events": [{
                            "type": "m.room.message",
                            "event_id": "$last:localhost",
                            "sender": "@alice:localhost",
                            "origin_server_ts": 1,
                            "content": { "msgtype": "m.text", "body": "hi" }
                        }]
                    }
                } } }
            })))
            .mount(server.server())
            .await;
        // The SDK computes latest events lazily, in a background task, for rooms
        // it listens to and only once the event cache is subscribed. Wait until
        // the room reports one, so the receipt path is taken.
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        client.event_cache().subscribe().unwrap();
        let mut updates = client.room_info_notable_update_receiver();
        client.sync_once(SyncSettings::default()).await.unwrap();
        client
            .latest_events()
            .await
            .listen_to_room(&room_id)
            .await
            .unwrap();
        let has_latest = || {
            client
                .get_room(&room_id)
                .is_some_and(|room| room.latest_event().event_id().is_some())
        };
        let _ = tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_latest() {
                    return;
                }
                match updates.recv().await {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .await;
        assert!(has_latest(), "latest event was never computed");
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        server
            .mock_send_receipt(expected)
            .ok()
            .mock_once()
            .mount()
            .await;
        let request = RequestId::next();

        set_unread(request, RoomId::from(ROOM), false, private, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.verify().await;
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let receipt = requests
            .iter()
            .find(|req| req.url.path().contains("/receipt/"))
            .expect("a receipt request");
        assert!(
            receipt
                .url
                .path()
                .ends_with("/receipt/m.read/$last:localhost")
                || receipt
                    .url
                    .path()
                    .ends_with("/receipt/m.read.private/$last:localhost"),
            "unexpected receipt path: {}",
            receipt.url.path()
        );
        let body: serde_json::Value =
            serde_json::from_slice(&receipt.body).expect("receipt body is JSON");
        assert!(
            body.get("thread_id").is_none(),
            "mark as read must send an unthreaded receipt: {body}"
        );
    }

    #[tokio::test]
    async fn mark_read_clears_local_unread_and_records_the_receipt() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": { ROOM: {
                    "state": { "events": [] },
                    "timeline": {
                        "limited": false,
                        "prev_batch": "p",
                        "events": [{
                            "type": "m.room.message",
                            "event_id": "$last:localhost",
                            "sender": "@bob:localhost",
                            "origin_server_ts": 42,
                            "content": { "msgtype": "m.text", "body": "hi" }
                        }]
                    },
                    "unread_notifications": { "notification_count": 3, "highlight_count": 1 }
                } } }
            })))
            .mount(server.server())
            .await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        client.event_cache().subscribe().unwrap();
        let mut updates = client.room_info_notable_update_receiver();
        client.sync_once(SyncSettings::default()).await.unwrap();
        client
            .latest_events()
            .await
            .listen_to_room(&room_id)
            .await
            .unwrap();
        let _ = tokio::time::timeout(TIMEOUT, async {
            loop {
                if client
                    .get_room(&room_id)
                    .is_some_and(|room| room.latest_event().event_id().is_some())
                {
                    return;
                }
                match updates.recv().await {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .await;
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .mock_once()
            .mount()
            .await;
        let request = RequestId::next();

        set_unread(request, RoomId::from(ROOM), false, false, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        let room = ctx.client().unwrap().get_room(&room_id).expect("the room");
        assert_eq!(super::super::unread_messages(&room), 0);
        assert_eq!(super::super::unread_mentions(&room), 0);
        let receipt = room
            .load_user_receipt(
                matrix_sdk::ruma::events::receipt::ReceiptType::Read,
                &ReceiptThread::Unthreaded,
                room.own_user_id(),
            )
            .await
            .expect("receipt lookup")
            .expect("the own unthreaded receipt is stored");
        assert_eq!(
            receipt.0,
            matrix_sdk::ruma::OwnedEventId::try_from("$last:localhost").unwrap()
        );
        assert_eq!(receipt.1.ts.map(|ts| u64::from(ts.0)), Some(42));
    }

    #[tokio::test]
    async fn forget_emits_action_done() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "leave": { ROOM: {
                    "state": { "events": [] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                } } }
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        ctx.set_client(Some(client));
        server.mock_room_forget().ok().mock_once().mount().await;
        let request = RequestId::next();

        forget(request, RoomId::from(ROOM), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.verify().await;
    }

    const ALICE: &str = "@alice:localhost";
    /// The user the mock server logs in.
    const ME: &str = "@example:localhost";
    const PUBLIC: &str = r"m\.read";
    const PRIVATE: &str = r"m\.read\.private";

    /// The room ID of the room called `name` in these tests.
    fn id(name: &str) -> String {
        format!("!{name}:localhost")
    }

    /// A joined room `name` with `unread` notifications and a last message (the receipt target).
    fn room(name: &str, unread: u64) -> (&str, Value) {
        (name, joined_room(name, unread, None))
    }

    /// A joined space `name` with `unread` notifications and the `children` of its `m.space.child`.
    fn space<'a>(name: &'a str, unread: u64, children: &[&str]) -> (&'a str, Value) {
        (name, joined_room(name, unread, Some(children)))
    }

    fn joined_room(name: &str, unread: u64, children: Option<&[&str]>) -> Value {
        let mut state = Vec::new();
        if let Some(children) = children {
            state.push(json!({
                "type": "m.room.create",
                "state_key": "",
                "sender": ALICE,
                "event_id": format!("$create-{name}:localhost"),
                "origin_server_ts": 1,
                "content": { "creator": ALICE, "type": "m.space" }
            }));
            for child in children {
                state.push(json!({
                    "type": "m.space.child",
                    "state_key": id(child),
                    "sender": ALICE,
                    "event_id": format!("$child-{name}-{child}:localhost"),
                    "origin_server_ts": 1,
                    "content": { "via": ["localhost"] }
                }));
            }
        }
        json!({
            "state": { "events": state },
            "timeline": {
                "limited": false,
                "prev_batch": "p",
                "events": [{
                    "type": "m.room.message",
                    "event_id": format!("${name}-last:localhost"),
                    // A room without unread messages has its last message from the own user.
                    "sender": if unread > 0 { ALICE } else { ME },
                    "origin_server_ts": 1,
                    "content": { "msgtype": "m.text", "body": "hi" }
                }]
            },
            "unread_notifications": { "notification_count": unread, "highlight_count": 0 }
        })
    }

    /// Syncs `rooms` into `client` as joined rooms, plus the other room sections of `extra`
    /// (`invite`, `leave`), and listens to the latest events of the joined rooms. Returns their
    /// IDs.
    async fn sync_only(
        server: &MatrixMockServer,
        client: &Client,
        rooms: Vec<(&str, Value)>,
        extra: Value,
    ) -> Vec<OwnedRoomId> {
        let ids: Vec<OwnedRoomId> = rooms
            .iter()
            .map(|(name, _)| OwnedRoomId::try_from(id(name).as_str()).unwrap())
            .collect();
        let join: serde_json::Map<String, Value> = rooms
            .into_iter()
            .map(|(name, room)| (id(name), room))
            .collect();
        let mut sections = json!({ "join": join });
        if let (Some(sections), Value::Object(extra)) = (sections.as_object_mut(), extra) {
            sections.extend(extra);
        }
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": sections
            })))
            .mount(server.server())
            .await;
        client.event_cache().subscribe().unwrap();
        client.sync_once(SyncSettings::default()).await.unwrap();
        for room_id in &ids {
            client
                .latest_events()
                .await
                .listen_to_room(room_id)
                .await
                .unwrap();
        }
        ids
    }

    /// Syncs `rooms` into `client` and waits until each has a latest event, so that marking
    /// them read sends a receipt on it.
    async fn sync_rooms(server: &MatrixMockServer, client: &Client, rooms: Vec<(&str, Value)>) {
        let mut updates = client.room_info_notable_update_receiver();
        let ids = sync_only(server, client, rooms, json!({})).await;
        wait_latest(client, &mut updates, &ids).await;
    }

    /// Waits until each room of `ids` has a latest event. `updates` must have been taken
    /// before the sync.
    async fn wait_latest<T: Clone>(
        client: &Client,
        updates: &mut broadcast::Receiver<T>,
        ids: &[OwnedRoomId],
    ) {
        let has_latest = || {
            ids.iter().all(|room_id| {
                client
                    .get_room(room_id)
                    .is_some_and(|room| room.latest_event().event_id().is_some())
            })
        };
        let _ = tokio::time::timeout(TIMEOUT, async {
            loop {
                if has_latest() {
                    return;
                }
                match updates.recv().await {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .await;
        assert!(has_latest(), "latest events were never computed");
    }

    /// Expects `times` receipts of `kind` (`PUBLIC` or `PRIVATE`) in the rooms named `name`.
    async fn expect_receipts(server: &MatrixMockServer, name: &str, kind: &str, times: u64) {
        Mock::given(method("POST"))
            .and(path_regex(format!(
                r"rooms/[^/]*{name}[^/]*/receipt/{kind}/"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(times)
            .mount(server.server())
            .await;
    }

    /// Makes the receipts of `kind` in the rooms named `name` fail with a forbidden error.
    async fn fail_receipts(server: &MatrixMockServer, name: &str, kind: &str) {
        Mock::given(method("POST"))
            .and(path_regex(format!(
                r"rooms/[^/]*{name}[^/]*/receipt/{kind}/"
            )))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "denied"
            })))
            .expect(1)
            .mount(server.server())
            .await;
    }

    /// A context on `client`, with its event channel.
    fn ctx_on(client: Client, dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    #[tokio::test]
    async fn mark_all_read_marks_only_unread_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(&server, &client, vec![room("alpha", 2), room("beta", 0)]).await;
        expect_receipts(&server, "alpha", PUBLIC, 1).await;
        expect_receipts(&server, "beta", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();

        mark_all_read(
            request,
            SpaceScope::Home {
                show_all_rooms: true,
            },
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_marks_a_room_with_only_unread_threads() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        // alpha has no unread main messages: only its thread replies are unread.
        sync_rooms(&server, &client, vec![room("alpha", 0)]).await;
        expect_receipts(&server, "alpha", PUBLIC, 1).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let thread_unread = Arc::new(ThreadUnread {
            rows: Vec::new(),
            rooms: [RoomId::from(id("alpha").as_str())].into_iter().collect(),
        });
        let request = RequestId::next();

        mark_all_read(
            request,
            SpaceScope::Home {
                show_all_rooms: true,
            },
            false,
            thread_unread,
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_in_space_marks_only_space_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        // WORK holds CHAT and the space SUB, which holds DEEP. LOOSE is in no space.
        sync_rooms(
            &server,
            &client,
            vec![
                space("work", 1, &["chat", "sub"]),
                space("sub", 1, &["deep"]),
                room("chat", 1),
                room("deep", 1),
                room("loose", 1),
            ],
        )
        .await;
        expect_receipts(&server, "chat", PUBLIC, 1).await;
        expect_receipts(&server, "deep", PUBLIC, 1).await;
        expect_receipts(&server, "loose", PUBLIC, 0).await;
        expect_receipts(&server, "work", PUBLIC, 0).await;
        expect_receipts(&server, "sub", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();
        let scope = SpaceScope::Space(RoomId::from(id("work").as_str()));

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_home_ignores_show_all_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(
            &server,
            &client,
            vec![
                space("work", 0, &["chat"]),
                room("chat", 1),
                room("loose", 1),
            ],
        )
        .await;
        // Home without all rooms would leave CHAT (in a space) out.
        expect_receipts(&server, "chat", PUBLIC, 1).await;
        expect_receipts(&server, "loose", PUBLIC, 1).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();

        let scope = SpaceScope::Home {
            show_all_rooms: false,
        };
        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_is_private_when_asked() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(&server, &client, vec![room("alpha", 1)]).await;
        expect_receipts(&server, "alpha", PRIVATE, 1).await;
        expect_receipts(&server, "alpha", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();

        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };
        mark_all_read(
            request,
            scope,
            true,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_continues_after_a_failure() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(&server, &client, vec![room("alpha", 1), room("beta", 1)]).await;
        fail_receipts(&server, "alpha", PUBLIC).await;
        expect_receipts(&server, "beta", PUBLIC, 1).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();

        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };
        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(got.is_some(), "the failure is reported");
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_skips_hidden_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(&server, &client, vec![room("alpha", 1), room("beta", 1)]).await;
        expect_receipts(&server, "alpha", PUBLIC, 1).await;
        expect_receipts(&server, "beta", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let hidden: BTreeSet<RoomId> = [RoomId::from(id("beta").as_str())].into();
        ctx.set_hidden_rooms(hidden);
        let request = RequestId::next();

        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };
        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    /// A joined room with unread counts and no timeline: it has no latest event.
    fn bare(name: &str, unread: u64) -> (&str, Value) {
        let mut room = joined_room(name, unread, None);
        room["timeline"]["events"] = json!([]);
        (name, room)
    }

    #[tokio::test]
    async fn mark_all_read_in_unreadable_space_errors() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_rooms(&server, &client, vec![room("alpha", 1)]).await;
        expect_receipts(&server, "alpha", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();
        // GHOST is not a joined space: its children are unknown, so nothing is marked.
        let scope = SpaceScope::Space(RoomId::from(id("ghost").as_str()));

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(got.is_some(), "the failure is reported");
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_without_login_reports_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), tx);
        let request = RequestId::next();
        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error { area: Area::Rooms, kind: ErrorKind::Auth, request: Some(got) } if *got == request
            )
        })
        .await;
        assert!(got.is_some(), "not logged in is reported");
    }

    #[tokio::test]
    async fn mark_all_read_ignores_invited_and_left_rooms() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let mut updates = client.room_info_notable_update_receiver();
        let ids = sync_only(
            &server,
            &client,
            vec![room("alpha", 1)],
            json!({
                "invite": { id("invited"): { "invite_state": { "events": [] } } },
                "leave": { id("left"): joined_room("left", 1, None) }
            }),
        )
        .await;
        wait_latest(&client, &mut updates, &ids).await;
        expect_receipts(&server, "alpha", PUBLIC, 1).await;
        expect_receipts(&server, "invited", PUBLIC, 0).await;
        expect_receipts(&server, "left", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();
        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_with_counts_and_no_event_fails() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        sync_only(&server, &client, vec![bare("nowhere", 1)], json!({})).await;
        // No receipt can name an event: the room stays unread and the failure is reported.
        expect_receipts(&server, "nowhere", PUBLIC, 0).await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();
        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(got.is_some(), "the failure is reported");
        server.server().verify().await;
    }

    #[tokio::test]
    async fn mark_all_read_flag_without_event_clears_the_flag() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let mut flagged = joined_room("flagged", 0, None);
        flagged["timeline"]["events"] = json!([]);
        flagged["account_data"] = json!({
            "events": [{ "type": "m.marked_unread", "content": { "unread": true } }]
        });
        sync_only(&server, &client, vec![("flagged", flagged)], json!({})).await;
        // Nothing to send a receipt on: only the flag is cleared.
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/account_data/m\.marked_unread$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = ctx_on(client, dir.path());
        let request = RequestId::next();
        let scope = SpaceScope::Home {
            show_all_rooms: true,
        };

        mark_all_read(
            request,
            scope,
            false,
            Arc::new(ThreadUnread::default()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        server.server().verify().await;
    }
}
