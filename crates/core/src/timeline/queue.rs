//! Send queue: retry and cancel of local echoes (W3.2b), and the watch on queue errors.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::send_queue::{RoomSendQueueUpdate, SendHandle, SendQueueUpdate};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinSet;

use crate::api::timeline::{EventKey, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::key::item_id;
use super::registry::{self, Registry};

/// Handles `TimelineCmd::RetrySend`: answers `Done`, or an error.
pub(super) async fn retry(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    key: EventKey,
    ctx: &CoreCtx,
) {
    match unwedge_echo(reg, ctx, &room, &key).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Done { request })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
}

/// Handles `TimelineCmd::CancelSend`: answers `Done`, or an error.
pub(super) async fn cancel(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    key: EventKey,
    ctx: &CoreCtx,
) {
    match abort_echo(reg, ctx, &room, &key).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Done { request })),
        Err(kind) => ctx.error(Area::Timeline, Some(request), kind),
    }
}

/// Called by `TimelineHandler::start`: (re)starts the queue error watch whenever a client
/// is set (login, restore). Registered under `timeline.queue_client`.
pub(super) fn start(ctx: &CoreCtx) {
    let watch_ctx = ctx.clone();
    let mut changes = ctx.client_changes();
    let task = tokio::spawn(async move {
        loop {
            start_error_watch(&watch_ctx).await;
            if changes.changed().await.is_err() {
                break;
            }
        }
    });
    ctx.replace_task("timeline.queue_client", task.abort_handle());
}

/// Delay before the first automatic re-enable of a room's queue after a recoverable error.
#[cfg(not(test))]
const RETRY_BASE: Duration = Duration::from_secs(2);
#[cfg(test)]
const RETRY_BASE: Duration = Duration::from_millis(20);
/// Longest delay between two automatic re-enables of the same room.
const RETRY_MAX: Duration = Duration::from_secs(15);

/// Recoverable errors in a row, without a successful send, after which a room's queue is left
/// disabled. A slow upload in an encrypted room hits the SDK's 30 s timeout every time: without
/// a cap it would restart forever, the row never staying failed.
const MAX_AUTO_RETRIES: u32 = 3;

/// Whether the homeserver answered the failed request with an error (a 5xx, a 429): the SDK
/// already sent that request 3 times, 0.5 s and 1 s apart, before reporting the error, so
/// those are the attempts. A failure that got no answer (network down, timeout) cost no server.
fn server_answered(error: &matrix_sdk::Error) -> bool {
    error.as_ruma_api_error().is_some()
}

/// Delay before the re-enable that follows the `failures`-th recoverable error in a row, or
/// `None` once the echo is to stay failed, for Retry or Cancel: when the server `answered` with
/// an error (a request is 3 attempts of the SDK, so another round would make 6, then 9: R-resr-1),
/// or when `failures` reaches `MAX_AUTO_RETRIES` without an answer.
fn retry_delay(failures: u32, answered: bool) -> Option<Duration> {
    if answered || failures >= MAX_AUTO_RETRIES {
        return None;
    }
    Some(
        RETRY_BASE
            .saturating_mul(1 << failures.saturating_sub(1).min(8))
            .min(RETRY_MAX),
    )
}

/// What the watch knows about the failures of each room's queue.
#[derive(Default)]
struct Failures {
    /// Recoverable errors in a row, per room.
    counts: HashMap<OwnedRoomId, u32>,
    /// Rooms whose queue was left disabled because of failures that got no answer from the
    /// server (the cap was reached): they resume when the server answers again. A room whose
    /// last failure was answered by the server, or wedged an echo, is not in it: Retry only.
    parked: HashSet<OwnedRoomId>,
}

impl Failures {
    /// A recoverable error in `room`: the delay before the automatic re-enable, or `None` when
    /// the queue stays disabled (see [`retry_delay`]).
    fn recoverable(&mut self, room: &OwnedRoomId, answered: bool) -> Option<Duration> {
        let count = self.counts.entry(room.clone()).or_insert(0);
        *count = count.saturating_add(1);
        let delay = retry_delay(*count, answered);
        if delay.is_none() && !answered {
            self.parked.insert(room.clone());
        } else {
            self.parked.remove(room);
        }
        delay
    }

