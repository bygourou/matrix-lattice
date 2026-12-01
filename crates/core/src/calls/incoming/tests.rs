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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
    let (client, _room) = alice_room(&server, vec![bob_joins_call("$bob-member", now_ms())]).await;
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
