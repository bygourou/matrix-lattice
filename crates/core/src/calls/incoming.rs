//! Incoming calls (8.1b): the rings and notifications other users send for a call, shown until they
//! end, and the decline of one. One handler per client reads the timeline of every room. A ring ends
//! once, whichever comes first: its expiry, this device joining the call, a decline from this user,
//! or nobody left in the call (see [`Incoming::end`] and [`Incoming::end_room`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::AbortHandle;
use tracing::debug;

use crate::api::calls::CallIntent;
use crate::api::{CallsEvt, Event, EventId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::CallsError;
use super::call::{NOTIFICATION_EVENT_TYPE, Slot};
use super::membership::{MEMBER_EVENT_TYPE, read_state, room_call};

/// The notification types of a ring: the MSC4075 type that calls send, and its spec name.
const NOTIFICATION_TYPES: [&str; 2] = [NOTIFICATION_EVENT_TYPE, "m.rtc.notification"];
/// The decline types: the MSC4310 one this client sends, and the spec name, which is also read.
const DECLINE_TYPES: [&str; 2] = ["org.matrix.msc4310.rtc.decline", "m.rtc.decline"];
/// The decline type this client sends.
const DECLINE_EVENT_TYPE: &str = DECLINE_TYPES[0];
/// The longest a ring is shown, whatever the lifetime of its notification, in milliseconds.
const MAX_RING_MS: u64 = 120_000;
/// How far the sender's timestamp may differ from the server's before the server's is used.
const MAX_SENDER_SKEW_MS: u64 = 20_000;

/// The time in milliseconds since the Unix epoch, as the handler reads it.
pub(crate) type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The slots of the calls handler, by room (see [`Slot`]).
pub(crate) type Slots = Arc<Mutex<BTreeMap<RoomId, Arc<Slot>>>>;

/// The fields of a timeline event that the handler reads.
#[derive(Deserialize)]
struct TimelineEvent {
    #[serde(rename = "type")]
    kind: String,
    sender: String,
    event_id: String,
    origin_server_ts: u64,
    #[serde(default)]
    content: Value,
}

/// The fields of a ring or notification that the handler reads.
struct Notice {
    /// Whether it rings: a direct message of two, not a notification of the room.
    ring: bool,
    intent: CallIntent,
    lifetime_ms: u64,
    sender_ts: Option<u64>,
}

/// A ring that is shown: its room, and the timer that ends it at its expiry. Dropping it aborts the
/// timer, so a ring that is removed never ends later.
struct Ring {
    room: RoomId,
    timer: AbortHandle,
}

impl Drop for Ring {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

/// What the handler and the expiry timers share.
struct Shared {
    ctx: CoreCtx,
    /// The user and device of the client.
    me: (String, String),
    clock: Clock,
    slots: Slots,
    /// The rings shown, by notification. `None` once the handler is dropped: nothing is shown or
    /// ended after that.
    rings: Mutex<Option<BTreeMap<EventId, Ring>>>,
}

/// The incoming-call handler of one client. Dropping it removes the handler from the client, and
/// drops the rings shown without a [`CallsEvt::RingingEnded`].
pub(crate) struct Incoming {
    shared: Arc<Shared>,
    _handler: EventHandlerDropGuard,
}

impl Incoming {
    /// Ends the ring of `notification`, if it is shown.
    pub(crate) fn end(&self, notification: &EventId) {
        self.shared.end(notification);
    }

    /// Ends every ring shown in `room`: this device joined the call of the room.
    pub(crate) fn end_room(&self, room: &RoomId) {
        self.shared.end_room(room);
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let rings = self
            .shared
            .rings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(rings);
    }
}

/// Starts handling the rings and notifications of `client`. `None` when no account is logged in:
/// without a user and device, the own notifications cannot be told apart. `slots` tell whether a
/// call of this device is held in a room, and `clock` gives the time.
pub(crate) fn start(
    ctx: &CoreCtx,
    client: &Client,
    slots: Slots,
    clock: Clock,
) -> Option<Incoming> {
    let me = (
        client.user_id()?.to_string(),
        client.device_id()?.to_string(),
    );
    let shared = Arc::new(Shared {
        ctx: ctx.clone(),
        me,
        clock,
        slots,
        rings: Mutex::new(Some(BTreeMap::new())),
    });
    let handler_shared = Arc::clone(&shared);
    let handle = client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
        let shared = Arc::clone(&handler_shared);
        async move { shared.on_timeline(&raw, &room).await }
    });
    let handler = client.event_handler_drop_guard(handle);
    Some(Incoming {
        shared,
        _handler: handler,
    })
}