    /// An unrecoverable error in `room`: its echo is wedged and waits for the user's Retry.
    fn unrecoverable(&mut self, room: &OwnedRoomId) {
        self.parked.remove(room);
    }

    /// A send went out, or the user retried: a fresh count for `room`.
    fn reset(&mut self, room: &OwnedRoomId) {
        self.counts.remove(room);
        self.parked.remove(room);
    }

    /// Updates were missed: the counts start again, the parked rooms stay parked.
    fn lagged(&mut self) {
        self.counts.clear();
    }

    /// The homeserver answers again: every count starts again, and the rooms left disabled by
    /// failures without an answer are returned, to be re-enabled.
    fn recovered(&mut self) -> Vec<OwnedRoomId> {
        self.counts.clear();
        self.parked.drain().collect()
    }
}

/// Starts reporting the client's send queue errors: each one disables the room's queue, so each
/// emits `SendQueue { enabled: false }`. A recoverable error (network down, 5xx, 429) leaves the
/// echoes queued but the SDK does not send them again until the queue is re-enabled: this watch
/// re-enables it after a growing delay, so messages sent while offline go out by themselves once
/// the server answers again, at most `MAX_AUTO_RETRIES` times in a row: after that the echo stays
/// failed (the SDK reports it as a recoverable failure, so the row offers Retry and Cancel), and
/// the user's Retry starts the count again. The delay restarts after a successful send. An error
/// the server answered (a 5xx) is not re-enabled at all: the SDK already tried 3 times. When the
/// sync reports that the homeserver answers again (`CoreCtx::signal_server_recovered`), the
/// counts start again and the rooms left disabled by failures without an answer (the cap, a
/// server that was down) are re-enabled: messages queued during an outage go out by themselves.
/// An unrecoverable error
/// wedges its echo: that one waits for the user's Retry. Registered under
/// `timeline.queue_errors`; a later call replaces the watch. Does nothing without a logged-in
/// client.
pub(super) async fn start_error_watch(ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        // Logged out: the previous account's watch must not outlive it.
        ctx.abort_task("timeline.queue_errors");
        return;
    };
    let mut errors = client.send_queue().subscribe_errors();
    let mut updates = client.send_queue().subscribe();
    let mut recovered = ctx.server_recovered();
    let watch_ctx = ctx.clone();
    let task = tokio::spawn(async move {
        // The pending re-enables end with this task.
        let mut failures = Failures::default();
        let mut reenables = JoinSet::new();
        loop {
            tokio::select! {
                error = errors.recv() => match error {
                    Ok(error) => {
                        let room = RoomId::from(error.room_id.to_string());
                        watch_ctx.emit(Event::Timeline(TimelineEvt::SendQueue {
                            room: room.clone(),
                            enabled: false,
                        }));
                        if error.is_recoverable {
                            let answered = server_answered(&error.error);
                            let Some(delay) = failures.recoverable(&error.room_id, answered) else {
                                tracing::warn!(room = %error.room_id, "send queue left disabled after repeated recoverable errors");
                                continue;
                            };
                            let client = client.clone();
                            let ctx = watch_ctx.clone();
                            reenables.spawn(async move {
                                tokio::time::sleep(delay).await;
                                reenable(&ctx, &client, &error.room_id, room);
                            });
                        } else {
                            failures.unrecoverable(&error.room_id);
                        }
                    }
                    Err(RecvError::Lagged(missed)) => {
                        tracing::warn!(missed, "send queue errors were missed");
                    }
                    Err(RecvError::Closed) => break,
                },
                update = updates.recv() => match update {
                    Ok(SendQueueUpdate {
                        room_id,
                        update: RoomSendQueueUpdate::SentEvent { .. },
                    }) => {
                        failures.reset(&room_id);
                    }
                    // The user's Retry: a fresh count for that room.
                    Ok(SendQueueUpdate {
                        room_id,
                        update: RoomSendQueueUpdate::RetryEvent { .. },
                    }) => {
                        failures.reset(&room_id);
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => failures.lagged(),
                    Err(RecvError::Closed) => break,
                },
                changed = recovered.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    for room_id in failures.recovered() {
                        let room = RoomId::from(room_id.to_string());
                        reenable(&watch_ctx, &client, &room_id, room);
                    }
                }
                Some(_) = reenables.join_next(), if !reenables.is_empty() => {}
            }
        }
    });
    ctx.replace_task("timeline.queue_errors", task.abort_handle());
}

