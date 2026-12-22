use std::sync::atomic::{AtomicU64, Ordering};

use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

use super::*;
use crate::Core;
use crate::api::{Command, CryptoCmd};
use crate::test_util::{self, await_event};

use super::super::test_support::{AccountData, ctx_with_client, drain, logged_in};

fn flow() -> VerificationFlow {
    VerificationFlow {
        user: UserId::from("@alice:localhost"),
        flow_id: "$flow".to_owned(),
    }
}

fn auth_error(request: Option<RequestId>) -> Event {
    Event::Error {
        area: Area::Crypto,
        request,
        kind: ErrorKind::Auth,
    }
}

#[test]
fn created_request_waits_for_the_other_side() {
    let state = VerificationRequestState::Created {
        our_methods: vec![VerificationMethod::SasV1],
    };

    assert_eq!(phase_from_state(&state), Some(VerificationPhase::Waiting));
}

#[test]
fn done_request_emits_done_phase() {
    assert_eq!(
        phase_from_state(&VerificationRequestState::Done),
        Some(VerificationPhase::Done)
    );
}

#[test]
fn cancelled_phase_keeps_reason_and_side() {
    assert_eq!(
        cancelled_phase("User declined the request", false, &CancelCode::User),
        VerificationPhase::Cancelled {
            reason: "User declined the request".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        }
    );
}

#[test]
fn repeated_phase_is_not_emitted_twice() {
    let ctx_dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(ctx_dir.path(), None);
    let mut last = None;

    let first = follow(&ctx, &flow(), VerificationRequestState::Done, &mut last);
    let repeat = follow(&ctx, &flow(), VerificationRequestState::Done, &mut last);

    assert_eq!(first, Step::Over);
    assert_eq!(repeat, Step::Over);
    assert_eq!(
        drain(&mut rx),
        vec![Event::Crypto(CryptoEvt::VerificationState {
            flow: flow(),
            phase: VerificationPhase::Done,
        })]
    );
}

#[test]
fn request_older_than_the_limit_is_not_recent() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let now = u64::try_from(now).unwrap_or(u64::MAX);
    let an_hour_ago = now.saturating_sub(60 * 60 * 1000);

    assert!(is_recent(now));
    assert!(!is_recent(an_hour_ago));
}

#[tokio::test]
async fn accept_and_cancel_fail_without_client() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), None);

    accept(flow(), &ctx).await;
    cancel(flow(), &ctx).await;

    assert_eq!(drain(&mut rx), vec![auth_error(None); 2]);
}

#[tokio::test]
async fn request_fails_without_client_with_its_request_id() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), None);
    let flows = Flows::default();
    let id = RequestId::next();

    request(id, None, None, &flows, &ctx).await;

    assert_eq!(drain(&mut rx), vec![auth_error(Some(id))]);
}

#[tokio::test]
async fn watch_fails_without_client() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), None);

    watch(&Flows::default(), &ctx).await;

    assert_eq!(drain(&mut rx), vec![auth_error(None)]);
}

#[tokio::test]
async fn watch_command_fails_without_client_through_the_handler() {
    let dir = tempfile::tempdir().unwrap();
    let handle = Core::start(test_util::test_config(dir.path()));
    let mut rx = handle.subscribe();

    handle
        .send(Command::Crypto(CryptoCmd::WatchVerification))
        .unwrap();
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(
            evt,
            Event::Error {
                area: Area::Crypto,
                request: None,
                ..
            }
        )
    })
    .await;

    assert_eq!(got, Some(auth_error(None)));
}

#[tokio::test]
async fn accept_and_cancel_report_not_found_for_unknown_flow() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
    let not_found = Event::Error {
        area: Area::Crypto,
        request: None,
        kind: ErrorKind::NotFound,
    };

    accept(flow(), &ctx).await;
    let after_accept = drain(&mut rx);
    cancel(flow(), &ctx).await;
    let after_cancel = drain(&mut rx);

    assert_eq!(after_accept, vec![not_found.clone()]);
    assert_eq!(after_cancel, vec![not_found]);
}

#[tokio::test]
async fn request_for_a_user_without_identity_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
    let flows = Flows::default();
    let id = RequestId::next();

    request(
        id,
        Some(UserId::from("@nobody:localhost")),
        None,
        &flows,
        &ctx,
    )
    .await;

    assert_eq!(
        drain(&mut rx),
        vec![Event::Error {
            area: Area::Crypto,
            request: Some(id),
            kind: ErrorKind::NotFound,
        }]
    );
}

