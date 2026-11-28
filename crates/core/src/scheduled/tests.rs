//! Tests of the scheduled area against the mock server, with a fake clock: the message is sent when
//! it is due and not before, a failure stays listed, the list survives a restart, and the
//! homeserver path (MSC4140) is used when the homeserver advertises it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::timeline::{TextFormat, TextMessage};
use crate::api::{
    Area, ErrorKind, Event, ListKey, ListSubscription, RequestId, RoomId, ScheduleMode,
    ScheduledCmd, ScheduledEvt, ScheduledMessage, ScheduledState, list_channel,
};
use crate::calls::test_support::joined_room_of;
use crate::test_util::test_config;

/// The fake clock's start: a day in 2027, in milliseconds.
const BASE_MS: u64 = 1_800_000_000_000;
/// The room the mock server joins the client to.
const ROOM: &str = "!room:localhost";
/// The path of a room message send (also the delayed-event create).
const SEND_PATH: &str = r"/send/m\.room\.message/";
/// The delayed event the mock homeserver creates.
const DELAY_ID: &str = "syd_1";

/// A clock the test moves by hand.
struct FakeClock(AtomicU64);

impl FakeClock {
    /// A clock at `ms`.
    fn at(ms: u64) -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(ms)))
    }

    /// Moves the clock to `ms`.
    fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A logged-in account in the room, with a core context and a handler on a fake clock.
struct Fixture {
    /// The mock homeserver.
    server: MatrixMockServer,
    /// The core context, with the client set.
    ctx: CoreCtx,
    /// The handler under test.
    handler: ScheduledHandler,
    /// The clock the handler reads.
    clock: Arc<FakeClock>,
}

/// Builds the fixture on `dir`. With `homeserver_delays` the mock homeserver advertises MSC4140.
async fn fixture(dir: &Path, clock: Arc<FakeClock>, homeserver_delays: bool) -> Fixture {
    let server = MatrixMockServer::new().await;
    let user: OwnedUserId = "@alice:localhost".parse().expect("user ID");
    let device: OwnedDeviceId = "DEVICEID".into();
    let builder = server.client_builder();
    let builder = if homeserver_delays {
        builder.no_server_versions()
    } else {
        builder
    };
    let client = builder
        .logged_in_with_token("1234".to_owned(), user, device)
        .build()
        .await;
    if homeserver_delays {
        mount_features(&server, json!({ "org.matrix.msc4140": true })).await;
    }
    let (client, _room) = joined_room_of(&server, client, Vec::new()).await;
    let ctx = CoreCtx::new(test_config(dir), broadcast::Sender::new(64));
    ctx.set_client(Some(client));
    let handler = ScheduledHandler::with_clock(clock.clone());
    Fixture {
        server,
        ctx,
        handler,
        clock,
    }
}

/// Serves the versions endpoint with `features` as the unstable features.
async fn mount_features(server: &MatrixMockServer, features: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path("/_matrix/client/versions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "versions": ["v1.11"],
            "unstable_features": features,
        })))
        .mount(server.server())
        .await;
}

/// Accepts `times` room message sends.
async fn mount_send_ok(server: &MatrixMockServer, times: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent:localhost" })),
        )
        .expect(times)
        .mount(server.server())
        .await;
}

/// Refuses `times` room message sends with `M_FORBIDDEN` (not retried by the SDK).
async fn mount_send_forbidden(server: &MatrixMockServer, times: u64) {
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "not allowed",
        })))
        .expect(times)
        .mount(server.server())
        .await;
}

/// Runs one pass of the loop.
async fn tick(fixture: &Fixture) {
    fixture.handler.inner.tick(&fixture.ctx).await;
}

/// Schedules a plain message in the room for `send_at_ms`, and returns what it answered.
/// A plain text message of `body`.
fn plain(body: &str) -> TextMessage {
    TextMessage {
        body: body.to_owned(),
        format: TextFormat::Plain,
        kind: Default::default(),
        emoticons: Vec::new(),
    }
}

async fn schedule(fixture: &Fixture, body: &str, send_at_ms: u64) -> Event {
    schedule_with(fixture, plain(body), send_at_ms).await
}