/// Turns the queue of `room_id` back on, which sends its waiting echoes again, in order.
fn reenable(ctx: &CoreCtx, client: &matrix_sdk::Client, room_id: &OwnedRoomId, room: RoomId) {
    let Some(sdk_room) = client.get_room(room_id) else {
        return;
    };
    tracing::info!(room = %room_id, "re-enabling the send queue after a recoverable error");
    sdk_room.send_queue().set_enabled(true);
    ctx.emit(Event::Timeline(TimelineEvt::SendQueue {
        room,
        enabled: true,
    }));
}

/// The SDK room of `room`, for its own send queue.
fn sdk_room(ctx: &CoreCtx, room: &RoomId) -> Result<matrix_sdk::Room, ErrorKind> {
    let client = ctx
        .client()
        .ok_or_else(|| TimelineError::NotLoggedIn.kind())?;
    let id = matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(|_| ErrorKind::NotFound)?;
    client.get_room(&id).ok_or(ErrorKind::NotFound)
}

/// The send handle of the local echo `key` points to, in the room's open timeline.
async fn local_echo(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    key: &EventKey,
) -> Result<SendHandle, ErrorKind> {
    if matches!(key, EventKey::Remote(_)) {
        return Err(ErrorKind::Other("not a local echo".to_owned()));
    }
    let id = item_id(key)?;
    let timeline = registry::current(reg, ctx, room)
        .await
        .map_err(|err| err.kind())?;
    let items = timeline.items().await;
    let handle = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.identifier() == id)
        .and_then(|event| event.local_echo_send_handle());
    handle.ok_or(ErrorKind::NotFound)
}

/// Retries the echo, then re-enables the send queue of its room (a failed send disables
/// that room's queue only). The queue is announced as enabled once the retry was accepted.
async fn unwedge_echo(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    key: &EventKey,
) -> Result<(), ErrorKind> {
    let handle = local_echo(reg, ctx, room, key).await?;
    handle
        .unwedge()
        .await
        .map_err(|err| ErrorKind::Other(err.to_string()))?;
    sdk_room(ctx, room)?.send_queue().set_enabled(true);
    ctx.emit(Event::Timeline(TimelineEvt::SendQueue {
        room: room.clone(),
        enabled: true,
    }));
    Ok(())
}

