use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use matrix_sdk::config::SyncSettings;
use matrix_sdk::ruma::{device_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::api::{Event, RoomsEvt};
use crate::ctx::CoreCtx;
use crate::rooms::notify::watch_clients;

const ROOM: &str = "!room:localhost";
const ME: &str = "@me:localhost";
const ALICE: &str = "@alice:localhost";

/// A message of `sender`, `age` milliseconds old. Its text is its id.
fn message(id: &str, sender: &str, age: u64) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": format!("${id}:localhost"),
        "sender": sender,
        "origin_server_ts": now_ms() - age,
        "content": {"msgtype": "m.text", "body": id}
    })
}

/// The same, mentioning the account.
fn mention(id: &str, age: u64) -> Value {
    let mut event = message(id, ALICE, age);
    event["content"]["m.mentions"] = json!({"user_ids": [ME]});
    event
}

/// What a sync brings in a room: `events`, after skipped ones when `limited`.
fn slice(events: &[Value], limited: bool) -> Value {
    json!({
        "timeline": {"events": events, "limited": limited, "prev_batch": "before"},
        "state": {"events": [{
            "type": "m.room.member",
            "event_id": "$member:localhost",
            "sender": ME,
            "origin_server_ts": 1,
            "state_key": ME,
            "content": {"membership": "join", "displayname": "Me"}
        }]}
    })
}

/// Our receipt on the event `id`, in the main timeline.
fn receipt(id: &str) -> Value {
    json!({"events": [{
        "type": "m.receipt",
        "content": {
            format!("${id}:localhost"): {"m.read": {ME: {"ts": now_ms(), "thread_id": "main"}}}
        }
    }]})
}

/// A signed-in client with the watcher on it.
struct Bench {
    server: MatrixMockServer,
    client: Client,
    events: broadcast::Receiver<Event>,
    syncs: AtomicUsize,
    task: JoinHandle<()>,
    ctx: CoreCtx,
    _dir: tempfile::TempDir,
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Bench {
    async fn new() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder_for_crypto_end_to_end(user_id!("@me:localhost"), device_id!("DEVICE"))
            .build()
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (sender, events) = broadcast::channel(1024);
        let ctx = CoreCtx::new(crate::test_util::test_config(dir.path()), sender);
        ctx.set_client(Some(client.clone()));
        let (task_ctx, changes) = (ctx.clone(), ctx.client_changes());
        let task = tokio::spawn(async move { watch_clients(&task_ctx, changes).await });
        let bench = Self {
            server,
            client,
            events,
            syncs: AtomicUsize::new(0),
            task,
            ctx,
            _dir: dir,
        };
        // The watcher is ready when it listens to the syncs.
        settle().await;
        bench
    }