/// Schedules `message` in the room for `send_at_ms`, and returns what it answered.
async fn schedule_with(fixture: &Fixture, message: TextMessage, send_at_ms: u64) -> Event {
    let mut events = fixture.ctx.subscribe_events();
    fixture
        .handler
        .handle(
            ScheduledCmd::Schedule {
                request: RequestId::next(),
                room: RoomId::from(ROOM),
                message,
                send_at_ms,
            },
            &fixture.ctx,
        )
        .await;
    drain(&mut events).pop().expect("the schedule is answered")
}

/// The item the answer to a schedule lists.
fn listed_item(answer: &Event) -> ScheduledMessage {
    match answer {
        Event::Scheduled(ScheduledEvt::Scheduled { item, .. }) => item.clone(),
        other => panic!("expected Scheduled, got {other:?}"),
    }
}

/// Every event waiting on `rx`.
fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        out.push(event);
    }
    out
}

/// The messages the handler lists now.
fn listed(fixture: &Fixture) -> Vec<ScheduledMessage> {
    fixture.handler.inner.view.borrow().as_ref().clone()
}

#[tokio::test]
async fn schedule_lists_a_local_message_without_homeserver_delays() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;

    let item = listed_item(&schedule(&fixture, "later", BASE_MS + 60_000).await);

    assert_eq!(item.mode, ScheduleMode::Local);
    assert_eq!(item.state, ScheduledState::Pending);
    assert_eq!(item.message.body, "later");
    assert_eq!(listed(&fixture), vec![item]);
}

#[tokio::test]
async fn due_local_message_is_sent_at_its_time_and_not_before() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    mount_send_ok(&fixture.server, 1).await;
    let item = listed_item(&schedule(&fixture, "due soon", BASE_MS + 60_000).await);
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;
    assert!(
        drain(&mut events).is_empty(),
        "nothing is sent before its time"
    );
    assert_eq!(listed(&fixture).len(), 1);

    fixture.clock.set(BASE_MS + 60_000);
    tick(&fixture).await;

    assert_eq!(
        drain(&mut events),
        vec![Event::Scheduled(ScheduledEvt::Sent {
            id: item.id,
            room: RoomId::from(ROOM),
        })]
    );
    assert!(
        listed(&fixture).is_empty(),
        "a sent message leaves the list"
    );
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn due_message_is_sent_with_the_content_of_a_send_text() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    mount_send_ok(&fixture.server, 1).await;
    let message = TextMessage {
        body: "hi :zorb: **there**".to_owned(),
        format: TextFormat::Markdown,
        kind: crate::api::timeline::TextKind::Emote,
        emoticons: vec![crate::api::timeline::Emoticon {
            shortcode: "zorb".to_owned(),
            mxc: crate::api::MxcUri::from("mxc://x/y"),
            body: None,
        }],
    };
    listed_item(&schedule_with(&fixture, message.clone(), BASE_MS + 60_000).await);

    fixture.clock.set(BASE_MS + 60_000);
    tick(&fixture).await;

    // What `TimelineCmd::SendText` sends for the same input: the same content builder.
    let expected = compose::text_content(
        &message.body,
        message.format,
        message.kind,
        &message.emoticons,
    );
    let requests = fixture
        .server
        .server()
        .received_requests()
        .await
        .expect("requests are recorded");
    let sent: Vec<serde_json::Value> = requests
        .iter()
        .filter(|request| request.url.path().contains("/send/"))
        .map(|request| request.body_json().expect("a JSON body"))
        .collect();
    assert_eq!(sent, vec![serde_json::to_value(expected).expect("JSON")]);
}

/// The account the fixture logs in.
const USER: &str = "@alice:localhost";

/// Matches a request that carries the MSC4140 delay: a delayed create.
struct DelayedCreate;

impl wiremock::Match for DelayedCreate {
    fn matches(&self, request: &wiremock::Request) -> bool {
        request
            .url
            .query_pairs()
            .any(|(key, _)| key == "org.matrix.msc4140.delay")
    }
}

/// The scheduled-messages file of the fixture's account.
fn book_file(fixture: &Fixture) -> std::path::PathBuf {
    store::path_in(&account_dir(&fixture.ctx.config().data_dir, USER))
}

