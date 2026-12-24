//! Read receipts, fully-read marker, typing (W3.5).

use crate::event_cache_ext::RoomEventCacheExt as _;
use matrix_sdk::Room;
use matrix_sdk::room::Receipts;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use tokio::sync::broadcast;

use crate::api::{Area, ErrorKind, Event, EventId, RoomId, TimelineEvt, UserId};
use crate::ctx::CoreCtx;
use crate::rooms::{clear_counts_locally, record_own_receipt};

use super::error::TimelineError;
use super::registry::{self, Registry};

/// Key of the typing watch in the core's task registry: one watch at a time.
const TYPING_TASK: &str = "timeline.typing";

/// Handles `TimelineCmd::MarkRead`. Sends the read receipt (public or private) and the
/// fully-read marker for the same event: the latest event of the live timeline when `event`
/// is `None`. No answer; failures go to `Event::Error` without a request.
pub(super) async fn mark_read(
    reg: &Registry,
    room: RoomId,
    event: Option<EventId>,
    private: bool,
    ctx: &CoreCtx,
) {
    let target = match event
        .map(|id| OwnedEventId::try_from(id.as_str()))
        .transpose()
    {
        Ok(target) => target,
        Err(_) => {
            ctx.error(
                Area::Timeline,
                None,
                ErrorKind::Other("invalid event id".to_owned()),
            );
            return;
        }
    };
    let read = if private {
        ReceiptType::ReadPrivate
    } else {
        ReceiptType::Read
    };
    if let Err(err) = send_read(reg, ctx, &room, read, target).await {
        tracing::warn!(error = ?err, "mark as read failed");
        ctx.error(Area::Timeline, None, err.kind());
    }
}

/// Sends the fully-read marker and the read receipt on `target`. With `target` `None`,
/// both go on the latest event of the live timeline; when `target` is the newest row, they
/// go on the latest event too, past the hidden events after the row. The marker is unthreaded, while the
/// read receipt uses the timeline focus's thread: the main timeline (which hides thread
/// replies) sends a `main`-threaded receipt, so reading the main timeline does not clear
/// the thread notifications.
async fn send_read(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    read: ReceiptType,
    target: Option<OwnedEventId>,
) -> Result<(), TimelineError> {
    // A focused timeline is not the live one: the live state is peeked, not switched to.
    let timeline = match &target {
        Some(_) => registry::current(reg, ctx, room).await?,
        None => registry::live_peek(reg, ctx, room).await?,
    };
    let latest = timeline.latest_event_id().await;
    let event = match target {
        // The newest row shown: the events after it, if any, are hidden ones (reactions,
        // edits, redactions, state or undecryptable events). The homeserver counts some of
        // them as notifying (every event of an encrypted room), so a receipt left on the row
        // would keep the room's server count above zero for good: cover them too.
        Some(event) if is_newest_row(&timeline, &event).await => latest.clone().unwrap_or(event),
        Some(event) => event,
        None => match latest.clone() {
            Some(event) => event,
            None => {
                timeline.send_multiple_receipts(Receipts::new()).await?;
                return Ok(());
            }
        },
    };
    timeline
        .send_multiple_receipts(Receipts::new().fully_read_marker(event.clone()))
        .await?;
    let sent = timeline
        .send_single_receipt(read.clone(), event.clone())
        .await?;
    let sdk_room = timeline.room();
    if sent {
        let timestamp = event_timestamp(sdk_room, &event).await;
        record_own_receipt(
            sdk_room,
            event.clone(),
            timestamp,
            read,
            matrix_sdk::ruma::events::receipt::ReceiptThread::Main,
        )
        .await;
    }
    // Read to the end (whether the receipt went out or the server already had one there):
    // the badge, the space bar and the unread pill clear now, not when sync echoes it.
    if latest.as_ref() == Some(&event) {
        clear_counts_locally(sdk_room, event).await;
    }
    Ok(())
}

