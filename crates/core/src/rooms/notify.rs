//! 9.1n: desktop notifications from sync. The watcher registers one handler per client. The
//! handler keeps the events the push rules say should notify, drops the account's own events
//! and the history that a sync replays, and sends what is left to the watcher, which emits it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::push::Action;
use matrix_sdk::sync::Notification;
use matrix_sdk::{Client, Room};
use tokio::sync::{mpsc, watch};

use crate::api::rooms::NotificationItem;
use crate::api::{Event, EventId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// Body of an event that sync could not decrypt.
const ENCRYPTED_BODY: &str = "Encrypted message";
/// Body of a notified event that is neither a text message nor encrypted.
const OTHER_BODY: &str = "Sent an event";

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

    let room_name = room
        .display_name()
        .await
        .map_or_else(|_| room.room_id().to_string(), |name| name.to_string());
    let sender_name = sender_name(room, sender).await;

    Some(NotificationItem {
        room: RoomId::from(room.room_id().as_str()),
        room_name,
        event: EventId::from(event.event_id().as_str()),
        sender_name,
        body: body_of(&event),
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

/// The plain body of an event: the text of a message, or a fixed text when the event is still
/// encrypted.
pub(super) fn body_of(event: &AnySyncTimelineEvent) -> String {
    match event {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncMessageLikeEvent::Original(message),
        )) => message.content.body().to_owned(),
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(_)) => {
            ENCRYPTED_BODY.to_owned()
        }
        _ => OTHER_BODY.to_owned(),
    }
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
    use matrix_sdk::ruma::{device_id, user_id};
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
    fn body_of_reads_text_and_marks_other_events() {
        let text: AnySyncTimelineEvent =
            serde_json::from_value(text("$m:localhost", ALICE, 1, "hi")).expect("message");
        assert_eq!(body_of(&text), "hi");

        let state: AnySyncTimelineEvent = serde_json::from_value(json!({
            "type": "m.room.topic",
            "event_id": "$t:localhost",
            "sender": ALICE,
            "origin_server_ts": 1,
            "state_key": "",
            "content": {"topic": "not a message"}
        }))
        .expect("state event");
        assert_eq!(body_of(&state), OTHER_BODY);
    }
}