    /// One sync with `rooms` (id, what it brings) and the account data `account`.
    async fn sync_with(&self, rooms: Vec<(String, Value)>, account: Vec<Value>) {
        let count = self.syncs.fetch_add(1, Ordering::SeqCst);
        let joined: serde_json::Map<String, Value> = rooms.into_iter().collect();
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": format!("s{count}"),
                "account_data": {"events": account},
                "rooms": {"join": joined}
            })))
            .up_to_n_times(1)
            .mount(self.server.server())
            .await;
        self.client
            .sync_once(SyncSettings::default())
            .await
            .unwrap();
    }

    async fn sync(&self, slice: Value) {
        self.sync_with(vec![(ROOM.to_owned(), slice)], Vec::new())
            .await;
    }

    /// The server answers the requests for skipped messages with `events`, newest first, after
    /// `delay`.
    async fn history(&self, events: Vec<Value>, delay: Duration) {
        let answer = ResponseTemplate::new(200)
            .set_body_json(json!({"start": "before", "end": "far", "chunk": events}))
            .set_delay(delay);
        self.serve_history(answer, None).await;
    }

    async fn serve_history(&self, answer: ResponseTemplate, times: Option<u64>) {
        let mock = Mock::given(method("GET"))
            .and(path_regex("/_matrix/client/v3/rooms/.*/messages"))
            .respond_with(answer);
        let mock = match times {
            Some(times) => mock.up_to_n_times(times),
            None => mock,
        };
        mock.mount(self.server.server()).await;
    }

    /// The `from` token of each request made for skipped messages.
    async fn requests(&self) -> Vec<String> {
        self.server
            .server()
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path().ends_with("/messages"))
            .map(|request| {
                request
                    .url
                    .query_pairs()
                    .find(|(name, _)| name == "from")
                    .map(|(_, token)| token.into_owned())
                    .unwrap_or_default()
            })
            .collect()
    }

    /// Waits until `count` requests were made.
    async fn wait_requests(&self, count: usize) {
        let limit = Instant::now() + Duration::from_secs(5);
        while self.requests().await.len() < count {
            assert!(Instant::now() < limit, "{count} requests were expected");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// The texts notified, until nothing more comes.
    async fn told(&mut self) -> Vec<String> {
        settle().await;
        std::iter::from_fn(|| self.events.try_recv().ok())
            .filter_map(|event| match event {
                Event::Rooms(RoomsEvt::Notification(item)) => Some(item.body),
                _ => None,
            })
            .collect()
    }
}

/// Lets the watcher work: most tests check that something does not come.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

const NOW: Duration = Duration::ZERO;

#[tokio::test]
async fn a_mention_the_sync_skipped_is_notified_once_and_in_order() {
    let mut bench = Bench::new().await;
    let known = message("known", ALICE, 0);
    bench.sync(slice(std::slice::from_ref(&known), false)).await;
    assert_eq!(bench.told().await, ["known"]);

    let (mention, two, three) = (
        mention("mention", 0),
        message("two", ALICE, 0),
        message("three", ALICE, 0),
    );
    // The page goes further back than what is known.
    let page = vec![
        two.clone(),
        mention.clone(),
        known.clone(),
        message("before", ALICE, 0),
    ];
    bench.history(page, Duration::from_millis(50)).await;
    bench.sync(slice(std::slice::from_ref(&three), true)).await;
    assert_eq!(bench.told().await, ["three", "mention", "two"]);
    assert_eq!(bench.requests().await, ["before"]);

    // The room is opened: the server sends its last events again.
    bench.sync(slice(&[known, mention, two, three], true)).await;
    assert!(bench.told().await.is_empty());
    assert_eq!(bench.requests().await.len(), 1);
}

#[tokio::test]
async fn a_muted_room_makes_no_request() {
    let mut bench = Bench::new().await;
    bench.history(vec![mention("mention", 0)], NOW).await;
    let mute = json!({"type": "m.push_rules", "content": {"global": {"override": [{
        "rule_id": ROOM,
        "default": false,
        "enabled": true,
        "conditions": [{"kind": "event_match", "key": "room_id", "pattern": ROOM}],
        "actions": []
    }]}}});
    let last = slice(&[message("last", ALICE, 0)], true);
    bench
        .sync_with(vec![(ROOM.to_owned(), last)], vec![mute])
        .await;
    assert!(bench.told().await.is_empty());
    assert!(bench.requests().await.is_empty());
}

/// The skipped messages are more than a minute old: the network was away.
#[tokio::test]
async fn an_old_gap_tells_its_mentions_only() {
    let bench = Bench::new().await;
    let (items, mut received) = tokio::sync::mpsc::unbounded_channel();
    // Its own sink: the notifications started ten minutes ago.
    let sink = Sink {
        generation: Arc::default(),
        current: 0,
        since: now_ms() - 600_000,
        notified: Arc::default(),
        items,
    };
    bench
        .history(
            vec![
                message("recent", ALICE, 1_000),
                message("ordinary", ALICE, 120_000),
                mention("mention", 120_000),
                mention("history", 900_000),
            ],
            NOW,
        )
        .await;
    let updates = bench.client.subscribe_to_all_room_updates();
    let follower = tokio::spawn(follow(bench.client.clone(), sink, updates));
    bench.sync(slice(&[message("last", ALICE, 0)], true)).await;
    settle().await;
    follower.abort();
    let told: Vec<String> = std::iter::from_fn(|| received.try_recv().ok())
        .map(|item| item.body)
        .collect();
    assert_eq!(told, ["mention", "recent"]);
}

#[tokio::test]
async fn a_room_already_read_makes_no_request() {
    let mut bench = Bench::new().await;
    bench.history(vec![mention("mention", 0)], NOW).await;
    let mut last = slice(&[message("last", ALICE, 0)], true);
    last["ephemeral"] = receipt("last");
    bench.sync(last).await;
    let _ = bench.told().await;
    assert!(bench.requests().await.is_empty());
}

#[tokio::test]
async fn what_our_receipt_covers_in_a_gap_is_not_notified() {
    let mut bench = Bench::new().await;
    let mut reply = mention("reply", 0);
    reply["content"]["m.relates_to"] =
        json!({"rel_type": "m.thread", "event_id": "$root:localhost"});
    let page = vec![
        mention("unread", 0),
        message("read", ALICE, 0),
        mention("older", 0),
        // A receipt of the main timeline says nothing of the threads.
        reply,
    ];
    bench.history(page, Duration::from_millis(50)).await;
    let mut last = slice(&[message("last", ALICE, 0)], true);
    last["ephemeral"] = receipt("read");
    bench.sync(last).await;
    assert_eq!(bench.told().await, ["last", "reply", "unread"]);
}

#[tokio::test]
async fn a_burst_that_ends_with_our_message_makes_no_request() {
    let mut bench = Bench::new().await;
    bench.history(vec![mention("mention", 0)], NOW).await;
    bench.sync(slice(&[message("mine", ME, 0)], true)).await;
    assert!(bench.told().await.is_empty());
    assert!(bench.requests().await.is_empty());
}

#[tokio::test]
async fn two_gaps_of_a_room_while_a_request_runs_make_one_more() {
    let bench = Bench::new().await;
    bench.history(Vec::new(), Duration::from_millis(300)).await;
    for (id, token) in [("a", "ta"), ("b", "tb"), ("c", "tc")] {
        let mut gap = slice(&[message(id, ALICE, 0)], true);
        gap["timeline"]["prev_batch"] = json!(token);
        bench.sync(gap).await;
        bench.wait_requests(1).await;
    }
    bench.wait_requests(2).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(bench.requests().await, ["ta", "tc"]);
}

/// The rooms `0..count`, each with the message `last(n)`, all marked as limited.
fn many(count: usize, last: impl Fn(usize) -> Value) -> Vec<(String, Value)> {
    (0..count)
        .map(|n| (format!("!r{n}:localhost"), slice(&[last(n)], true)))
        .collect()
}

#[tokio::test]
async fn a_new_sync_session_asks_only_for_the_rooms_with_something_new() {
    let bench = Bench::new().await;
    bench.history(Vec::new(), NOW).await;
    // The first sync: 200 rooms, all older than the start.
    let old = |n: usize| message(&format!("old{n}"), ALICE, 3_600_000);
    bench.sync_with(many(200, old), Vec::new()).await;
    settle().await;
    assert_eq!(bench.requests().await.len(), 0);

    // The session expired: the 200 rooms come again, 3 have a new message, 1 a message of ours.
    let again = |n: usize| match n {
        0..3 => message(&format!("new{n}"), ALICE, 0),
        3 => message("mine", ME, 0),
        _ => old(n),
    };
    bench.sync_with(many(200, again), Vec::new()).await;
    bench.wait_requests(3).await;
    settle().await;
    assert_eq!(bench.requests().await.len(), 3);

    // Once more, with nothing new.
    bench.sync_with(many(200, again), Vec::new()).await;
    settle().await;
    assert_eq!(bench.requests().await.len(), 3);
}

#[tokio::test]
async fn two_requests_at_most_run_at_once_and_none_after_a_sign_out() {
    let bench = Bench::new().await;
    bench.history(Vec::new(), Duration::from_millis(500)).await;
    let new = |n: usize| message(&format!("new{n}"), ALICE, 0);
    bench.sync_with(many(6, new), Vec::new()).await;
    bench.wait_requests(2).await;
    settle().await;
    assert_eq!(bench.requests().await.len(), 2);

    bench.ctx.set_client(None);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(bench.requests().await.len(), 2);
}

#[tokio::test]
async fn a_refused_request_is_made_again_once_when_the_server_says() {
    let mut bench = Bench::new().await;
    let refusal = ResponseTemplate::new(429).set_body_json(json!({
        "errcode": "M_LIMIT_EXCEEDED", "error": "slow down", "retry_after_ms": 600
    }));
    bench.serve_history(refusal, Some(1)).await;
    bench.history(vec![mention("mention", 0)], NOW).await;
    let started = Instant::now();
    bench.sync(slice(&[message("last", ALICE, 0)], true)).await;
    bench.wait_requests(2).await;
    assert!(started.elapsed() >= Duration::from_millis(600));
    assert_eq!(bench.told().await, ["last", "mention"]);
}

#[tokio::test]
async fn a_failure_loses_only_its_gap() {
    let mut bench = Bench::new().await;
    let refusal =
        ResponseTemplate::new(403).set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"}));
    bench.serve_history(refusal, Some(1)).await;
    bench
        .history(vec![mention("mention", 0)], Duration::from_millis(50))
        .await;
    bench.sync(slice(&[message("one", ALICE, 0)], true)).await;
    assert_eq!(bench.told().await, ["one"]);
    bench.sync(slice(&[message("two", ALICE, 0)], true)).await;
    assert_eq!(bench.told().await, ["two", "mention"]);
}