/// Whether `event` is the newest event shown as a row of `timeline`.
async fn is_newest_row(timeline: &matrix_sdk_ui::timeline::Timeline, event: &OwnedEventId) -> bool {
    let rows = timeline.items().await;
    rows.iter()
        .rev()
        .filter_map(|row| row.as_event())
        .find_map(|row| row.event_id().map(ToOwned::to_owned))
        .is_some_and(|newest| &newest == event)
}

/// The timestamp of `event` in `room`'s event cache, when it is loaded.
async fn event_timestamp(
    room: &Room,
    event: &matrix_sdk::ruma::OwnedEventId,
) -> Option<matrix_sdk::ruma::MilliSecondsSinceUnixEpoch> {
    let (cache, _handles) = room.event_cache().await.ok()?;
    let found = cache.find_event(event).await.ok()??;
    found.timestamp()
}

/// Handles `TimelineCmd::MarkThreadRead`. Sends a read receipt (public, or private when
/// `private`) on `event`, scoped to the thread `root`. No answer; failures go to `Event::Error`
/// without a request.
pub(super) async fn mark_thread_read(
    room: RoomId,
    root: EventId,
    event: EventId,
    private: bool,
    ctx: &CoreCtx,
) {
    let (Ok(root), Ok(event)) = (
        OwnedEventId::try_from(root.as_str()),
        OwnedEventId::try_from(event.as_str()),
    ) else {
        ctx.error(
            Area::Timeline,
            None,
            ErrorKind::Other("invalid event id".to_owned()),
        );
        return;
    };
    let receipt = if private {
        ReceiptType::ReadPrivate
    } else {
        ReceiptType::Read
    };
    let result = async {
        let room = room_of(ctx, &room)?;
        room.send_single_receipt(
            receipt.clone(),
            ReceiptThread::Thread(root.clone()),
            event.clone(),
        )
        .await
        .map_err(TimelineError::from)?;
        record_own_receipt(
            &room,
            event.clone(),
            event_timestamp(&room, &event).await,
            receipt,
            ReceiptThread::Thread(root),
        )
        .await;
        Ok::<(), TimelineError>(())
    }
    .await;
    if let Err(err) = result {
        tracing::warn!(error = ?err, "thread read receipt failed");
        ctx.error(Area::Timeline, None, err.kind());
    }
}

/// Handles `TimelineCmd::SetTyping`. No answer; failures go to `Event::Error` without a request.
pub(super) async fn set_typing(_reg: &Registry, room: RoomId, typing: bool, ctx: &CoreCtx) {
    let result = async {
        let room = room_of(ctx, &room)?;
        room.typing_notice(typing)
            .await
            .map_err(TimelineError::from)
    }
    .await;
    if let Err(err) = result {
        tracing::warn!(error = ?err, "typing notice failed");
        ctx.error(Area::Timeline, None, err.kind());
    }
}