/// Sends the decline of `notification` to `room`: a room event that points at the notification.
pub(crate) async fn send_decline(room: &Room, notification: &EventId) -> Result<(), CallsError> {
    let content = json!({
        "m.relates_to": {"rel_type": "m.reference", "event_id": notification.as_str()},
    });
    room.send_raw(DECLINE_EVENT_TYPE, content).await?;
    Ok(())
}

/// Reads a ring or notification. `None` when the type or the lifetime is missing or unknown.
fn parse_notice(content: &Value) -> Option<Notice> {
    let ring = match content.get("notification_type")?.as_str()? {
        "ring" => true,
        "notification" => false,
        _ => return None,
    };
    let lifetime_ms = content.get("lifetime")?.as_u64()?;
    let intent = match content.get("m.call.intent").and_then(Value::as_str) {
        Some("audio") => CallIntent::Audio,
        _ => CallIntent::Video,
    };
    Some(Notice {
        ring,
        intent,
        lifetime_ms,
        sender_ts: content.get("sender_ts").and_then(Value::as_u64),
    })
}

/// When the notification was sent: the sender's timestamp, unless it is missing or too far from the
/// server's, which is then used.
fn sent_at(sender_ts: Option<u64>, origin_ts: u64) -> u64 {
    match sender_ts {
        Some(ts) if ts.abs_diff(origin_ts) <= MAX_SENDER_SKEW_MS => ts,
        _ => origin_ts,
    }
}

impl Shared {
    /// Runs `f` on the rings shown. `None` once the handler is dropped.
    fn with_rings<T>(&self, f: impl FnOnce(&mut BTreeMap<EventId, Ring>) -> T) -> Option<T> {
        let mut guard = self.rings.lock().unwrap_or_else(PoisonError::into_inner);
        guard.as_mut().map(f)
    }

    /// Ends the ring of `notification` when it is shown: the ring is removed, and its end is sent.
    /// The ring is removed under the lock, so it ends once, whichever comes first.
    fn end(&self, notification: &EventId) {
        let removed = self
            .with_rings(|rings| rings.remove(notification))
            .flatten();
        if let Some(ring) = removed {
            self.ctx.emit(Event::Calls(CallsEvt::RingingEnded {
                room: ring.room.clone(),
                notification: notification.clone(),
            }));
        }
    }