#[tokio::test]
async fn request_for_an_unknown_device_reports_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
    let flows = Flows::default();
    let id = RequestId::next();

    request(id, None, Some(DeviceId::from("NOSUCHDEVICE")), &flows, &ctx).await;

    assert_eq!(
        drain(&mut rx),
        vec![Event::Error {
            area: Area::Crypto,
            request: Some(id),
            kind: ErrorKind::NotFound,
        }]
    );
}

#[tokio::test]
async fn device_request_for_another_user_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));
    let flows = Flows::default();
    let id = RequestId::next();

    request(
        id,
        Some(UserId::from("@other:localhost")),
        Some(DeviceId::from("ANYDEVICE")),
        &flows,
        &ctx,
    )
    .await;

    assert_eq!(
        drain(&mut rx),
        vec![Event::Error {
            area: Area::Crypto,
            request: Some(id),
            kind: ErrorKind::Other("device verification is only for our own user".to_owned()),
        }]
    );
}

/// The handler count of the registration, if one is held.
async fn registered_handles(flows: &Flows) -> Option<usize> {
    lock(&flows.registration)
        .as_ref()
        .map(|registration| registration.handles.len())
}

/// Waits until the registration has `expected` handles (or none), then checks it.
async fn assert_registration(flows: &Flows, expected: Option<usize>) {
    for _ in 0..200 {
        if registered_handles(flows).await == expected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(registered_handles(flows).await, expected);
}

#[tokio::test]
async fn watch_registers_the_handlers_once_per_client() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, _rx) = ctx_with_client(dir.path(), Some(client));
    let flows = Flows::default();

    watch(&flows, &ctx).await;
    watch(&flows, &ctx).await;

    assert_eq!(registered_handles(&flows).await, Some(2));
}

#[tokio::test]
async fn logout_removes_the_handlers_and_a_new_client_gets_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;
    assert_registration(&flows, Some(2)).await;

    ctx.set_client(None);
    assert_registration(&flows, None).await;
    watch(&flows, &ctx).await;
    assert_eq!(
        drain(&mut rx),
        vec![auth_error(None)],
        "watch without a client must report it"
    );

    // A client replaced by another one, with no None in between: handlers follow it.
    ctx.set_client(Some(client));
    assert_registration(&flows, Some(2)).await;
}

const ALICE: &str = "@alice:example.org";
const BOB: &str = "@bob:example.org";
const BOB_DEVICE: &str = "B0B0B0B0B";
const ROOM: &str = "!room:example.org";

/// The current time in milliseconds since the Unix epoch, `ago` before now.
fn ms_ago(ago: Duration) -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(now.saturating_sub(ago).as_millis()).unwrap_or(u64::MAX)
}

/// A to-device verification request from `sender`'s device `BOB_DEVICE`.
fn to_device_request(sender: &str, flow_id: &str, sent_ms: u64) -> Value {
    json!({
        "type": "m.key.verification.request",
        "sender": sender,
        "content": {
            "from_device": BOB_DEVICE,
            "methods": ["m.sas.v1"],
            "timestamp": sent_ms,
            "transaction_id": flow_id,
        }
    })
}

/// A to-device cancel from `sender`'s device `BOB_DEVICE` for `flow_id`.
fn to_device_cancel(sender: &str, flow_id: &str) -> Value {
    json!({
        "type": "m.key.verification.cancel",
        "sender": sender,
        "content": {
            "transaction_id": flow_id,
            "reason": "The user cancelled the verification.",
            "code": "m.user"
        }
    })
}

/// A to-device SAS start from `sender`'s device `BOB_DEVICE` for `flow_id`.
fn to_device_start(sender: &str, flow_id: &str) -> Value {
    json!({
        "type": "m.key.verification.start",
        "sender": sender,
        "content": {
            "from_device": BOB_DEVICE,
            "transaction_id": flow_id,
            "method": "m.sas.v1",
            "key_agreement_protocols": ["curve25519-hkdf-sha256"],
            "hashes": ["sha256"],
            "message_authentication_codes": ["hkdf-hmac-sha256.v2"],
            "short_authentication_string": ["decimal", "emoji"],
        }
    })
}

