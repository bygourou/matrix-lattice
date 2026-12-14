//! 9.1n: desktop notifications from sync. The watcher registers one handler per client. The
//! handler keeps the events the push rules say should notify, drops the account's own events
//! and the history that a sync replays, and sends what is left to the watcher, which emits it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::push::Action;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::sync::Notification;
use matrix_sdk::{Client, Room};
use tokio::sync::{mpsc, watch};

use crate::api::rooms::NotificationItem;
use crate::api::{Event, EventId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Body of an event that sync could not decrypt.
const ENCRYPTED_BODY: &str = "Encrypted message";
/// Body of a call ring: a 1:1 call invite, or the notify of a group call.
const CALL_BODY: &str = "Incoming call";
/// Body of a listed event with no readable text (the notifications panel keeps every entry).
pub(super) const OTHER_BODY: &str = "Sent an event";

/// What a handler needs from the watcher: the generation it belongs to, the time from which
/// events are new, and where to send the items.
#[derive(Clone)]
struct Sink {
    /// Bumped by the watcher on every client change; a handler whose `current` is no longer
    /// the value stays silent.
    generation: Arc<AtomicU64>,
    current: u64,
    /// Events older than this (milliseconds since the Unix epoch) are history, not new.
    since: u64,
    items: mpsc::UnboundedSender<NotificationItem>,
}

/// Registers a notification handler on each client that the watcher sees, and emits the items
/// the handlers send. Runs until the client watch channel closes.
pub(super) async fn watch_clients(ctx: &CoreCtx, mut changes: watch::Receiver<Option<Client>>) {
    let generation = Arc::new(AtomicU64::new(0));
    let (items, mut received) = mpsc::unbounded_channel();
    loop {
        let client = changes.borrow_and_update().clone();
        // Every change retires the handlers of the previous client, even when it is `None`.
        let current = generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(client) = client {
            // Handlers cannot be removed from a client: older ones stay registered and go silent.
            let sink = Sink {
                generation: Arc::clone(&generation),
                current,
                since: now_ms(),
                items: items.clone(),
            };
            register(&client, sink).await;
        }
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            Some(item) = received.recv() => {
                ctx.emit(Event::Rooms(RoomsEvt::Notification(item)));
            }
        }
    }
}

/// Adds the handler that feeds `sink` from the sync of `client`.
async fn register(client: &Client, sink: Sink) {
    client
        .register_notification_handler(
            move |notification: Notification, room: Room, client: Client| {
                let sink = sink.clone();
                async move {
                    if sink.generation.load(Ordering::SeqCst) != sink.current {
                        return;
                    }
                    let Some(own) = client.user_id() else {
                        return;
                    };
                    if let Some(item) = to_item(&notification, &room, own, sink.since).await {
                        // The receiver is gone only when the watcher is: nothing is left to tell.
                        let _ = sink.items.send(item);
                    }
                }
            },
        )
        .await;
}

/// The item for a notified event, or `None` when the event is not to be shown.
async fn to_item(
    notification: &Notification,
    room: &Room,
    own: &UserId,
    since: u64,
) -> Option<NotificationItem> {
    if !notification.actions.iter().any(Action::should_notify) {
        return None;
    }
    // Invites are stripped events with no event ID, which the contract requires: skipped.
    let RawAnySyncOrStrippedTimelineEvent::Sync(raw) = &notification.event else {
        return None;
    };
    let event = raw.deserialize().ok()?;
    let sender = event.sender();
    if sender == own || u64::from(event.origin_server_ts().0) < since {
        return None;
    }
    let sender = sender.to_owned();
    let event_id = EventId::from(event.event_id().as_str());
    // Only the events that are shown get decrypted. An event with no readable body is not shown.
    let body = body_of(&readable(room, raw, event).await)?;

    let room_name = room
        .display_name()
        .await
        .map_or_else(|_| room.room_id().to_string(), |name| name.to_string());
    let sender_name = sender_name(room, &sender).await;

    Some(NotificationItem {
        room: RoomId::from(room.room_id().as_str()),
        room_name,
        event: event_id,
        sender_name,
        body,
        is_dm: room.is_direct().await.unwrap_or(false),
        is_noisy: notification
            .actions
            .iter()
            .any(|action| action.sound().is_some()),
        is_highlight: notification.actions.iter().any(Action::is_highlight),
    })
}