/// Removes the echo from the queue. Fails when the server already has the event.
async fn abort_echo(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    key: &EventKey,
) -> Result<(), ErrorKind> {
    let handle = local_echo(reg, ctx, room, key).await?;
    match handle.abort().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(ErrorKind::Other("already sent".to_owned())),
        Err(err) => Err(ErrorKind::Other(err.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::{EventSendState, Timeline, TimelineItem};
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::{Request, ResponseTemplate};

    use super::*;
    use crate::api::EventId;
    use crate::api::timeline::{TextFormat, TextKind};
    use crate::test_util::{self, await_event};
    use crate::timeline::send;

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn retry_delay_grows_then_gives_up_at_the_cap() {
        assert_eq!(retry_delay(1, false), Some(RETRY_BASE));
        assert_eq!(retry_delay(2, false), Some(RETRY_BASE * 2));
        assert_eq!(retry_delay(MAX_AUTO_RETRIES, false), None);
        assert_eq!(retry_delay(u32::MAX, false), None);
    }

    #[test]
    fn an_error_the_server_answered_is_not_retried_by_the_queue() {
        // The SDK sent the request 3 times already: 3 attempts in all, not 9.
        assert_eq!(retry_delay(1, true), None);
    }

    #[test]
    fn three_failures_without_an_answer_park_the_room_and_the_recovery_returns_it() {
        let mut failures = Failures::default();
        let room = room_id!("!room:localhost").to_owned();
        assert!(failures.recoverable(&room, false).is_some());
        assert!(failures.recoverable(&room, false).is_some());
        // The cap: the queue stays disabled, the timer is out of retries.
        assert_eq!(failures.recoverable(&room, false), None);

        assert_eq!(failures.recovered(), vec![room.clone()]);
        // Resumed once: the count starts again, and nothing is parked any more.
        assert!(failures.recovered().is_empty());
        assert_eq!(failures.recoverable(&room, false), Some(RETRY_BASE));
    }

    #[test]
    fn a_room_whose_failure_the_server_answered_is_not_resumed_by_the_recovery() {
        let mut failures = Failures::default();
        let room = room_id!("!room:localhost").to_owned();
        assert_eq!(failures.recoverable(&room, true), None);

        assert!(failures.recovered().is_empty());
    }

    #[test]
    fn a_parked_room_leaves_the_set_on_a_later_answer_a_send_or_a_retry() {
        let room = room_id!("!room:localhost").to_owned();
        let park = |failures: &mut Failures| {
            for _ in 0..MAX_AUTO_RETRIES {
                failures.recoverable(&room, false);
            }
        };
        let mut failures = Failures::default();
        park(&mut failures);
        failures.recoverable(&room, true);
        assert!(failures.recovered().is_empty());

        park(&mut failures);
        failures.unrecoverable(&room);
        assert!(failures.recovered().is_empty());

        park(&mut failures);
        failures.reset(&room);
        assert!(failures.recovered().is_empty());
    }

    #[tokio::test]
    async fn the_recovery_signal_re_enables_only_the_rooms_parked_without_an_answer() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let room_id = room_id!("!room:localhost").to_owned();
        let mut failures = Failures::default();
        for _ in 0..MAX_AUTO_RETRIES {
            failures.recoverable(&room_id, false);
        }

        for parked in failures.recovered() {
            reenable(&ctx, &client, &parked, RoomId::from(parked.to_string()));
        }

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: true, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::SendQueue {
                room: RoomId::from(ROOM),
                enabled: true,
            }))
        );
    }

    #[tokio::test]
    async fn an_answered_503_stays_disabled_after_the_recovery_signal() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        server
            .mock_room_send()
            .respond_with(move |_: &Request| {
                count.fetch_add(1, Ordering::SeqCst);
                unavailable()
            })
            .mount()
            .await;
        start_error_watch(&ctx).await;
        send::handle(
            &Registry::default(),
            send::NewText {
                request: RequestId::next(),
                room: RoomId::from(ROOM),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
                mentions_room: false,
            },
            &ctx,
        )
        .await;
        let stopped = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: false, .. })
            )
        })
        .await;
        assert!(stopped.is_some(), "the queue never stopped");

        ctx.signal_server_recovered();

        // The server answered the failure: Retry only, no `enabled: true` and no new attempt.
        let resumed = await_event(&mut rx, Duration::from_millis(300), |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: true, .. })
            )
        })
        .await;
        assert_eq!(resumed, None);
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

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

    /// The homeserver refuses the send for good: the echo wedges and the queue stops.
    fn forbidden() -> ResponseTemplate {
        ResponseTemplate::new(403)
            .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "refused" }))
    }

    /// The homeserver accepts the send.
    fn sent() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent:localhost" }))
    }

    /// The items of `timeline` now.
    async fn items_of(timeline: &Timeline) -> Vec<Arc<TimelineItem>> {
        timeline.items().await.iter().cloned().collect()
    }

    /// The send state of every local echo in `items`.
    fn local_states(items: &[Arc<TimelineItem>]) -> Vec<EventSendState> {
        items
            .iter()
            .filter_map(|item| item.as_event()?.send_state().cloned())
            .collect()
    }

    /// The key of the first local echo in `items`.
    fn local_key(items: &[Arc<TimelineItem>]) -> Option<EventKey> {
        items
            .iter()
            .filter_map(|item| item.as_event())
            .find_map(|event| {
                event
                    .transaction_id()
                    .map(|txn| EventKey::Local(txn.to_string()))
            })
    }

    /// Follows the timeline's diffs until `done` holds for its items, or the test times out.
    async fn wait_for(timeline: &Timeline, done: impl Fn(&[Arc<TimelineItem>]) -> bool) -> bool {
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let items = items_of(timeline).await;
                if done(&items) {
                    return true;
                }
                if diffs.next().await.is_none() {
                    return false;
                }
            }
        })
        .await
        .unwrap_or(false)
    }

    #[tokio::test]
    async fn retry_unwedges_failed_echo() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        // The first send is refused, the next ones succeed.
        let sends = Arc::new(AtomicUsize::new(0));
        let count = sends.clone();
        server
            .mock_room_send()
            .respond_with(move |_: &Request| {
                if count.fetch_add(1, Ordering::SeqCst) == 0 {
                    forbidden()
                } else {
                    sent()
                }
            })
            .mount()
            .await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        send::handle(
            &reg,
            send::NewText {
                request: RequestId::next(),
                room: room.clone(),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
                mentions_room: false,
            },
            &ctx,
        )
        .await;
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let failed = |items: &[Arc<TimelineItem>]| {
            local_states(items)
                .iter()
                .any(|state| matches!(state, EventSendState::SendingFailed { .. }))
        };
        assert!(wait_for(&timeline, failed).await, "the echo never failed");
        let key = local_key(&items_of(&timeline).await).expect("a local echo");

        let request = RequestId::next();
        retry(&reg, request, room.clone(), key, &ctx).await;

        let queue_on = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: true, .. })
            )
        })
        .await;
        assert_eq!(
            queue_on,
            Some(Event::Timeline(TimelineEvt::SendQueue {
                room: RoomId::from(ROOM),
                enabled: true,
            })),
            "the room's send queue was not re-enabled"
        );
        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { .. }))
        })
        .await;
        assert_eq!(done, Some(Event::Timeline(TimelineEvt::Done { request })));
        let sent_state = |items: &[Arc<TimelineItem>]| {
            local_states(items)
                .iter()
                .any(|state| matches!(state, EventSendState::Sent { .. }))
        };
        assert!(
            wait_for(&timeline, sent_state).await,
            "the echo was not sent"
        );
        assert_eq!(sends.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn cancel_aborts_queued_echo() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        // With the queue off the echo stays queued: the server must never see it.
        client.send_queue().set_enabled(false).await;
        server
            .mock_room_send()
            .ok(event_id!("$never:localhost"))
            .expect(0)
            .mount()
            .await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        send::handle(
            &reg,
            send::NewText {
                request: RequestId::next(),
                room: room.clone(),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
                mentions_room: false,
            },
            &ctx,
        )
        .await;
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let queued = |items: &[Arc<TimelineItem>]| !local_states(items).is_empty();
        assert!(
            wait_for(&timeline, queued).await,
            "the echo was never queued"
        );
        let key = local_key(&items_of(&timeline).await).expect("a local echo");

        let request = RequestId::next();
        cancel(&reg, request, room.clone(), key, &ctx).await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { .. }))
        })
        .await;
        assert_eq!(done, Some(Event::Timeline(TimelineEvt::Done { request })));
        let gone = |items: &[Arc<TimelineItem>]| local_states(items).is_empty();
        assert!(wait_for(&timeline, gone).await, "the echo is still there");
    }

    #[tokio::test]
    async fn retry_unknown_key_reports_not_found() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let request = RequestId::next();

        retry(
            &Registry::default(),
            request,
            RoomId::from(ROOM),
            EventKey::Local("unknown".to_owned()),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Timeline,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn remote_key_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let key = EventKey::Remote(EventId::from("$abc:localhost"));
        let reg = Registry::default();

        let retried = RequestId::next();
        retry(&reg, retried, RoomId::from(ROOM), key.clone(), &ctx).await;
        let cancelled = RequestId::next();
        cancel(&reg, cancelled, RoomId::from(ROOM), key, &ctx).await;

        for request in [retried, cancelled] {
            let got = await_event(&mut rx, TIMEOUT, |evt| {
                matches!(
                    evt,
                    Event::Error {
                        area: Area::Timeline,
                        ..
                    }
                )
            })
            .await;
            assert_eq!(
                got,
                Some(Event::Error {
                    area: Area::Timeline,
                    request: Some(request),
                    kind: ErrorKind::Other("not a local echo".to_owned()),
                })
            );
        }
    }

    #[tokio::test]
    async fn refused_send_reports_queue_disabled() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .respond_with(|_: &Request| forbidden())
            .mount()
            .await;
        start_error_watch(&ctx).await;

        send::handle(
            &Registry::default(),
            send::NewText {
                request: RequestId::next(),
                room: RoomId::from(ROOM),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
                mentions_room: false,
            },
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: false, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::SendQueue {
                room: RoomId::from(ROOM),
                enabled: false,
            })),
            "the queue error was not reported for its room"
        );
    }

    /// The homeserver is down: a 5xx, which the SDK treats as recoverable.
    fn unavailable() -> ResponseTemplate {
        ResponseTemplate::new(503)
            .set_body_json(json!({ "errcode": "M_UNKNOWN", "error": "server down" }))
    }

    #[tokio::test]
    async fn a_failed_send_holds_the_later_ones_until_retry_then_all_go_out_in_order() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        // The server is down until the test flips `up`; `attempts` counts every PUT, `order`
        // the bodies accepted.
        let up = Arc::new(AtomicBool::new(false));
        let attempts = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let (is_up, count, accepted) = (up.clone(), attempts.clone(), order.clone());
        server
            .mock_room_send()
            .respond_with(move |request: &Request| {
                count.fetch_add(1, Ordering::SeqCst);
                if is_up.load(Ordering::SeqCst) {
                    if let Ok(mut bodies) = accepted.lock() {
                        bodies.push(String::from_utf8_lossy(&request.body).into_owned());
                    }
                    sent()
                } else {
                    unavailable()
                }
            })
            .mount()
            .await;
        start_error_watch(&ctx).await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        for body in ["first", "second"] {
            send::handle(
                &reg,
                send::NewText {
                    request: RequestId::next(),
                    room: room.clone(),
                    body: body.to_owned(),
                    format: TextFormat::Plain,
                    kind: TextKind::Text,
                    emoticons: Vec::new(),
                    mentions_room: false,
                },
                &ctx,
            )
            .await;
        }
        // The first send fails: the queue stops, after the SDK's own 3 requests and no more
        // (R-resr-1: a 503 was sent 9 times).
        let stopped = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: false, .. })
            )
        })
        .await;
        assert!(stopped.is_some(), "the queue never stopped");
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let failed = |items: &[Arc<TimelineItem>]| {
            local_states(items)
                .iter()
                .any(|state| matches!(state, EventSendState::SendingFailed { .. }))
        };
        assert!(wait_for(&timeline, failed).await, "the echo never failed");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);

        // The server comes back, but the queue does not restart by itself: the second message
        // waits behind the failed one (the UI says so), nothing is sent out of order.
        up.store(true, Ordering::SeqCst);
        let before = local_states(&items_of(&timeline).await);
        assert!(
            before
                .iter()
                .any(|state| matches!(state, EventSendState::NotSentYet { .. })),
            "the second message must stay queued"
        );
        assert_eq!(attempts.load(Ordering::SeqCst), 3);

        // Retry on the failed row sends both, first before second.
        let key = local_key(&items_of(&timeline).await).expect("a local echo");
        retry(&reg, RequestId::next(), room.clone(), key, &ctx).await;
        let both_sent = |items: &[Arc<TimelineItem>]| {
            let states = local_states(items);
            states.len() == 2
                && states
                    .iter()
                    .all(|state| matches!(state, EventSendState::Sent { .. }))
        };
        assert!(
            wait_for(&timeline, both_sent).await,
            "Retry did not send the queued messages"
        );
        let bodies = order.lock().unwrap().clone();
        assert_eq!(bodies.len(), 2, "each message must be sent exactly once");
        assert!(bodies[0].contains("first") && bodies[1].contains("second"));
    }

    #[tokio::test]
    async fn queue_start_restarts_watch_on_client_change() {
        let (_server_a, client_a) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client_a);
        start(&ctx);
        // The watch of the first client is running before the account changes.
        tokio::task::yield_now().await;

        // A second account whose sends are refused.
        let server_b = MatrixMockServer::new().await;
        let client_b = server_b.client_builder().build().await;
        server_b
            .sync_joined_room(&client_b, room_id!("!room:localhost"))
            .await;
        server_b.mock_room_state_encryption().plain().mount().await;
        server_b
            .mock_room_send()
            .respond_with(|_: &Request| forbidden())
            .mount()
            .await;
        ctx.set_client(Some(client_b));
        // The restarted watch subscribes to the new client's errors before its send fails.
        tokio::task::yield_now().await;

        send::handle(
            &Registry::default(),
            send::NewText {
                request: RequestId::next(),
                room: RoomId::from(ROOM),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                emoticons: Vec::new(),
                mentions_room: false,
            },
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Timeline(TimelineEvt::SendQueue { enabled: false, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::SendQueue {
                room: RoomId::from(ROOM),
                enabled: false,
            })),
            "the new account's queue errors were not watched"
        );
    }
}
