use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
#[cfg(not(feature = "calls"))]
use tokio::sync::broadcast;
use wiremock::matchers::{
    body_json, body_partial_json, method, path, path_regex, query_param, query_param_is_missing,
};
use wiremock::{Mock, Request, ResponseTemplate};

use super::*;
#[cfg(not(feature = "calls"))]
use crate::api::{CallsCmd, ErrorKind, Event, RequestId};
#[cfg(not(feature = "calls"))]
use crate::calls::CallsHandler;
use crate::calls::membership::{join_content, state_key};
use crate::calls::test_support::{ROOM, SERVICE, joined_room_with_state, member_event};
#[cfg(not(feature = "calls"))]
use crate::ctx::AreaHandler;
#[cfg(not(feature = "calls"))]
use crate::test_util::{await_event, test_config};

const ALICE: &str = "@alice:localhost";
const PHONE: &str = "PHONE";
const MEMBER_ID: &str = "$member:localhost";

/// The membership content of alice from her phone, as a join sends it.
fn alice_join() -> Value {
    join_content(ALICE, PHONE, SERVICE, None, ROOM, &CallIntent::Audio)
}

/// The state key of alice on her phone.
fn alice_key() -> String {
    state_key(ALICE, PHONE).unwrap()
}

/// The keep-alive periods of the tests that check the cadence: real time, restarts every 20 ms.
const FAST: Pace = Pace {
    restart: Duration::from_millis(20),
    resend: RESEND_EVERY,
};

/// Publishes alice's join in `room`, with a connect that succeeds.
async fn join_presence(room: &Room) -> Result<Presence, CallsError> {
    join_presence_at(room, Pace::LIVE).await
}

/// Publishes alice's join in `room` with the keep-alive periods `pace`.
async fn join_presence_at(room: &Room, pace: Pace) -> Result<Presence, CallsError> {
    publish_presence(
        room,
        &alice_key(),
        (ALICE, PHONE),
        alice_join(),
        &CallIntent::Audio,
        pace,
        async { Ok::<(), CallsError>(()) },
    )
    .await
    .map(|(presence, ())| presence)
}

/// Mounts the delayed leave: the membership PUT with the delay query parameter. Answers
/// `response`, and expects `times` calls.
async fn mount_delayed(server: &MatrixMockServer, response: ResponseTemplate, times: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param("org.matrix.msc4140.delay", "20000"))
        .and(body_json(json!({})))
        .respond_with(response)
        .expect(times)
        .mount(server.server())
        .await;
}

/// Mounts the membership PUT of a join: answers `response`, and expects `times` calls.
async fn mount_join_with(server: &MatrixMockServer, response: ResponseTemplate, times: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param_is_missing("org.matrix.msc4140.delay"))
        .and(body_partial_json(json!({"application": "m.call"})))
        .respond_with(response)
        .expect(times)
        .mount(server.server())
        .await;
}

/// Mounts the membership PUT of a join that succeeds, and expects `times` calls.
async fn mount_join(server: &MatrixMockServer, times: u64) {
    mount_join_with(
        server,
        ResponseTemplate::new(200).set_body_json(json!({"event_id": MEMBER_ID})),
        times,
    )
    .await;
}

/// Mounts the notification PUT, and expects `times` calls.
async fn mount_notification(server: &MatrixMockServer, times: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/send/org\.matrix\.msc4075\.rtc\.notification/",
        ))
        .and(body_partial_json(json!({
            "notification_type": "notification",
            "lifetime": 90000,
            "msc4354_sticky_key": format!("m.call#{ROOM}"),
            "m.relates_to": {"event_id": MEMBER_ID},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$notif"})))
        .expect(times)
        .mount(server.server())
        .await;
}

/// Mounts the action endpoint of delayed event `delay_id` for `action`, and expects `times`.
async fn mount_action(
    server: &MatrixMockServer,
    delay_id: &str,
    action: &str,
    response: ResponseTemplate,
    times: u64,
) {
    Mock::given(method("POST"))
        .and(path(format!(
            "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}"
        )))
        .respond_with(response)
        .expect(times)
        .mount(server.server())
        .await;
}

fn delayed_ok() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"delay_id": "d1"}))
}