/// An in-room verification request sent by `sender` in `ROOM`.
fn room_request(sender: &str, event_id: &str, sent_ms: u64) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": event_id,
        "room_id": ROOM,
        "sender": sender,
        "origin_server_ts": sent_ms,
        "content": {
            "msgtype": "m.key.verification.request",
            "body": "Verification request",
            "from_device": BOB_DEVICE,
            "methods": ["m.sas.v1"],
            "to": ALICE,
        }
    })
}

/// The next sync batch id, unique per sync so the SDK does not drop a repeated response.
static SYNC_BATCH: AtomicU64 = AtomicU64::new(1);

/// Runs one sync of `client` delivering `to_device` events and `room_events` in `ROOM`.
/// The handlers run inside `sync_once`, so their events are sent when it returns.
async fn sync_with(
    server: &MatrixMockServer,
    client: &Client,
    to_device: Vec<Value>,
    room_events: Vec<Value>,
) {
    let batch = SYNC_BATCH.fetch_add(1, Ordering::Relaxed);
    let body = json!({
        "next_batch": format!("s{batch}"),
        "to_device": { "events": to_device },
        "rooms": {
            "join": {
                ROOM: {
                    "timeline": { "events": room_events, "prev_batch": "t0", "limited": false },
                    "state": { "events": [] }
                }
            }
        }
    });
    let _scope = server
        .mock_sync()
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount_as_scoped()
        .await;
    client.sync_once(Default::default()).await.unwrap();
}

#[tokio::test]
async fn to_device_request_emits_requested_then_state() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;

    sync_with(
        &server,
        &alice,
        vec![to_device_request(BOB, "$txn", ms_ago(Duration::ZERO))],
        vec![],
    )
    .await;

    let flow = VerificationFlow {
        user: UserId::from(BOB),
        flow_id: "$txn".to_owned(),
    };
    assert_eq!(
        drain(&mut rx),
        vec![
            Event::Crypto(CryptoEvt::VerificationRequested {
                flow: flow.clone(),
                we_started: false,
                self_verification: false,
                other_device: Some(DeviceId::from(BOB_DEVICE)),
            }),
            Event::Crypto(CryptoEvt::VerificationState {
                flow,
                phase: VerificationPhase::Requested,
            }),
        ]
    );
}

/// A received to-device request accepted on `client`, with the mock server ready for its
/// answers. Returns the flow and its SDK request.
async fn ready_request(
    server: &MatrixMockServer,
    client: &Client,
    flow_id: &str,
) -> (VerificationFlow, VerificationRequest) {
    server
        .mock_send_to_device()
        .expect_any_access_token()
        .ok()
        .mount()
        .await;
    sync_with(
        server,
        client,
        vec![to_device_request(BOB, flow_id, ms_ago(Duration::ZERO))],
        vec![],
    )
    .await;
    let flow = VerificationFlow {
        user: UserId::from(BOB),
        flow_id: flow_id.to_owned(),
    };
    let user = matrix_sdk::ruma::UserId::parse(BOB).unwrap();
    let request = client
        .encryption()
        .get_verification_request(&user, flow_id)
        .await
        .unwrap();
    request.accept().await.unwrap();
    assert!(request.is_ready());
    (flow, request)
}

#[tokio::test]
async fn start_sas_on_a_ready_request_starts_it_and_a_repeat_does_not_cancel() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let (flow, request) = ready_request(&server, &alice, "$txn").await;

    sas::start(flow.clone(), &ctx).await;
    assert!(matches!(
        request.state(),
        VerificationRequestState::Transitioned { .. }
    ));
    let user = matrix_sdk::ruma::UserId::parse(BOB).unwrap();
    let sas = alice
        .encryption()
        .get_verification(&user, &flow.flow_id)
        .await
        .unwrap()
        .sas()
        .unwrap();
    assert!(!sas.is_cancelled());

    // A second StartSas (the UI queues one on Ready) must not start another SAS.
    sas::start(flow.clone(), &ctx).await;
    let sas = alice
        .encryption()
        .get_verification(&user, &flow.flow_id)
        .await
        .unwrap()
        .sas()
        .unwrap();
    assert!(!sas.is_cancelled());
}