/// A scheduled plain message `id`, due at `BASE_MS + 60_000`.
fn msg(id: &str) -> ScheduledMessage {
    ScheduledMessage {
        id: ScheduledId(id.to_owned()),
        room: RoomId::from(ROOM),
        message: plain(id),
        send_at_ms: BASE_MS + 60_000,
        mode: ScheduleMode::Local,
        state: ScheduledState::Pending,
    }
}

#[tokio::test]
async fn cancel_and_send_now_are_refused_while_a_due_send_is_in_flight() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    // The homeserver answers late, so the due pass is still sending when the other commands come.
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "event_id": "$sent:localhost" }))
                .set_delay(Duration::from_millis(300)),
        )
        .expect(1)
        .mount(fixture.server.server())
        .await;
    let item = listed_item(&schedule(&fixture, "in flight", BASE_MS + 60_000).await);
    fixture.clock.set(BASE_MS + 60_000);
    let pass = {
        let inner = Arc::clone(&fixture.handler.inner);
        let ctx = fixture.ctx.clone();
        tokio::spawn(async move { inner.tick(&ctx).await })
    };
    // Wait until the pass holds the message.
    while !fixture
        .handler
        .inner
        .book
        .lock()
        .await
        .as_ref()
        .is_some_and(|book| book.in_flight.contains(&item.id))
    {
        tokio::task::yield_now().await;
    }
    let mut events = fixture.ctx.subscribe_events();
    for command in [
        ScheduledCmd::Cancel {
            request: RequestId::next(),
            id: item.id.clone(),
        },
        ScheduledCmd::SendNow {
            request: RequestId::next(),
            id: item.id.clone(),
        },
    ] {
        fixture.handler.handle(command, &fixture.ctx).await;
    }

    let refused = drain(&mut events);
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(
        refused.iter().all(|event| matches!(
            event,
            Event::Error {
                area: Area::Scheduled,
                ..
            }
        )),
        "{refused:?}"
    );
    pass.await.expect("the pass ends");
    assert_eq!(
        drain(&mut events),
        vec![Event::Scheduled(ScheduledEvt::Sent {
            id: item.id,
            room: RoomId::from(ROOM),
        })]
    );
    assert!(listed(&fixture).is_empty());
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn sent_message_is_not_sent_again_when_the_save_fails() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    mount_send_ok(&fixture.server, 1).await;
    let item = listed_item(&schedule(&fixture, "once", BASE_MS + 60_000).await);
    // The save writes a temporary file first: a directory in its place makes every save fail.
    std::fs::create_dir(book_file(&fixture).with_extension("json.tmp"))
        .expect("a directory in the way");
    fixture.clock.set(BASE_MS + 60_000);
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;
    tick(&fixture).await;

    assert_eq!(
        drain(&mut events),
        vec![Event::Scheduled(ScheduledEvt::Sent {
            id: item.id,
            room: RoomId::from(ROOM),
        })]
    );
    assert!(
        listed(&fixture).is_empty(),
        "the sent message is not listed"
    );
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn corrupt_file_is_reported_once_and_kept() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    let file = book_file(&fixture);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("account dir");
    std::fs::write(&file, b"not json").expect("write");
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;
    tick(&fixture).await;

    let errors: Vec<Event> = drain(&mut events)
        .into_iter()
        .filter(|event| matches!(event, Event::Error { .. }))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(matches!(
        &errors[0],
        Event::Error {
            area: Area::Scheduled,
            request: None,
            kind: ErrorKind::Other(_),
        }
    ));
    assert_eq!(std::fs::read(&file).expect("read"), b"not json");
}

#[tokio::test]
async fn refused_delayed_event_falls_back_to_this_device() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), true).await;
    // The homeserver advertises delayed events, but refuses this one. Mounted first, it answers the
    // delayed create (a send with the delay parameter) before the plain send mock does.
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .and(DelayedCreate)
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "delayed events are off",
        })))
        .mount(fixture.server.server())
        .await;
    mount_send_ok(&fixture.server, 1).await;
    let item = listed_item(&schedule(&fixture, "fallback", BASE_MS + 60_000).await);
    assert_eq!(item.mode, ScheduleMode::Local);
    fixture.clock.set(BASE_MS + 60_000);
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;

    assert_eq!(
        drain(&mut events),
        vec![Event::Scheduled(ScheduledEvt::Sent {
            id: item.id,
            room: RoomId::from(ROOM),
        })]
    );
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn schedule_in_the_past_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;

    let answer = schedule(&fixture, "late", BASE_MS).await;

    assert!(
        matches!(
            answer,
            Event::Error {
                area: Area::Scheduled,
                request: Some(_),
                kind: ErrorKind::Other(_),
            }
        ),
        "{answer:?}"
    );
    assert!(listed(&fixture).is_empty());
}