fn delayed_unsupported() -> ResponseTemplate {
    ResponseTemplate::new(404).set_body_json(json!({
        "errcode": "M_UNRECOGNIZED",
        "error": "unrecognised request",
    }))
}

fn server_error() -> ResponseTemplate {
    ResponseTemplate::new(500).set_body_json(json!({
        "errcode": "M_UNKNOWN",
        "error": "failed",
    }))
}

fn ok_empty() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({}))
}

/// A membership of bob from his laptop that is live now (created now, so it has not expired).
fn bob_live_content() -> Value {
    let mut content = join_content(
        "@bob:localhost",
        "LAPTOP",
        SERVICE,
        None,
        ROOM,
        &CallIntent::Video,
    );
    content["created_ts"] = json!(now_ms());
    content
}

/// Waits, in real time and for at most five seconds, until the mock server has received `count`
/// requests that `pred` accepts. Returns how many it has received by then.
async fn wait_for_requests(
    server: &MatrixMockServer,
    count: usize,
    pred: impl Fn(&Request) -> bool,
) -> usize {
    let mut seen = 0;
    for _ in 0..1000 {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        seen = requests.iter().filter(|request| pred(request)).count();
        if seen >= count {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    seen
}

/// Mounts an action endpoint of delayed event `delay_id` that answers `response` to any number
/// of calls.
async fn mount_action_any(
    server: &MatrixMockServer,
    delay_id: &str,
    action: &str,
    response: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path(format!(
            "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}"
        )))
        .respond_with(response)
        .mount(server.server())
        .await;
}

/// Whether a request is a restart of delayed event `delay_id`.
fn restart_of(delay_id: &'static str) -> impl Fn(&Request) -> bool {
    move |request| {
        request
            .url
            .path()
            .ends_with(&format!("/{delay_id}/restart"))
    }
}

/// Whether a request is the membership PUT of a join.
/// Whether a request writes the membership now (a delayed leave has the delay query parameter).
fn membership_put(request: &Request) -> bool {
    request.method.as_str() == "PUT"
        && request
            .url
            .path()
            .contains("/state/org.matrix.msc3401.call.member/")
        && !request
            .url
            .query_pairs()
            .any(|(key, _)| key == "org.matrix.msc4140.delay")
}

#[tokio::test]
async fn join_sends_delayed_leave_membership_and_notification_when_first() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 1).await;

    let presence = join_presence(&room).await.unwrap();

    assert_eq!(current_delay(&presence.delay).as_deref(), Some("d1"));
    server.server().verify().await;
}

#[tokio::test]
async fn join_skips_notification_when_others_present() {
    let server = MatrixMockServer::new().await;
    let bob = member_event(
        "$bob",
        "@bob:localhost",
        "_@bob:localhost_LAPTOP_m.call",
        bob_live_content(),
    );
    let (_client, room) = joined_room_with_state(&server, vec![bob]).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 0).await;

    join_presence(&room).await.unwrap();

    server.server().verify().await;
}

#[tokio::test]
async fn join_continues_when_delayed_events_unsupported() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_unsupported(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 1).await;

    let presence = join_presence(&room).await.unwrap();

    assert_eq!(current_delay(&presence.delay), None);
    server.server().verify().await;
}

#[tokio::test]
async fn join_rolls_back_when_membership_fails() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join_with(&server, server_error(), 1).await;
    mount_action(&server, "d1", "send", ok_empty(), 1).await;
    mount_notification(&server, 0).await;

    let result = join_presence(&room).await;

    assert!(result.is_err());
    server.server().verify().await;
}

#[tokio::test]
async fn join_rolls_back_when_connect_fails() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join(&server, 1).await;
    mount_action(&server, "d1", "send", ok_empty(), 1).await;
    mount_notification(&server, 0).await;

    let result = publish_presence(
        &room,
        &alice_key(),
        (ALICE, PHONE),
        alice_join(),
        &CallIntent::Audio,
        Pace::LIVE,
        async { Err::<(), _>(CallsError::Live("refused".to_owned())) },
    )
    .await;

    assert!(matches!(result, Err(CallsError::Live(_))));
    server.server().verify().await;
}