/// The sender's display name in `room` from the local state, or the user ID when it has none.
/// No request is made: a member missing from the local state gets the user ID.
pub(super) async fn sender_name(room: &Room, sender: &UserId) -> String {
    match room.get_member_no_sync(sender).await {
        Ok(Some(member)) => member.display_name().map(str::to_owned),
        _ => None,
    }
    .unwrap_or_else(|| sender.to_string())
}

/// The event as the account can read it: an encrypted event is decrypted when its keys are
/// known. Any other event, and an encrypted one that stays unreadable, is returned unchanged.
pub(super) async fn readable(
    room: &Room,
    raw: &Raw<AnySyncTimelineEvent>,
    event: AnySyncTimelineEvent,
) -> AnySyncTimelineEvent {
    if !is_encrypted(&event) {
        return event;
    }
    // The event is an `m.room.encrypted` one: its JSON is the one `decrypt_event` expects.
    let encrypted = raw.cast_ref_unchecked::<OriginalSyncRoomEncryptedEvent>();
    match room.decrypt_event(encrypted, None).await {
        Ok(decrypted) => match decrypted.raw().deserialize() {
            Ok(clear) if !is_encrypted(&clear) => clear,
            Ok(_) => event,
            Err(err) => {
                tracing::debug!(error = %err, "decrypted notification event does not parse");
                event
            }
        },
        Err(err) => {
            tracing::debug!(error = %err, "notification event could not be decrypted");
            event
        }
    }
}

/// Whether `event` is an `m.room.encrypted` event.
fn is_encrypted(event: &AnySyncTimelineEvent) -> bool {
    matches!(
        event,
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(_))
    )
}

/// The plain body of a notified event: the text of a message, a fixed text for a call ring or an
/// event still encrypted. `None` for the other events (membership, state, reactions): Element does
/// not notify those, and a generic text would tell the user nothing.
pub(super) fn body_of(event: &AnySyncTimelineEvent) -> Option<String> {
    match event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(message),
        )) => Some(message.content.body().to_owned()),
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(_)) => {
            Some(ENCRYPTED_BODY.to_owned())
        }
        _ if is_call_ring(event) => Some(CALL_BODY.to_owned()),
        _ => None,
    }
}

/// Whether `event` rings a call: `m.call.invite` (1:1) or a `notify` of a group call (stable or
/// MSC4075).
fn is_call_ring(event: &AnySyncTimelineEvent) -> bool {
    matches!(
        event.event_type().to_string().as_str(),
        "m.call.invite" | "m.call.notify" | "org.matrix.msc4075.call.notify"
    )
}

