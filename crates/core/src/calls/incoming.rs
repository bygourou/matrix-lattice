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
mod tests;