/// Handles `TimelineCmd::WatchTyping`. Emits the users typing in `room` as
/// `TimelineEvt::Typing`, starting with an empty list. Replaces the previous watch.
pub(super) async fn watch_typing(_reg: &Registry, room: RoomId, ctx: &CoreCtx) {
    ctx.abort_task(TYPING_TASK);
    let sdk_room = match room_of(ctx, &room) {
        Ok(sdk_room) => sdk_room,
        Err(err) => {
            tracing::warn!(error = ?err, "typing watch failed");
            ctx.error(Area::Timeline, None, err.kind());
            return;
        }
    };
    // Clears whatever the UI showed for an earlier watch.
    ctx.emit(Event::Timeline(TimelineEvt::Typing {
        room: room.clone(),
        users: Vec::new(),
    }));
    // The guard removes the SDK handler when the task ends.
    let (guard, mut notices) = sdk_room.subscribe_to_typing_notifications();
    let watch_ctx = ctx.clone();
    let task = tokio::spawn(async move {
        let _guard = guard;
        loop {
            match notices.recv().await {
                Ok(users) => watch_ctx.emit(Event::Timeline(TimelineEvt::Typing {
                    room: room.clone(),
                    users: users
                        .into_iter()
                        .map(|user| UserId::from(user.to_string()))
                        .collect(),
                })),
                // Missed notices: the next one carries the current list.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    ctx.replace_task(TYPING_TASK, task.abort_handle());
}

/// Handles `TimelineCmd::StopWatchTyping`.
pub(super) fn stop_watch_typing(ctx: &CoreCtx) {
    ctx.abort_task(TYPING_TASK);
}

/// The SDK room of `room`, or why it is not available. A malformed room id is reported as
/// an unknown room, as the timeline registry does.
fn room_of(ctx: &CoreCtx, room: &RoomId) -> Result<matrix_sdk::Room, TimelineError> {
    let client = ctx.client().ok_or(TimelineError::NotLoggedIn)?;
    let id =
        matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| TimelineError::RoomNotFound)?;
    client.get_room(&id).ok_or(TimelineError::RoomNotFound)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::Client;
    use matrix_sdk::deserialized_responses::TimelineEvent;
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomContextResponseTemplate};
    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::RequestId;
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";

    /// A logged-in client that has joined `ROOM`.
    async fn logged_in_room() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        (server, client)
    }

    /// A core context holding `client`, with a temporary data directory.
    fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    /// Serves one sync of `ROOM` with `timeline` and `ephemeral` events, then nothing more
    /// from this mock.
    async fn sync(server: &MatrixMockServer, client: &Client, timeline: Value, ephemeral: Value) {
        // Each sync gets its own batch token: the client resumes from the last one.
        static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);
        let batch = BATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Mock::given(method("GET"))
            .and(path_regex("^/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": format!("s{batch}"),
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": timeline, "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] },
                    "ephemeral": { "events": ephemeral }
                } } }
            })))
            .with_priority(1)
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    /// Serves one sync of `ROOM` with one ephemeral event.
    async fn sync_ephemeral(server: &MatrixMockServer, client: &Client, ephemeral: Value) {
        sync(server, client, json!([]), json!([ephemeral])).await;
    }

    /// A `m.typing` event naming `users`.
    fn typing(users: &[&str]) -> Value {
        json!({ "type": "m.typing", "content": { "user_ids": users } })
    }

    /// A text message `id` in `ROOM`.
    fn text(id: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@alice:localhost",
            "origin_server_ts": 1,
            "content": { "msgtype": "m.text", "body": "hi" }
        })
    }

    /// The body of the one `/read_markers` request the server received.
    async fn read_markers_body(server: &MatrixMockServer) -> Value {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let mut bodies = requests
            .iter()
            .filter(|req| req.url.path().ends_with("/read_markers"))
            .map(|req| serde_json::from_slice::<Value>(&req.body).expect("JSON body"));
        let body = bodies.next().expect("one read_markers request");
        assert!(
            bodies.next().is_none(),
            "more than one read_markers request"
        );
        body
    }

    /// The path and body of the one `/receipt/<kind>/<event>` request the server received.
    async fn receipt_request(server: &MatrixMockServer) -> (String, Value) {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let mut requests = requests.iter().filter(|req| {
            let path = req.url.path();
            path.contains("/rooms/") && path.contains("/receipt/")
        });
        let request = requests.next().expect("one receipt request");
        assert!(requests.next().is_none(), "more than one receipt request");
        let body = serde_json::from_slice::<Value>(&request.body)
            .unwrap_or_else(|_| Value::Object(Default::default()));
        (request.url.path().to_owned(), body)
    }

    /// The error event without a request, within `TIMEOUT`.
    async fn error_without_request(rx: &mut broadcast::Receiver<Event>) -> ErrorKind {
        let got = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { request: None, .. })
        })
        .await;
        match got {
            Some(Event::Error { kind, .. }) => kind,
            other => panic!("no error event: {other:?}"),
        }
    }

    /// The next `Typing` event of `rx` whose users are not empty, within `TIMEOUT`.
    async fn next_typing_users(rx: &mut broadcast::Receiver<Event>) -> Vec<UserId> {
        let got = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Typing { users, .. }) if !users.is_empty())
        })
        .await;
        match got {
            Some(Event::Timeline(TimelineEvt::Typing { users, .. })) => users,
            other => panic!("no typing event: {other:?}"),
        }
    }

    /// Every `Typing` user list `rx` carries up to and including the first one that
    /// names `who`, within `TIMEOUT`. Lists before it are returned too, so a late event
    /// from an old watch is seen.
    async fn typing_lists_until(
        rx: &mut broadcast::Receiver<Event>,
        who: &str,
    ) -> Vec<Vec<UserId>> {
        let who = UserId::from(who);
        let mut lists = Vec::new();
        let collect = async {
            loop {
                match rx.recv().await {
                    Ok(Event::Timeline(TimelineEvt::Typing { users, .. })) => {
                        let done = users.contains(&who);
                        lists.push(users);
                        if done {
                            return;
                        }
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => panic!("events closed"),
                }
            }
        };
        tokio::time::timeout(TIMEOUT, collect)
            .await
            .expect("no typing list names the sentinel user");
        lists
    }

    #[tokio::test]
    async fn mark_read_sends_public_main_receipt_and_fully_read() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        server.mock_send_read_markers().ok().expect(1).mount().await;
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .expect(1)
            .mount()
            .await;

        mark_read(
            &reg,
            RoomId::from(ROOM),
            Some(EventId::from("$read:localhost")),
            false,
            &ctx,
        )
        .await;

        server.server().verify().await;
        let markers = read_markers_body(&server).await;
        assert_eq!(markers["m.fully_read"], "$read:localhost");
        assert!(markers.get("m.read").is_none(), "{markers}");
        assert!(markers.get("m.read.private").is_none(), "{markers}");
        let (path, body) = receipt_request(&server).await;
        assert!(path.ends_with("/receipt/m.read/$read:localhost"), "{path}");
        assert_eq!(body["thread_id"], "main");
        assert!(
            rx.try_recv().is_err(),
            "mark_read reported an error or event"
        );
    }

    #[tokio::test]
    async fn private_receipt_uses_read_private() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        server.mock_send_read_markers().ok().expect(1).mount().await;
        server
            .mock_send_receipt(ReceiptType::ReadPrivate)
            .ok()
            .expect(1)
            .mount()
            .await;

        mark_read(
            &reg,
            RoomId::from(ROOM),
            Some(EventId::from("$read:localhost")),
            true,
            &ctx,
        )
        .await;

        server.server().verify().await;
        let markers = read_markers_body(&server).await;
        assert_eq!(markers["m.fully_read"], "$read:localhost");
        assert!(markers.get("m.read").is_none(), "{markers}");
        assert!(markers.get("m.read.private").is_none(), "{markers}");
        let (path, body) = receipt_request(&server).await;
        assert!(
            path.ends_with("/receipt/m.read.private/$read:localhost"),
            "{path}"
        );
        assert_eq!(body["thread_id"], "main");
    }

    #[tokio::test]
    async fn mark_read_none_targets_latest_event() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        // The event cache only keeps what arrives once a timeline of the room is open.
        let _live = Box::pin(registry::current(&reg, &ctx, &room))
            .await
            .expect("live timeline opens");
        sync(
            &server,
            &client,
            json!([text("$latest:localhost")]),
            json!([]),
        )
        .await;

        // Focus on an older event: the open timeline is now the focused one.
        server
            .mock_room_event_context()
            .room(room_id!("!room:localhost"))
            .ok(RoomContextResponseTemplate::new(
                TimelineEvent::from_plaintext(
                    serde_json::from_value::<Raw<AnySyncTimelineEvent>>(text("$old:localhost"))
                        .expect("event parses"),
                ),
            ))
            .mount()
            .await;
        let request = RequestId::next();
        registry::focus(
            &reg,
            request,
            room.clone(),
            Some(EventId::from("$old:localhost")),
            &ctx,
        )
        .await;
        let focused = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Focused { request: got, .. }) if *got == request)
        })
        .await;
        assert!(focused.is_some(), "focus failed");

        server.mock_send_read_markers().ok().expect(1).mount().await;
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .expect(1)
            .mount()
            .await;
        mark_read(&reg, room, None, false, &ctx).await;

        server.server().verify().await;
        let markers = read_markers_body(&server).await;
        assert_eq!(markers["m.fully_read"], "$latest:localhost");
        assert!(markers.get("m.read").is_none(), "{markers}");
        let (path, body) = receipt_request(&server).await;
        assert!(
            path.ends_with("/receipt/m.read/$latest:localhost"),
            "{path}"
        );
        assert_eq!(body["thread_id"], "main");
    }

    /// Serves one sync of `ROOM` with `timeline` events and the server's notification counts.
    async fn sync_counts(server: &MatrixMockServer, client: &Client, timeline: Value, count: u64) {
        static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(500);
        let batch = BATCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Mock::given(method("GET"))
            .and(path_regex("^/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": format!("c{batch}"),
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": timeline, "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] },
                    "unread_notifications": { "notification_count": count, "highlight_count": count }
                } } }
            })))
            .with_priority(1)
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    /// A reaction of Alice to `target`: an event with no row of its own.
    fn reaction(id: &str, target: &str) -> Value {
        json!({
            "type": "m.reaction",
            "event_id": id,
            "sender": "@alice:localhost",
            "origin_server_ts": 2,
            "content": { "m.relates_to": {
                "rel_type": "m.annotation", "event_id": target, "key": "👍"
            } }
        })
    }

    /// Waits until the live timeline of `room` shows a row for `event`.
    async fn await_row(reg: &Registry, ctx: &CoreCtx, room: &RoomId, event: &str) {
        let timeline = Box::pin(registry::live_peek(reg, ctx, room))
            .await
            .expect("live timeline");
        let found = tokio::time::timeout(TIMEOUT, async {
            loop {
                if is_newest_row(&timeline, &OwnedEventId::try_from(event).unwrap()).await {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(found.is_ok(), "no row for {event}");
    }

    #[tokio::test]
    async fn mark_read_on_newest_row_covers_hidden_events_and_clears_counts() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let _live = Box::pin(registry::current(&reg, &ctx, &room))
            .await
            .expect("live timeline opens");
        // The message has a row; the reaction after it has none, but the server counts it
        // (in an encrypted room every event notifies).
        sync_counts(
            &server,
            &client,
            json!([
                text("$msg:localhost"),
                reaction("$react:localhost", "$msg:localhost")
            ]),
            2,
        )
        .await;
        await_row(&reg, &ctx, &room, "$msg:localhost").await;
        server.mock_send_read_markers().ok().expect(1).mount().await;
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .expect(1)
            .mount()
            .await;

        mark_read(
            &reg,
            room,
            Some(EventId::from("$msg:localhost")),
            false,
            &ctx,
        )
        .await;

        server.server().verify().await;
        let markers = read_markers_body(&server).await;
        assert_eq!(markers["m.fully_read"], "$react:localhost");
        let (path, _) = receipt_request(&server).await;
        assert!(path.ends_with("/receipt/m.read/$react:localhost"), "{path}");
        let sdk_room = client.get_room(room_id!("!room:localhost")).unwrap();
        assert_eq!(crate::rooms::unread_messages(&sdk_room), 0);
        assert_eq!(crate::rooms::unread_mentions(&sdk_room), 0);

        // A sync answered before the server applied the receipt still carries the old
        // counts: the badge must not come back.
        sync_counts(&server, &client, json!([]), 2).await;
        assert_eq!(crate::rooms::unread_messages(&sdk_room), 0);
        assert_eq!(crate::rooms::unread_mentions(&sdk_room), 0);
    }

    #[tokio::test]
    async fn a_higher_server_count_ends_the_stale_count_guard() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let _live = Box::pin(registry::current(&reg, &ctx, &room))
            .await
            .expect("live timeline opens");
        sync_counts(&server, &client, json!([text("$msg:localhost")]), 2).await;
        await_row(&reg, &ctx, &room, "$msg:localhost").await;
        server.mock_send_read_markers().ok().mount().await;
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .mount()
            .await;
        mark_read(
            &reg,
            room,
            Some(EventId::from("$msg:localhost")),
            false,
            &ctx,
        )
        .await;
        let sdk_room = client.get_room(room_id!("!room:localhost")).unwrap();
        assert_eq!(crate::rooms::unread_messages(&sdk_room), 0);

        // A newer notifying event the client cannot show (an undecryptable one, say) only
        // raises the server counts: the guard ends and they count again.
        sync_counts(&server, &client, json!([]), 3).await;
        assert_eq!(crate::rooms::unread_messages(&sdk_room), 3);
        assert_eq!(crate::rooms::unread_mentions(&sdk_room), 3);
    }

    #[tokio::test]
    async fn mark_read_on_older_row_keeps_its_target_and_the_counts() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let _live = Box::pin(registry::current(&reg, &ctx, &room))
            .await
            .expect("live timeline opens");
        sync_counts(
            &server,
            &client,
            json!([text("$old:localhost"), text("$new:localhost")]),
            1,
        )
        .await;
        await_row(&reg, &ctx, &room, "$new:localhost").await;
        server.mock_send_read_markers().ok().expect(1).mount().await;
        server
            .mock_send_receipt(ReceiptType::Read)
            .ok()
            .expect(1)
            .mount()
            .await;

        mark_read(
            &reg,
            room,
            Some(EventId::from("$old:localhost")),
            false,
            &ctx,
        )
        .await;

        server.server().verify().await;
        let (path, _) = receipt_request(&server).await;
        assert!(path.ends_with("/receipt/m.read/$old:localhost"), "{path}");
        let sdk_room = client.get_room(room_id!("!room:localhost")).unwrap();
        assert!(crate::rooms::unread_messages(&sdk_room) >= 1);
    }

    #[tokio::test]
    async fn invalid_event_id_reports_other_kind() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();

        mark_read(
            &reg,
            RoomId::from(ROOM),
            Some(EventId::from("not an event id")),
            false,
            &ctx,
        )
        .await;

        let kind = error_without_request(&mut rx).await;
        assert!(
            matches!(&kind, ErrorKind::Other(msg) if msg == "invalid event id"),
            "{kind:?}"
        );
    }

    #[tokio::test]
    async fn mark_thread_read_posts_threaded_receipt() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        Mock::given(method("POST"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/receipt/m\.read/.*$",
            ))
            .and(body_partial_json(json!({ "thread_id": "$root:localhost" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;

        mark_thread_read(
            RoomId::from(ROOM),
            EventId::from("$root:localhost"),
            EventId::from("$reply:localhost"),
            false,
            &ctx,
        )
        .await;

        server.server().verify().await;
        assert!(rx.try_recv().is_err(), "mark_thread_read reported an error");
    }

    #[tokio::test]
    async fn mark_thread_read_invalid_id_reports_error() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);

        mark_thread_read(
            RoomId::from(ROOM),
            EventId::from("not an event id"),
            EventId::from("$reply:localhost"),
            false,
            &ctx,
        )
        .await;

        let kind = error_without_request(&mut rx).await;
        assert!(
            matches!(&kind, ErrorKind::Other(msg) if msg == "invalid event id"),
            "{kind:?}"
        );
    }

    #[tokio::test]
    async fn set_typing_sends_typing_notice() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        Mock::given(method("PUT"))
            .and(path_regex("^/_matrix/client/v3/rooms/.*/typing/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;

        set_typing(&reg, RoomId::from(ROOM), true, &ctx).await;

        server.server().verify().await;
        assert!(rx.try_recv().is_err(), "set_typing reported an error");
    }

    #[tokio::test]
    async fn watch_typing_reports_users_from_sync() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);

        watch_typing(&reg, room.clone(), &ctx).await;
        let initial = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Typing { .. }))
        })
        .await;
        assert!(
            matches!(&initial, Some(Event::Timeline(TimelineEvt::Typing { room: got, users }))
                if *got == room && users.is_empty()),
            "no initial empty typing list: {initial:?}"
        );

        sync_ephemeral(&server, &client, typing(&["@alice:localhost"])).await;

        assert_eq!(
            next_typing_users(&mut rx).await,
            vec![UserId::from("@alice:localhost")]
        );
        ctx.abort_task(TYPING_TASK);
    }

    #[tokio::test]
    async fn stop_watch_typing_ends_events() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        watch_typing(&reg, RoomId::from(ROOM), &ctx).await;
        sync_ephemeral(&server, &client, typing(&["@alice:localhost"])).await;
        assert_eq!(
            next_typing_users(&mut rx).await,
            vec![UserId::from("@alice:localhost")]
        );

        stop_watch_typing(&ctx);
        sync_ephemeral(&server, &client, typing(&["@bob:localhost"])).await;
        // A new watch is the sentinel: its sync is handled after bob's, so a stopped watch
        // that still ran would have reported bob before carol.
        watch_typing(&reg, RoomId::from(ROOM), &ctx).await;
        sync_ephemeral(&server, &client, typing(&["@carol:localhost"])).await;

        let lists = typing_lists_until(&mut rx, "@carol:localhost").await;
        assert!(
            lists
                .iter()
                .all(|users| !users.contains(&UserId::from("@bob:localhost"))),
            "typing reported after stop: {lists:?}"
        );
        ctx.abort_task(TYPING_TASK);
    }

    #[tokio::test]
    async fn second_watch_typing_replaces_the_first() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        watch_typing(&reg, RoomId::from(ROOM), &ctx).await;
        watch_typing(&reg, RoomId::from(ROOM), &ctx).await;

        sync_ephemeral(&server, &client, typing(&["@alice:localhost"])).await;
        sync_ephemeral(&server, &client, typing(&["@carol:localhost"])).await;

        // Only the second watch is alive: alice is reported once, not once per watch.
        let lists = typing_lists_until(&mut rx, "@carol:localhost").await;
        let alice = UserId::from("@alice:localhost");
        let reports = lists.iter().filter(|users| users.contains(&alice)).count();
        assert_eq!(reports, 1, "{lists:?}");
        ctx.abort_task(TYPING_TASK);
    }

    #[tokio::test]
    async fn unknown_room_reports_error() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let unknown = RoomId::from("!unknown:localhost");

        mark_read(&reg, unknown.clone(), None, false, &ctx).await;
        let kind = error_without_request(&mut rx).await;
        assert!(matches!(kind, ErrorKind::NotFound), "{kind:?}");

        set_typing(&reg, unknown.clone(), true, &ctx).await;
        let kind = error_without_request(&mut rx).await;
        assert!(matches!(kind, ErrorKind::NotFound), "{kind:?}");

        watch_typing(&reg, unknown, &ctx).await;
        let kind = error_without_request(&mut rx).await;
        assert!(matches!(kind, ErrorKind::NotFound), "{kind:?}");

        ctx.set_client(None);
        set_typing(&reg, RoomId::from(ROOM), true, &ctx).await;
        let kind = error_without_request(&mut rx).await;
        assert!(matches!(kind, ErrorKind::Auth), "{kind:?}");
    }
}