/// Milliseconds since the Unix epoch, or 0 when the clock is before it.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::ruma::{device_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const ROOM: &str = "!room:localhost";
    const ME: &str = "@me:localhost";
    const ALICE: &str = "@alice:localhost";

    fn text(event_id: &str, sender: &str, ts: u64, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": event_id,
            "sender": sender,
            "origin_server_ts": ts,
            "content": {"msgtype": "m.text", "body": body}
        })
    }

    fn encrypted(event_id: &str, sender: &str, ts: u64) -> Value {
        json!({
            "type": "m.room.encrypted",
            "event_id": event_id,
            "sender": sender,
            "origin_server_ts": ts,
            "content": {
                "algorithm": "m.megolm.v1.aes-sha2",
                "sender_key": "senderkey",
                "session_id": "session",
                "device_id": "SENDERDEVICE",
                "ciphertext": "AwgAEnNvbWVjaXBoZXJ0ZXh0"
            }
        })
    }

    /// The account's own membership, which push rules need to evaluate the room.
    fn own_membership() -> Value {
        json!({
            "type": "m.room.member",
            "event_id": "$member:localhost",
            "sender": ME,
            "origin_server_ts": 1,
            "state_key": ME,
            "content": {"membership": "join", "displayname": "Me"}
        })
    }

    /// Answers the sync endpoint with one joined room holding `timeline`.
    async fn mount_sync(server: &MatrixMockServer, timeline: Vec<Value>) {
        let body = json!({
            "next_batch": "s1",
            "rooms": {"join": {ROOM: {
                "timeline": {"events": timeline},
                "state": {"events": [own_membership()]}
            }}}
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
    }

    /// A client of `ME` with one handler registered for `since`, synced once with `timeline`.
    /// Returns the items the handler sent.
    async fn notified(timeline: Vec<Value>, since: u64) -> Vec<NotificationItem> {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder_for_crypto_end_to_end(user_id!("@me:localhost"), device_id!("DEVICE"))
            .build()
            .await;
        let (items, mut received) = mpsc::unbounded_channel();
        let sink = Sink {
            generation: Arc::new(AtomicU64::new(1)),
            current: 1,
            since,
            items,
        };
        register(&client, sink).await;
        mount_sync(&server, timeline).await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        std::iter::from_fn(|| received.try_recv().ok()).collect()
    }

    #[tokio::test]
    async fn message_from_another_user_is_notified() {
        let ts = now_ms();
        let items = notified(vec![text("$msg:localhost", ALICE, ts, "hello")], 0).await;

        let [item] = items.as_slice() else {
            panic!("expected one notification, got {items:?}");
        };
        assert_eq!(item.room.as_str(), ROOM);
        assert_eq!(item.event.as_str(), "$msg:localhost");
        assert_eq!(item.body, "hello");
        assert_eq!(
            item.sender_name, ALICE,
            "no display name: the user ID is used"
        );
        assert!(!item.is_dm);
        assert!(!item.is_highlight);
    }

    #[tokio::test]
    async fn own_message_is_not_notified() {
        let items = notified(vec![text("$own:localhost", ME, now_ms(), "mine")], 0).await;
        assert!(items.is_empty(), "{items:?}");
    }

    #[tokio::test]
    async fn event_older_than_registration_is_not_notified() {
        let items = notified(vec![text("$old:localhost", ALICE, 1, "history")], now_ms()).await;
        assert!(items.is_empty(), "{items:?}");
    }

    #[tokio::test]
    async fn undecryptable_event_has_placeholder_body() {
        let items = notified(vec![encrypted("$enc:localhost", ALICE, now_ms())], 0).await;

        let [item] = items.as_slice() else {
            panic!("expected one notification, got {items:?}");
        };
        assert_eq!(item.body, ENCRYPTED_BODY);
        assert_eq!(item.event.as_str(), "$enc:localhost");
    }

    #[tokio::test]
    async fn handler_of_an_older_generation_stays_silent() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder_for_crypto_end_to_end(user_id!("@me:localhost"), device_id!("DEVICE"))
            .build()
            .await;
        let (items, mut received) = mpsc::unbounded_channel();
        let generation = Arc::new(AtomicU64::new(2));
        for current in [1, 2] {
            let sink = Sink {
                generation: Arc::clone(&generation),
                current,
                since: 0,
                items: items.clone(),
            };
            register(&client, sink).await;
        }
        mount_sync(
            &server,
            vec![text("$msg:localhost", ALICE, now_ms(), "once")],
        )
        .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let delivered: Vec<NotificationItem> =
            std::iter::from_fn(|| received.try_recv().ok()).collect();
        assert_eq!(delivered.len(), 1, "{delivered:?}");
    }

    #[test]
    fn body_of_reads_messages_and_calls_only() {
        let message: AnySyncTimelineEvent =
            serde_json::from_value(text("$m:localhost", ALICE, 1, "hi")).expect("message");
        assert_eq!(body_of(&message).as_deref(), Some("hi"));

        let invite: AnySyncTimelineEvent = serde_json::from_value(json!({
            "type": "m.call.invite",
            "event_id": "$c:localhost",
            "sender": ALICE,
            "origin_server_ts": 1,
            "content": {
                "call_id": "call-1",
                "lifetime": 60000,
                "version": "1",
                "offer": {"type": "offer", "sdp": "v=0"}
            }
        }))
        .expect("call invite");
        assert_eq!(body_of(&invite).as_deref(), Some(CALL_BODY));

        let state: AnySyncTimelineEvent = serde_json::from_value(json!({
            "type": "m.room.topic",
            "event_id": "$t:localhost",
            "sender": ALICE,
            "origin_server_ts": 1,
            "state_key": "",
            "content": {"topic": "not a message"}
        }))
        .expect("state event");
        assert_eq!(body_of(&state), None);
    }

    /// A client of `ME` synced once with the test room, and that room. The server is returned
    /// too: it must live as long as the room is used.
    async fn synced_room() -> (MatrixMockServer, Room) {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder_for_crypto_end_to_end(user_id!("@me:localhost"), device_id!("DEVICE"))
            .build()
            .await;
        mount_sync(&server, Vec::new()).await;
        client.sync_once(SyncSettings::default()).await.unwrap();
        let room = client
            .get_room(room_id!("!room:localhost"))
            .expect("the test room is joined");
        (server, room)
    }

    #[tokio::test]
    async fn readable_keeps_plain_event_unchanged() {
        let (_server, room) = synced_room().await;
        let raw: Raw<AnySyncTimelineEvent> =
            serde_json::from_value(text("$msg:localhost", ALICE, now_ms(), "hello"))
                .expect("message");
        let event = raw.deserialize().expect("message");

        let out = readable(&room, &raw, event).await;

        assert_eq!(out.event_id().as_str(), "$msg:localhost");
        assert_eq!(body_of(&out).as_deref(), Some("hello"));
    }

    #[tokio::test]
    async fn readable_keeps_placeholder_when_undecryptable() {
        let (_server, room) = synced_room().await;
        let raw: Raw<AnySyncTimelineEvent> =
            serde_json::from_value(encrypted("$enc:localhost", ALICE, now_ms()))
                .expect("encrypted event");
        let event = raw.deserialize().expect("encrypted event");

        let out = readable(&room, &raw, event).await;

        assert_eq!(body_of(&out).as_deref(), Some(ENCRYPTED_BODY));
    }

    /// A new message in a classic `/sync` response, driven through the rooms
    /// handler lifecycle (a mock server without the sliding sync feature, so
    /// detection picks the classic backend and its loop syncs), produces a
    /// `RoomsEvt::Notification` from the handler the lifecycle registers.
    #[tokio::test]
    async fn classic_sync_message_produces_a_notification() {
        use std::time::Duration;

        use crate::api::rooms::SyncStatus;
        use crate::ctx::AreaHandler;
        use crate::rooms::RoomsHandler;
        use crate::test_util::{self, classic_sync::ClassicSync};

        let alice_member = json!({
            "type": "m.room.member",
            "event_id": "$alice-member:localhost",
            "sender": ALICE,
            "origin_server_ts": 1,
            "state_key": ALICE,
            "content": {"membership": "join", "displayname": "Alice"},
        });
        let room_name = json!({
            "type": "m.room.name",
            "event_id": "$room-name:localhost",
            "sender": ALICE,
            "origin_server_ts": 1,
            "state_key": "",
            "content": {"name": "Chat"},
        });
        // Stage 0 joins the room with no message; stage 1 is set just before
        // the advance, so its message is stamped after the watcher registered.
        let joined = json!({
            "rooms": {"join": {ROOM: {
                "state": {"events": [own_membership(), alice_member, room_name]},
                "timeline": {"events": [], "limited": false, "prev_batch": "p0"},
            }}},
        });
        let sync = ClassicSync::new(vec![joined, json!({})]).await;
        let client = sync
            .server()
            .client_builder_for_crypto_end_to_end(user_id!("@me:localhost"), device_id!("DEVICE"))
            .build()
            .await;

        let dir = tempfile::tempdir().unwrap();
        let (events, mut events_rx) = tokio::sync::broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = RoomsHandler::default();
        // Starts the sync watcher and the notification watcher.
        AreaHandler::start(&handler, &ctx);
        ctx.set_client(Some(client));

        let running = test_util::await_event(&mut events_rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)))
        })
        .await;
        assert!(running.is_some(), "the classic sync never ran");

        let message = text("$classic:localhost", ALICE, now_ms(), "hello from classic");
        sync.set_body(
            1,
            json!({"rooms": {"join": {ROOM: {
                "state": {"events": []},
                "timeline": {"events": [message], "limited": false, "prev_batch": "p1"},
            }}}}),
        );
        sync.advance(1);

        let got = test_util::await_event(&mut events_rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::Notification(_)))
        })
        .await;
        let Some(Event::Rooms(RoomsEvt::Notification(item))) = got else {
            panic!("no notification for the classic message");
        };
        assert_eq!(item.room.as_str(), ROOM);
        assert_eq!(item.room_name, "Chat");
        assert_eq!(item.event.as_str(), "$classic:localhost");
        assert_eq!(item.body, "hello from classic");
        assert_eq!(item.sender_name, "Alice");
        assert!(!item.is_dm);
        assert!(!item.is_highlight);
    }
}
