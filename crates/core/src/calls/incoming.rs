//! Incoming calls (8.1b): the rings and notifications other users send for a call, shown until they
//! end, and the decline of one. One handler per client reads the timeline of every room. A ring ends
//! once, whichever comes first: its expiry, this device joining the call, a decline from this user,
//! or nobody left in the call (see [`Incoming::end`] and [`Incoming::end_room`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::events::{AnySyncStateEvent, AnySyncTimelineEvent};
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::AbortHandle;
use tracing::debug;

use crate::api::calls::{CallIntent, RoomCallVm};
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
/// The longest a seen notification is remembered, in milliseconds.
const MAX_SEEN_MS: u64 = 4 * 3_600_000;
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
    /// The rings shown and the notifications seen, under one lock. `None` once the handler is
    /// dropped: nothing is shown or ended after that.
    state: Mutex<Option<State>>,
}

/// The mutable part of [`Shared`].
#[derive(Default)]
struct State {
    /// The rings shown, by notification.
    rings: BTreeMap<EventId, Ring>,
    /// The notifications that rang, with the end of each in milliseconds. A redelivered
    /// notification is seen, so it never rings again, even after its ring ended. An entry is
    /// dropped once its end has passed.
    seen: HashMap<EventId, u64>,
}

/// The incoming-call handler of one client. Dropping it removes the handlers from the client, and
/// ends the rings shown with a [`CallsEvt::RingingEnded`] each.
pub(crate) struct Incoming {
    shared: Arc<Shared>,
    _timeline_handler: EventHandlerDropGuard,
    _state_handler: EventHandlerDropGuard,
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
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(mut state) = state {
            let ids: Vec<EventId> = state.rings.keys().cloned().collect();
            for id in &ids {
                self.shared.end_locked(&mut state, id);
            }
        }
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
        state: Mutex::new(Some(State::default())),
    });
    let timeline_shared = Arc::clone(&shared);
    let handle = client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room| {
        let shared = Arc::clone(&timeline_shared);
        async move { shared.on_timeline(&raw, &room).await }
    });
    let timeline_handler = client.event_handler_drop_guard(handle);
    // A gappy sync delivers the leave of a call in its state section, not in its timeline.
    let state_shared = Arc::clone(&shared);
    let handle = client.add_event_handler(move |raw: Raw<AnySyncStateEvent>, room: Room| {
        let shared = Arc::clone(&state_shared);
        async move {
            if is_member_event(&raw) {
                shared.on_member(&room).await;
            }
        }
    });
    let state_handler = client.event_handler_drop_guard(handle);
    Some(Incoming {
        shared,
        _timeline_handler: timeline_handler,
        _state_handler: state_handler,
    })
}

/// Whether a synced state event is a membership of a room call. The handler sees every state
/// event, so the type is checked here.
fn is_member_event(raw: &Raw<AnySyncStateEvent>) -> bool {
    matches!(raw.get_field::<String>("type"), Ok(Some(kind)) if kind == MEMBER_EVENT_TYPE)
}