    /// Ends every ring shown in `room`.
    fn end_room(&self, room: &RoomId) {
        let ids = self
            .with_rings(|rings| {
                rings
                    .iter()
                    .filter(|(_, ring)| &ring.room == room)
                    .map(|(id, _)| id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for id in ids {
            self.end(&id);
        }
    }

    /// Whether a ring is shown in `room`.
    fn shows_ring_in(&self, room: &RoomId) -> bool {
        self.with_rings(|rings| rings.values().any(|ring| &ring.room == room))
            .unwrap_or(false)
    }

    /// Whether this device holds a call of `room`. A slot that is locked is a join or a leave in
    /// progress, so the device counts as in the call.
    fn in_call(&self, room: &RoomId) -> bool {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(room)
            .cloned();
        let Some(slot) = slot else {
            return false;
        };
        slot.try_lock().map_or(true, |guard| guard.is_some())
    }

    /// Whether this device is live in the call of `room`, by the membership state of the room.
    async fn live_here(&self, room: &Room, now: u64) -> bool {
        match read_state(room).await {
            Ok(members) => room_call(&members, now, (self.me.0.as_str(), self.me.1.as_str()))
                .is_some_and(|call| call.joined_by_me),
            Err(err) => {
                debug!("cannot read the call of a room: {err}");
                false
            }
        }
    }

    /// Routes a timeline event: a ring, a decline, or a membership of a room call.
    async fn on_timeline(self: &Arc<Self>, raw: &Raw<AnySyncTimelineEvent>, room: &Room) {
        // The event types are custom ones, so the cast check of the SDK does not apply.
        let Ok(event) = raw.deserialize_as_unchecked::<TimelineEvent>() else {
            return;
        };
        let kind = event.kind.as_str();
        if NOTIFICATION_TYPES.contains(&kind) {
            self.on_notification(room, event).await;
        } else if DECLINE_TYPES.contains(&kind) {
            self.on_decline(&event);
        } else if kind == MEMBER_EVENT_TYPE {
            self.on_member(room).await;
        }
    }

    /// Shows a ring or a notification from another user, unless it expired, this device is in the
    /// call of its room already, or it is shown already.
    async fn on_notification(self: &Arc<Self>, room: &Room, event: TimelineEvent) {
        if event.sender == self.me.0 {
            return;
        }
        let Some(notice) = parse_notice(&event.content) else {
            return;
        };
        let room_id = RoomId::from(room.room_id().as_str());
        let now = (self.clock)();
        let sent = sent_at(notice.sender_ts, event.origin_server_ts);
        let ends = sent.saturating_add(notice.lifetime_ms);
        if ends <= now {
            return;
        }
        if self.in_call(&room_id) || self.live_here(room, now).await {
            return;
        }
        let expires_at_ms = ends.min(now.saturating_add(MAX_RING_MS));
        let notification = EventId::from(event.event_id.as_str());
        let wait = Duration::from_millis(expires_at_ms.saturating_sub(now));
        let timer = {
            let shared = Arc::clone(self);
            let notification = notification.clone();
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                shared.end(&notification);
            })
        };
        let ring = Ring {
            room: room_id.clone(),
            timer: timer.abort_handle(),
        };
        self.with_rings(|rings| {
            // A notification that is shown already is not shown twice: its new ring is dropped.
            if rings.contains_key(&notification) {
                return;
            }
            rings.insert(notification.clone(), ring);
            // Emitted under the lock, so the end of this ring cannot be sent before its start.
            self.ctx.emit(Event::Calls(CallsEvt::Ringing {
                room: room_id,
                notification,
                sender: UserId::from(event.sender.as_str()),
                intent: notice.intent,
                ring: notice.ring,
                expires_at_ms,
            }));
        });
    }

    /// Ends the ring of the notification a decline from this user points at.
    fn on_decline(&self, event: &TimelineEvent) {
        if event.sender != self.me.0 {
            return;
        }
        let target = event
            .content
            .pointer("/m.relates_to/event_id")
            .and_then(Value::as_str);
        if let Some(target) = target {
            self.end(&EventId::from(target));
        }
    }

    /// Ends the rings of a room when no device is live in its call any more.
    async fn on_member(&self, room: &Room) {
        let room_id = RoomId::from(room.room_id().as_str());
        if !self.shows_ring_in(&room_id) {
            return;
        }
        let now = (self.clock)();
        match read_state(room).await {
            Ok(members) => {
                if room_call(&members, now, (self.me.0.as_str(), self.me.1.as_str())).is_none() {
                    self.end_room(&room_id);
                }
            }
            Err(err) => debug!("cannot read the call of a room: {err}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::{CallsCmd, RequestId};
    use crate::calls::CallsHandler;
    use crate::calls::membership::{join_content, now_ms};
    use crate::calls::test_support::{ROOM, SERVICE, joined_room_of, member_event, serve_sync};
    use crate::ctx::AreaHandler;
    use crate::test_util::{await_event, test_config};

    const ALICE: &str = "@alice:localhost";
    const BOB: &str = "@bob:localhost";
    const DEVICE: &str = "DEVICEID";

    /// A context in `dir`, with the events of the tests.
    fn ctx_in(dir: &tempfile::TempDir) -> CoreCtx {
        CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16))
    }

    /// A client logged in as alice on `DEVICE`, in the room with the state `events`.
    async fn alice_room(server: &MatrixMockServer, events: Vec<Value>) -> (Client, Room) {
        let user: OwnedUserId = ALICE.parse().unwrap();
        let device: OwnedDeviceId = DEVICE.into();
        let client = server
            .client_builder()
            .logged_in_with_token("1234".to_owned(), user, device)
            .build()
            .await;
        joined_room_of(server, client, events).await
    }

    /// Starts the incoming handler of `client`, with the clock fixed at `base`.
    fn start_at(ctx: &CoreCtx, client: &Client, base: u64) -> Incoming {
        let clock: Clock = Arc::new(move || base);
        start(ctx, client, Arc::new(Mutex::new(BTreeMap::new())), clock).unwrap()
    }

    /// A sync answer with the timeline events `events` of the room. Each answer has its own sync
    /// token: the SDK ignores an answer whose token it has already processed.
    fn timeline(events: Vec<Value>) -> Value {
        static BATCH: AtomicU64 = AtomicU64::new(2);
        let batch = BATCH.fetch_add(1, Ordering::Relaxed);
        json!({
            "next_batch": format!("s{batch}"),
            "rooms": {"join": {ROOM: {
                "timeline": {"events": events, "limited": false, "prev_batch": "p1"},
            }}},
        })
    }

    /// A ring or notification `event_id` of `sender`, sent by the server at `origin`.
    fn notification(event_id: &str, sender: &str, origin: u64, content: Value) -> Value {
        json!({
            "type": NOTIFICATION_EVENT_TYPE,
            "event_id": event_id,
            "sender": sender,
            "origin_server_ts": origin,
            "content": content,
        })
    }

    /// The content of a ring of `kind` sent at `sent`, that lives `lifetime` milliseconds.
    fn ring_content(kind: &str, sent: u64, lifetime: u64) -> Value {
        json!({
            "notification_type": kind,
            "sender_ts": sent,
            "lifetime": lifetime,
        })
    }

    /// The next ring event (a ring, or the end of one), in the order they are sent.
    async fn next_ring(events: &mut broadcast::Receiver<Event>) -> CallsEvt {
        let event = await_event(events, Duration::from_secs(5), |event| {
            matches!(
                event,
                Event::Calls(CallsEvt::Ringing { .. } | CallsEvt::RingingEnded { .. })
            )
        })
        .await
        .expect("a ring event");
        match event {
            Event::Calls(evt) => evt,
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[tokio::test]
    async fn ringing_emitted_for_a_ring_from_someone_else() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$ring",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;

        // No m.call.intent in the content: the call is video.
        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::Ringing {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
                sender: UserId::from(BOB),
                intent: CallIntent::Video,
                ring: true,
                expires_at_ms: base + 90_000,
            }
        );
    }

    #[tokio::test]
    async fn no_ringing_for_own_notification() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        // Alice's own ring comes first: the ring of bob that follows must be the first one shown.
        serve_sync(
            &server,
            &client,
            timeline(vec![
                notification("$own", ALICE, base, ring_content("ring", base, 90_000)),
                notification("$bob", BOB, base, ring_content("ring", base, 90_000)),
            ]),
        )
        .await;

        let CallsEvt::Ringing { notification, .. } = next_ring(&mut events).await else {
            panic!("a ring is shown");
        };
        assert_eq!(notification, EventId::from("$bob"));
    }

    #[tokio::test]
    async fn no_ringing_for_an_expired_notification() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        // Sent 100 s ago, alive for 90 s: expired. The fresh ring after it must be the first shown.
        let old = base - 100_000;
        serve_sync(
            &server,
            &client,
            timeline(vec![
                notification("$old", BOB, old, ring_content("ring", old, 90_000)),
                notification("$new", BOB, base, ring_content("ring", base, 90_000)),
            ]),
        )
        .await;

        let CallsEvt::Ringing { notification, .. } = next_ring(&mut events).await else {
            panic!("a ring is shown");
        };
        assert_eq!(notification, EventId::from("$new"));
    }