#[tokio::test]
async fn start_sas_on_a_peer_started_request_keeps_the_sas_and_emits_sas_phase() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;
    let (flow, _request) = ready_request(&server, &alice, "$txn").await;

    sync_with(&server, &alice, vec![to_device_start(BOB, "$txn")], vec![]).await;

    // The request tracker hands the peer-started SAS to sas::track, which emits the Sas phase.
    let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(
            evt,
            Event::Crypto(CryptoEvt::VerificationState { flow: f, phase: VerificationPhase::Sas })
                if *f == flow
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Crypto(CryptoEvt::VerificationState {
            flow: flow.clone(),
            phase: VerificationPhase::Sas,
        }))
    );
    let user = matrix_sdk::ruma::UserId::parse(BOB).unwrap();
    let sas = alice
        .encryption()
        .get_verification(&user, &flow.flow_id)
        .await
        .unwrap()
        .sas()
        .unwrap();
    assert!(matches!(
        sas.state(),
        matrix_sdk::encryption::verification::SasState::Started { .. }
    ));

    // The queued StartSas must leave the peer-started SAS alone.
    sas::start(flow.clone(), &ctx).await;
    let sas = alice
        .encryption()
        .get_verification(&user, &flow.flow_id)
        .await
        .unwrap()
        .sas()
        .unwrap();
    assert!(matches!(
        sas.state(),
        matrix_sdk::encryption::verification::SasState::Started { .. }
    ));
    assert!(!sas.is_cancelled());
}

/// The paths of the `sendToDevice` requests the server received so far.
async fn wake_paths(server: &MatrixMockServer) -> Vec<String> {
    let received = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    received
        .iter()
        .map(|request| request.url.path().to_owned())
        .filter(|path| path.contains("/sendToDevice/"))
        .collect()
}

#[tokio::test]
async fn tracked_request_wakes_the_encryption_sync() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    server.mock_send_to_device().ok().mount().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;

    sync_with(
        &server,
        &alice,
        vec![],
        vec![room_request(BOB, "$fresh", ms_ago(Duration::ZERO))],
    )
    .await;

    // The wake-up is sent by a spawned task: poll for it (5 s at most).
    let mut paths = wake_paths(&server).await;
    for _ in 0..500 {
        if !paths.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        paths = wake_paths(&server).await;
    }
    assert!(
        paths.iter().any(|path| path.contains(".sync_wake/")),
        "no wake-up sent, got {paths:?}"
    );
}

#[tokio::test]
async fn old_in_room_request_emits_nothing() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;
    let thirty_minutes = Duration::from_secs(30 * 60);

    sync_with(
        &server,
        &alice,
        vec![],
        vec![room_request(BOB, "$old", ms_ago(thirty_minutes))],
    )
    .await;

    assert_eq!(drain(&mut rx), Vec::<Event>::new());
}

#[tokio::test]
async fn fresh_in_room_request_emits_requested() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;

    sync_with(
        &server,
        &alice,
        vec![],
        vec![room_request(BOB, "$fresh", ms_ago(Duration::ZERO))],
    )
    .await;

    let flow = VerificationFlow {
        user: UserId::from(BOB),
        flow_id: "$fresh".to_owned(),
    };
    assert_eq!(
        drain(&mut rx),
        vec![
            Event::Crypto(CryptoEvt::VerificationRequested {
                flow: flow.clone(),
                we_started: false,
                self_verification: false,
                other_device: None,
            }),
            Event::Crypto(CryptoEvt::VerificationState {
                flow,
                phase: VerificationPhase::Requested,
            }),
        ]
    );
}

#[tokio::test]
async fn stale_request_is_cancelled_before_a_new_one_with_the_same_user() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    server.mock_send_to_device().ok().mount().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;
    sync_with(
        &server,
        &alice,
        vec![to_device_request(BOB, "$stale", ms_ago(Duration::ZERO))],
        vec![],
    )
    .await;
    let user = matrix_sdk::ruma::UserId::parse(BOB).unwrap();
    let stale = alice
        .encryption()
        .get_verification_request(&user, "$stale")
        .await
        .unwrap();
    assert!(!stale.is_cancelled());

    cancel_stale(&alice, &flows.trackers, BOB).await;

    assert!(stale.is_cancelled());
    // Another user's flows are left alone.
    assert!(flows.trackers.of_user(ALICE).is_empty());
}