#[tokio::test]
async fn leave_sends_the_delayed_leave_now() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 1).await;
    // The leave is sent by the homeserver, so no leave is written by the client.
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param_is_missing("org.matrix.msc4140.delay"))
        .and(body_json(json!({})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$leave"})))
        .expect(0)
        .mount(server.server())
        .await;
    mount_action(&server, "d1", "send", ok_empty(), 1).await;
    let presence = join_presence(&room).await.unwrap();

    end_presence(&room, &presence).await.unwrap();

    server.server().verify().await;
}

#[tokio::test]
async fn leave_without_delay_sends_empty_membership() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_unsupported(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 1).await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param_is_missing("org.matrix.msc4140.delay"))
        .and(body_json(json!({})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$leave"})))
        .expect(1)
        .mount(server.server())
        .await;
    let presence = join_presence(&room).await.unwrap();

    end_presence(&room, &presence).await.unwrap();

    server.server().verify().await;
}

#[tokio::test]
async fn keep_alive_restarts_the_delayed_leave_on_every_tick() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    mount_delayed(&server, delayed_ok(), 1).await;
    mount_join(&server, 1).await;
    mount_notification(&server, 1).await;
    mount_action_any(&server, "d1", "restart", ok_empty()).await;
    let presence = join_presence_at(&room, FAST).await.unwrap();

    // The period is shortened by `FAST`: the cadence is what is checked, not the five seconds.
    let restarts = wait_for_requests(&server, 3, restart_of("d1")).await;

    drop(presence);
    assert!(restarts >= 3, "{restarts} restarts seen");
}

#[tokio::test]
async fn keep_alive_recreates_the_delayed_leave_and_resends_membership_after_two_failed_restarts() {
    let server = MatrixMockServer::new().await;
    let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
    // The first delayed leave, then the one that replaces it after the restarts fail.
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param("org.matrix.msc4140.delay", "20000"))
        .respond_with(delayed_ok())
        .up_to_n_times(1)
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .and(query_param("org.matrix.msc4140.delay", "20000"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"delay_id": "d2"})))
        .expect(1)
        .mount(server.server())
        .await;
    mount_action(&server, "d1", "restart", server_error(), 2).await;
    mount_action_any(&server, "d2", "restart", ok_empty()).await;
    mount_join(&server, 2).await;
    mount_notification(&server, 1).await;
    let presence = join_presence_at(&room, FAST).await.unwrap();

    // Two failed restarts of d1 start the recovery: a new delayed leave, then the membership.
    assert_eq!(wait_for_requests(&server, 2, restart_of("d1")).await, 2);
    assert_eq!(
        wait_for_requests(&server, 2, membership_put).await,
        2,
        "the membership is sent again"
    );
    assert_eq!(current_delay(&presence.delay).as_deref(), Some("d2"));
    // The next restart uses the new delay ID.
    assert!(wait_for_requests(&server, 1, restart_of("d2")).await >= 1);

    drop(presence);
    // d1 is restarted exactly twice: after the recovery only d2 is restarted.
    server.server().verify().await;
}

#[cfg(not(feature = "calls"))]
#[tokio::test]
async fn join_fails_without_calls_feature_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(8));
    let server = MatrixMockServer::new().await;
    let (client, _room) = joined_room_with_state(&server, Vec::new()).await;
    ctx.set_client(Some(client));
    mount_delayed(&server, delayed_ok(), 0).await;
    mount_join(&server, 0).await;
    let mut events = ctx.subscribe_events();

    CallsHandler::default()
        .handle(
            CallsCmd::Join {
                request: RequestId::next(),
                room: RoomId::from(ROOM),
                intent: CallIntent::Audio,
                mic_muted: false,
                camera_on: false,
            },
            &ctx,
        )
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { .. })
    })
    .await
    .expect("an error answers the join");
    assert!(
        matches!(
            event,
            Event::Error {
                kind: ErrorKind::Other(_),
                ..
            }
        ),
        "{event:?}"
    );
    server.server().verify().await;
}