#[test]
fn list_changes_are_item_diffs_that_rebuild_the_list() {
    let (a, b, c) = (msg("a"), msg("b"), msg("c"));
    let mut failed_b = b.clone();
    failed_b.state = ScheduledState::Failed(ErrorKind::Network);
    let cases = [
        (vec![], vec![a.clone(), b.clone()]),
        (vec![a.clone(), b.clone()], vec![b.clone()]),
        (
            vec![a.clone(), b.clone()],
            vec![a.clone(), failed_b, c.clone()],
        ),
        (
            vec![a.clone(), b.clone(), c.clone()],
            vec![c.clone(), a.clone()],
        ),
    ];
    for (old, new) in cases {
        let mut list = old.clone();
        for diff in diff_items(&old, &new) {
            diff.apply(&mut list).expect("the diff applies");
        }
        assert_eq!(list, new);
    }
    assert!(
        diff_items(std::slice::from_ref(&a), &[a.clone(), b])
            .iter()
            .all(|diff| !matches!(diff, ListDiff::Reset(_))),
        "an append is an item change, not a reset"
    );
}

#[tokio::test]
async fn failed_send_stays_listed_as_failed_and_is_not_retried() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    mount_send_forbidden(&fixture.server, 1).await;
    let item = listed_item(&schedule(&fixture, "refused", BASE_MS + 1_000).await);
    fixture.clock.set(BASE_MS + 1_000);
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;
    tick(&fixture).await;

    let failures: Vec<Event> = drain(&mut events)
        .into_iter()
        .filter(|event| matches!(event, Event::Scheduled(ScheduledEvt::Failed { .. })))
        .collect();
    assert_eq!(failures.len(), 1, "reported once, not retried");
    assert!(matches!(
        &failures[0],
        Event::Scheduled(ScheduledEvt::Failed { kind: ErrorKind::Forbidden, id, .. }) if *id == item.id
    ));
    let kept = listed(&fixture);
    assert_eq!(kept.len(), 1, "the failed message stays listed");
    assert_eq!(kept[0].state, ScheduledState::Failed(ErrorKind::Forbidden));
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn scheduled_list_survives_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let first = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    let item = listed_item(&schedule(&first, "kept", BASE_MS + 60_000).await);

    // A new handler on the same data dir and account: the list is read back from the file.
    let restarted = ScheduledHandler::with_clock(FakeClock::at(BASE_MS));
    let ctx = first.ctx.clone();
    let (guard, _client) = restarted.inner.lock_book(&ctx).await.expect("book loads");
    let entries: Vec<ScheduledMessage> = guard
        .as_ref()
        .map(|book| {
            book.entries
                .iter()
                .map(|entry| entry.item.clone())
                .collect()
        })
        .unwrap_or_default();

    assert_eq!(entries, vec![item]);
}

#[tokio::test]
async fn cancel_removes_the_message_and_a_second_cancel_is_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    let item = listed_item(&schedule(&fixture, "never", BASE_MS + 60_000).await);
    let mut events = fixture.ctx.subscribe_events();

    fixture
        .handler
        .handle(
            ScheduledCmd::Cancel {
                request: RequestId::next(),
                id: item.id.clone(),
            },
            &fixture.ctx,
        )
        .await;
    fixture
        .handler
        .handle(
            ScheduledCmd::Cancel {
                request: RequestId::next(),
                id: item.id.clone(),
            },
            &fixture.ctx,
        )
        .await;

    let answers = drain(&mut events);
    assert!(matches!(
        answers[0],
        Event::Scheduled(ScheduledEvt::Cancelled { .. })
    ));
    assert!(matches!(
        &answers[1],
        Event::Error {
            area: Area::Scheduled,
            kind: ErrorKind::NotFound,
            ..
        }
    ));
    assert!(listed(&fixture).is_empty());
}