    #[tokio::test]
    async fn ringing_ends_when_it_expires() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$ring",
                BOB,
                base,
                ring_content("ring", base, 2_000),
            )]),
        )
        .await;
        assert!(matches!(
            next_ring(&mut events).await,
            CallsEvt::Ringing { .. }
        ));

        // The expiry timer was set for two seconds of the clock: under paused time it fires when
        // those two seconds have passed.
        tokio::time::pause();
        tokio::time::advance(Duration::from_millis(2_000)).await;

        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
    }

    #[tokio::test]
    async fn ringing_ends_when_we_decline_on_another_device() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$ring",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;
        assert!(matches!(
            next_ring(&mut events).await,
            CallsEvt::Ringing { .. }
        ));

        // Alice declines from her phone while the ring is shown on her laptop.
        serve_sync(
            &server,
            &client,
            timeline(vec![json!({
                "type": "org.matrix.msc4310.rtc.decline",
                "event_id": "$decline",
                "sender": ALICE,
                "origin_server_ts": base,
                "content": {"m.relates_to": {"rel_type": "m.reference", "event_id": "$ring"}},
            })]),
        )
        .await;

        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
    }

    #[tokio::test]
    async fn ringing_ends_when_the_call_has_no_member_left() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        // Bob is in the call from his laptop: the ring is for that call.
        let mut bob_content = join_content(BOB, "LAPTOP", SERVICE, None, ROOM, &CallIntent::Video);
        bob_content["created_ts"] = json!(base);
        let bob_key = "_@bob:localhost_LAPTOP_m.call";
        let bob = member_event("$bob-member", BOB, bob_key, bob_content);
        let (client, _room) = alice_room(&server, vec![bob]).await;
        let _incoming = start_at(&ctx, &client, base);
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$ring",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;
        assert!(matches!(
            next_ring(&mut events).await,
            CallsEvt::Ringing { .. }
        ));

        // Bob leaves: nobody is left in the call, so the ring ends.
        serve_sync(
            &server,
            &client,
            timeline(vec![member_event("$bob-leave", BOB, bob_key, json!({}))]),
        )
        .await;

        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
    }

    #[tokio::test]
    async fn decline_sends_the_decline_event_and_answers() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        ctx.set_client(Some(client.clone()));
        let handler = CallsHandler::default();
        handler.start(&ctx);
        let base = now_ms();
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$ring",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;
        assert!(matches!(
            next_ring(&mut events).await,
            CallsEvt::Ringing { .. }
        ));
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/send/org\.matrix\.msc4310\.rtc\.decline/",
            ))
            .and(body_partial_json(json!({
                "m.relates_to": {"rel_type": "m.reference", "event_id": "$ring"},
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$decline"})))
            .expect(1)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        handler
            .handle(
                CallsCmd::Decline {
                    request,
                    room: RoomId::from(ROOM),
                    notification: EventId::from("$ring"),
                },
                &ctx,
            )
            .await;

        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
        let answer = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Calls(CallsEvt::Declined { .. }))
        })
        .await
        .expect("the decline is answered");
        assert_eq!(
            answer,
            Event::Calls(CallsEvt::Declined {
                request,
                room: RoomId::from(ROOM),
            })
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn group_notification_has_ring_false() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$group",
                BOB,
                base,
                ring_content("notification", base, 90_000),
            )]),
        )
        .await;

        let CallsEvt::Ringing { ring, .. } = next_ring(&mut events).await else {
            panic!("a notification is shown");
        };
        assert!(!ring);
    }
}