/// Whether the user muted `room`: a muted room does not ring, but its call still shows in the room.
/// Read from the same push rules the notifications follow.
async fn is_muted(room: &Room) -> bool {
    room.client()
        .notification_settings()
        .await
        .get_user_defined_room_notification_mode(room.room_id())
        .await
        == Some(RoomNotificationMode::Mute)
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
    /// Runs `f` on the state. `None` once the handler is dropped.
    fn with_state<T>(&self, f: impl FnOnce(&mut State) -> T) -> Option<T> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.as_mut().map(f)
    }

    /// Removes the ring of `notification` and sends its end, if it is shown. Called under the lock,
    /// so the end of a ring is sent once, and after its start.
    fn end_locked(&self, state: &mut State, notification: &EventId) {
        if let Some(ring) = state.rings.remove(notification) {
            self.ctx.emit(Event::Calls(CallsEvt::RingingEnded {
                room: ring.room.clone(),
                notification: notification.clone(),
            }));
        }
    }

    /// Ends the ring of `notification` when it is shown.
    fn end(&self, notification: &EventId) {
        self.with_state(|state| self.end_locked(state, notification));
    }

    /// Ends every ring shown in `room`.
    fn end_room(&self, room: &RoomId) {
        self.with_state(|state| {
            let ids: Vec<EventId> = state
                .rings
                .iter()
                .filter(|(_, ring)| &ring.room == room)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                self.end_locked(state, id);
            }
        });
    }

    /// Whether a ring is shown in `room`.
    fn shows_ring_in(&self, room: &RoomId) -> bool {
        self.with_state(|state| state.rings.values().any(|ring| &ring.room == room))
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

    /// The call of `room` at `now`, by the membership state of the room. `None` when no device is
    /// live in it, or when the state cannot be read.
    async fn read_call(&self, room: &Room, now: u64) -> Option<RoomCallVm> {
        match read_state(room).await {
            Ok(members) => room_call(&members, now, (self.me.0.as_str(), self.me.1.as_str())),
            Err(err) => {
                debug!("cannot read the call of a room: {err}");
                None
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

    /// Shows a ring or a notification from another user. Nothing is shown when it expired, when the
    /// room has no live call, when this device is in the call of its room already, or when it was
    /// seen already (a redelivered one, even after its ring ended).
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
        if ends <= now || self.in_call(&room_id) || is_muted(room).await {
            return;
        }
        let Some(call) = self.read_call(room, now).await else {
            return;
        };
        if self.has_me(&call) {
            return;
        }
        let expires_at_ms = ends.min(now.saturating_add(MAX_RING_MS));
        let notification = EventId::from(event.event_id.as_str());
        let wait = Duration::from_millis(expires_at_ms.saturating_sub(now));
        self.with_state(|state| {
            state.seen.retain(|_, seen_ends| *seen_ends > now);
            if state.seen.contains_key(&notification) {
                return;
            }
            let timer = {
                let shared = Arc::clone(self);
                let notification = notification.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    shared.end(&notification);
                })
            };
            // Capped, so a huge lifetime cannot keep the entry for ever.
            state.seen.insert(
                notification.clone(),
                ends.min(now.saturating_add(MAX_SEEN_MS)),
            );
            state.rings.insert(
                notification.clone(),
                Ring {
                    room: room_id.clone(),
                    timer: timer.abort_handle(),
                },
            );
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

    /// Whether this user is in `call` from any device: a ring stops once answered elsewhere.
    fn has_me(&self, call: &RoomCallVm) -> bool {
        call.joined_by_me || call.members.iter().any(|m| m.user.as_str() == self.me.0)
    }

    /// Ends the rings of a room when no device is live in its call any more, or when this user
    /// joined it from any device.
    async fn on_member(&self, room: &Room) {
        let room_id = RoomId::from(room.room_id().as_str());
        if !self.shows_ring_in(&room_id) {
            return;
        }
        let now = (self.clock)();
        match read_state(room).await {
            Ok(members) => {
                let call = room_call(&members, now, (self.me.0.as_str(), self.me.1.as_str()));
                if call.is_none_or(|call| self.has_me(&call)) {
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
    use crate::calls::test_support::{
        ROOM, SERVICE, bob_joins_call, bob_leaves_call, joined_room_of, member_event, serve_sync,
    };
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

    /// A sync answer with the state events `state` and the timeline events `events` of the room; the
    /// timeline has a gap when `limited`. Each answer has its own sync token: the SDK ignores an
    /// answer whose token it has already processed.
    fn sync_answer(state: Vec<Value>, events: Vec<Value>, limited: bool) -> Value {
        static BATCH: AtomicU64 = AtomicU64::new(2);
        let batch = BATCH.fetch_add(1, Ordering::Relaxed);
        json!({
            "next_batch": format!("s{batch}"),
            "rooms": {"join": {ROOM: {
                "state": {"events": state},
                "timeline": {"events": events, "limited": limited, "prev_batch": "p1"},
            }}},
        })
    }

    /// A sync answer with the timeline events `events` of the room.
    fn timeline(events: Vec<Value>) -> Value {
        sync_answer(Vec::new(), events, false)
    }

    /// A decline from `sender` of the ring `target`, sent from another device of the user.
    fn decline_of(sender: &str, target: &str) -> Value {
        json!({
            "type": "org.matrix.msc4310.rtc.decline",
            "event_id": "$decline",
            "sender": sender,
            "origin_server_ts": 1000,
            "content": {"m.relates_to": {"rel_type": "m.reference", "event_id": target}},
        })
    }

    /// Asserts that no event is queued. A sync awaits its handlers, so the events they emit are
    /// queued when the sync returns.
    fn assert_quiet(events: &mut broadcast::Receiver<Event>) {
        match events.try_recv() {
            Err(broadcast::error::TryRecvError::Empty) => {}
            other => panic!("unexpected event {other:?}"),
        }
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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

    /// Account data with the server's default push rules and a mute override for `ROOM`.
    fn muted_room_account() -> Value {
        let mut global = serde_json::to_value(matrix_sdk::ruma::push::Ruleset::server_default(
            matrix_sdk::ruma::user_id!("@alice:localhost"),
        ))
        .expect("the default rules serialize");
        let overrides = global
            .get_mut("override")
            .and_then(Value::as_array_mut)
            .expect("the default rules have overrides");
        overrides.push(json!({
            "rule_id": ROOM,
            "default": false,
            "enabled": true,
            "conditions": [{"kind": "event_match", "key": "room_id", "pattern": ROOM}],
            "actions": [],
        }));
        json!({"type": "m.push_rules", "content": {"global": global}})
    }

    #[tokio::test]
    async fn no_ringing_in_a_muted_room() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        // The mute comes first, in its own sync, so the ring is judged against it.
        let mut mute = sync_answer(Vec::new(), Vec::new(), false);
        mute["account_data"] = json!({"events": [muted_room_account()]});
        serve_sync(&server, &client, mute).await;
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

        assert_quiet(&mut events);
    }

    #[tokio::test]
    async fn no_ringing_for_own_notification() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    async fn ringing_ends_when_we_join_from_another_device() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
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

        // Alice answers on her phone: the ring on this device ends.
        let mut phone = join_content(ALICE, "PHONE", SERVICE, None, ROOM, &CallIntent::Audio);
        phone["created_ts"] = json!(base);
        let phone_key = "_@alice:localhost_PHONE_m.call";
        serve_sync(
            &server,
            &client,
            timeline(vec![member_event("$alice-phone", ALICE, phone_key, phone)]),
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
        let (client, _room) =
            alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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

    #[tokio::test]
    async fn no_second_ringing_when_a_declined_notification_is_redelivered() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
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

        // Alice declines from another device: the ring ends.
        serve_sync(&server, &client, timeline(vec![decline_of(ALICE, "$ring")])).await;
        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );

        // The sync delivers the same ring again, in a room whose call is live: it must not ring.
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
        // A new ring after it: it is the first ring shown after the end.
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$next",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;

        let CallsEvt::Ringing { notification, .. } = next_ring(&mut events).await else {
            panic!("a ring is shown");
        };
        assert_eq!(notification, EventId::from("$next"));
    }

    #[tokio::test]
    async fn no_ringing_for_a_notification_of_an_ended_call() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let (client, _room) = alice_room(&server, Vec::new()).await;
        let base = now_ms();
        let _incoming = start_at(&ctx, &client, base);

        // Bob rang while the room had no call: a catch-up of an ended call, which must not ring.
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$old",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;
        // Then a call starts and Bob rings again: the first ring shown must be this one.
        serve_sync(
            &server,
            &client,
            sync_answer(vec![bob_joins_call("$bob-member", base)], Vec::new(), false),
        )
        .await;
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$new",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;

        let CallsEvt::Ringing { notification, .. } = next_ring(&mut events).await else {
            panic!("a ring is shown");
        };
        assert_eq!(notification, EventId::from("$new"));
    }

    #[tokio::test]
    async fn ringing_ends_when_the_call_empties_in_a_gappy_sync() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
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

        // Bob leaves in a gappy sync: the leave is in the state section, not in the timeline.
        serve_sync(
            &server,
            &client,
            sync_answer(vec![bob_leaves_call("$bob-leave")], Vec::new(), true),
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
    async fn decline_send_failure_answers_error_and_keeps_ringing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
        ctx.set_client(Some(client.clone()));
        let handler = CallsHandler::default();
        handler.start(&ctx);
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
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/_matrix/client/v3/rooms/.*/send/org\.matrix\.msc4310\.rtc\.decline/",
            ))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "the decline is refused",
            })))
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

        let answer = await_event(&mut events, Duration::from_secs(5), |event| {
            matches!(event, Event::Error { .. })
        })
        .await
        .expect("the failed decline is answered");
        assert!(
            matches!(
                answer,
                Event::Error { request: Some(answered), .. } if answered == request
            ),
            "{answer:?}"
        );
        // The failed send ends nothing.
        assert_quiet(&mut events);

        // The ring expires at its expiry, once.
        tokio::time::pause();
        tokio::time::advance(Duration::from_millis(2_000)).await;
        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
        assert_quiet(&mut events);
        server.server().verify().await;
    }

    #[tokio::test]
    async fn decline_from_another_user_does_not_end_ringing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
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

        // Bob declines the ring: that is not a decline of this user, so the ring goes on.
        serve_sync(&server, &client, timeline(vec![decline_of(BOB, "$ring")])).await;
        serve_sync(
            &server,
            &client,
            timeline(vec![notification(
                "$next",
                BOB,
                base,
                ring_content("ring", base, 90_000),
            )]),
        )
        .await;

        let CallsEvt::Ringing { notification, .. } = next_ring(&mut events).await else {
            panic!("a ring is shown");
        };
        assert_eq!(notification, EventId::from("$next"));
    }

    #[tokio::test]
    async fn joining_the_room_ends_ringing() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
        let incoming = start_at(&ctx, &client, base);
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

        // The join path ends the rings of the room through `end_room`. It is called directly, as a
        // join needs the calls feature and a network.
        incoming.end_room(&RoomId::from(ROOM));

        assert_eq!(
            next_ring(&mut events).await,
            CallsEvt::RingingEnded {
                room: RoomId::from(ROOM),
                notification: EventId::from("$ring"),
            }
        );
    }

    #[tokio::test]
    async fn no_ringing_after_logout() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx_in(&dir);
        let mut events = ctx.subscribe_events();
        let server = MatrixMockServer::new().await;
        let base = now_ms();
        let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", base)]).await;
        ctx.set_client(Some(client.clone()));
        let handler = CallsHandler::default();
        handler.start(&ctx);

        // Logout: the client is set to none, and the handler drops the incoming handler of the old
        // client, which is done once the change is seen.
        ctx.set_client(None);
        tokio::time::timeout(Duration::from_secs(5), async {
            while handler.incoming.lock().unwrap().is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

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
        assert_quiet(&mut events);
    }
}