#[tokio::test]
async fn send_now_sends_a_local_message_at_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    mount_send_ok(&fixture.server, 1).await;
    let item = listed_item(&schedule(&fixture, "now", BASE_MS + 3_600_000).await);
    let mut events = fixture.ctx.subscribe_events();

    fixture
        .handler
        .handle(
            ScheduledCmd::SendNow {
                request: RequestId::next(),
                id: item.id.clone(),
            },
            &fixture.ctx,
        )
        .await;

    assert!(matches!(
        drain(&mut events).as_slice(),
        [Event::Scheduled(ScheduledEvt::SentNow { id, .. })] if *id == item.id
    ));
    assert!(listed(&fixture).is_empty());
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn schedule_uses_a_delayed_event_when_the_homeserver_advertises_msc4140() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), true).await;
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "delay_id": DELAY_ID })))
        .expect(1)
        .mount(fixture.server.server())
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{DELAY_ID}/cancel"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(fixture.server.server())
        .await;

    let item = listed_item(&schedule(&fixture, "held", BASE_MS + 3_600_000).await);
    assert_eq!(item.mode, ScheduleMode::Server);

    fixture
        .handler
        .handle(
            ScheduledCmd::Cancel {
                request: RequestId::next(),
                id: item.id.clone(),
            },
            &fixture.ctx,
        )
        .await;

    assert!(listed(&fixture).is_empty());
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn read_back_reports_a_message_the_homeserver_sent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = FakeClock::at(BASE_MS);
    let fixture = fixture(dir.path(), clock, true).await;
    Mock::given(method("PUT"))
        .and(path_regex(SEND_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "delay_id": DELAY_ID })))
        .mount(fixture.server.server())
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{DELAY_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "delay_id": DELAY_ID,
            "room_id": ROOM,
            "type": "m.room.message",
            "content": { "msgtype": "m.text", "body": "held" },
            "delay": 3_600_000,
            "running_since": BASE_MS,
            "event_id": "$sent:localhost",
        })))
        .expect(1)
        .mount(fixture.server.server())
        .await;
    let item = listed_item(&schedule(&fixture, "held", BASE_MS + 3_600_000).await);
    let mut events = fixture.ctx.subscribe_events();

    tick(&fixture).await;

    assert_eq!(
        drain(&mut events),
        vec![Event::Scheduled(ScheduledEvt::Sent {
            id: item.id,
            room: RoomId::from(ROOM),
        })]
    );
    assert!(listed(&fixture).is_empty());
    fixture.server.server().verify().await;
}

#[tokio::test]
async fn schedule_without_a_login_is_an_auth_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    fixture.ctx.set_client(None);

    let answer = schedule(&fixture, "nobody", BASE_MS + 60_000).await;

    assert!(matches!(
        answer,
        Event::Error {
            area: Area::Scheduled,
            kind: ErrorKind::Auth,
            ..
        }
    ));
}

#[tokio::test]
async fn schedule_in_an_unknown_room_is_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    let mut events = fixture.ctx.subscribe_events();

    fixture
        .handler
        .handle(
            ScheduledCmd::Schedule {
                request: RequestId::next(),
                room: RoomId::from("!nowhere:localhost"),
                message: plain("lost"),
                send_at_ms: BASE_MS + 60_000,
            },
            &fixture.ctx,
        )
        .await;

    assert!(matches!(
        drain(&mut events).as_slice(),
        [Event::Error {
            area: Area::Scheduled,
            kind: ErrorKind::NotFound,
            ..
        }]
    ));
    assert!(listed(&fixture).is_empty());
}

#[tokio::test]
async fn list_subscription_sends_the_scheduled_messages() {
    let dir = tempfile::tempdir().expect("temp dir");
    let fixture = fixture(dir.path(), FakeClock::at(BASE_MS), false).await;
    let (sink, mut stream) = list_channel::<ScheduledMessage>(16);
    fixture
        .handler
        .subscribe_list(
            ListSubscription::new(ListKey::Scheduled, sink),
            &fixture.ctx,
        )
        .await;
    schedule(&fixture, "listed", BASE_MS + 60_000).await;

    let mut items: Vec<ScheduledMessage> = Vec::new();
    while items.len() != 1 {
        let diff = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("a diff arrives")
            .expect("the stream is open");
        diff.apply(&mut items).expect("the diff applies");
    }

    assert_eq!(items[0].message.body, "listed");
}