#[tokio::test]
async fn cancel_stale_forgets_ended_flows() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let flows = Flows::default();
    let gone = VerificationFlow {
        user: UserId::from(BOB),
        flow_id: "$gone".to_owned(),
    };
    flows.trackers.insert(&gone);

    cancel_stale(&alice, &flows.trackers, BOB).await;

    assert!(flows.trackers.of_user(BOB).is_empty());
}

#[tokio::test]
async fn incoming_request_never_opened_emits_cancelled_when_the_other_side_cancels() {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let (alice, _bob) = server.set_up_alice_and_bob_for_encryption().await;
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(alice.clone()));
    let flows = Flows::default();
    watch(&flows, &ctx).await;

    sync_with(
        &server,
        &alice,
        vec![to_device_request(BOB, "$txn", ms_ago(Duration::ZERO))],
        vec![],
    )
    .await;
    let flow = VerificationFlow {
        user: UserId::from(BOB),
        flow_id: "$txn".to_owned(),
    };
    assert_eq!(
        drain(&mut rx),
        vec![
            Event::Crypto(CryptoEvt::VerificationRequested {
                flow: flow.clone(),
                we_started: false,
                self_verification: false,
                other_device: Some(DeviceId::from(BOB_DEVICE)),
            }),
            Event::Crypto(CryptoEvt::VerificationState {
                flow: flow.clone(),
                phase: VerificationPhase::Requested,
            }),
        ]
    );

    sync_with(&server, &alice, vec![to_device_cancel(BOB, "$txn")], vec![]).await;

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(
            evt,
            Event::Crypto(CryptoEvt::VerificationState { flow: f, .. }) if *f == flow
        )
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Crypto(CryptoEvt::VerificationState {
            flow,
            phase: VerificationPhase::Cancelled {
                reason: "The user cancelled the verification.".to_owned(),
                code: "m.user".to_owned(),
                by_us: false,
            },
        }))
    );
}

#[test]
fn private_keys_are_missing_when_self_or_user_signing_is_absent() {
    let keys = |master, self_signing, user_signing| {
        Some(SdkCrossSigning {
            has_master: master,
            has_self_signing: self_signing,
            has_user_signing: user_signing,
        })
    };
    assert!(!private_keys_missing(None));
    assert!(!private_keys_missing(keys(true, true, true)));
    assert!(private_keys_missing(keys(true, false, true)));
    assert!(private_keys_missing(keys(true, true, false)));
    assert!(private_keys_missing(keys(false, false, false)));
}

#[tokio::test]
async fn needs_recovery_key_when_private_keys_missing_and_secret_storage_exists() {
    use std::collections::HashMap;

    use serde_json::json;

    let _dir = tempfile::tempdir().unwrap();
    let data = AccountData::seeded(HashMap::from([(
        "m.secret_storage.default_key".to_owned(),
        json!({"key": "keyid"}),
    )]));
    let (_server, client, _data) = logged_in(data).await;

    assert!(needs_recovery_key(&client).await);
}

#[tokio::test]
async fn needs_recovery_key_is_false_without_secret_storage() {
    let _dir = tempfile::tempdir().unwrap();
    let (_server, client, _data) = logged_in(AccountData::default()).await;

    assert!(!needs_recovery_key(&client).await);
}

#[tokio::test]
async fn after_verification_emits_recovery_key_needed_for_own_device() {
    use std::collections::HashMap;

    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let data = AccountData::seeded(HashMap::from([(
        "m.secret_storage.default_key".to_owned(),
        json!({"key": "keyid"}),
    )]));
    let (_server, client, _data) = logged_in(data).await;
    let own = client.user_id().expect("logged in").to_owned();
    let own_flow = VerificationFlow {
        user: UserId::from(own.as_str()),
        flow_id: "$flow".to_owned(),
    };
    let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client));

    after_verification(&ctx, &own_flow);

    let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
        matches!(evt, Event::Crypto(CryptoEvt::RecoveryKeyNeeded { .. }))
    })
    .await;
    assert_eq!(
        got,
        Some(Event::Crypto(CryptoEvt::RecoveryKeyNeeded {
            flow: own_flow
        }))
    );
}

#[tokio::test]
async fn after_verification_ignores_another_users_flow() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = ctx_with_client(dir.path(), None);

    after_verification(
        &ctx,
        &VerificationFlow {
            user: UserId::from("@bob:example.org"),
            flow_id: "$flow".to_owned(),
        },
    );

    assert!(drain(&mut rx).is_empty());
}
