//! Tests for the classic backend.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use wiremock::matchers::{method, path};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

use super::*;

/// The query pairs of every recorded `/sync` request, in arrival order.
type RecordedQueries = Arc<Mutex<Vec<Vec<(String, String)>>>>;

/// Records the query of every `/sync` request and answers with an empty sync
/// (`next_batch` grows per hit), or a 500 while `fail` is set.
#[derive(Clone)]
struct ClassicAnswer {
    queries: RecordedQueries,
    fail: Arc<AtomicBool>,
    next_batch: Arc<AtomicU64>,
    delay: Duration,
}

impl ClassicAnswer {
    fn new() -> Self {
        Self {
            queries: Arc::new(Mutex::new(Vec::new())),
            fail: Arc::new(AtomicBool::new(false)),
            next_batch: Arc::new(AtomicU64::new(0)),
            delay: Duration::ZERO,
        }
    }

    fn queries(&self) -> Vec<Vec<(String, String)>> {
        self.queries.lock().unwrap().clone()
    }
}

impl Respond for ClassicAnswer {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.queries.lock().unwrap().push(
            request
                .url
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect(),
        );
        if self.fail.load(Ordering::SeqCst) {
            return ResponseTemplate::new(500).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN",
                "error": "boom",
            }));
        }
        let next = self.next_batch.fetch_add(1, Ordering::SeqCst) + 1;
        let mut template = ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "next_batch": format!("tok-{next}"),
        }));
        if !self.delay.is_zero() {
            template = template.set_delay(self.delay);
        }
        template
    }
}

/// A mock server with `/versions` (without sliding sync) and the classic
/// `/sync` recorder mounted, plus a backend on a logged-in client for it.
async fn classic_backend(
    start_without_token: bool,
) -> (MatrixMockServer, ClassicBackend, ClassicAnswer) {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    let answer = ClassicAnswer::new();
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(answer.clone())
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;
    (
        server,
        ClassicBackend::new(client, start_without_token),
        answer,
    )
}

fn query_value<'a>(query: &'a [(String, String)], name: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The next phase matching `pred`, within `timeout`.
async fn await_phase<S>(
    phases: &mut S,
    pred: impl Fn(&Phase) -> bool,
    timeout: Duration,
) -> Option<Phase>
where
    S: StreamExt<Item = Phase> + Unpin,
{
    let wait = async {
        loop {
            match phases.next().await {
                Some(phase) if pred(&phase) => return Some(phase),
                Some(_) => {}
                None => return None,
            }
        }
    };
    tokio::time::timeout(timeout, wait).await.ok().flatten()
}

/// The next response beat, within `timeout`.
async fn await_beat<S>(responses: &mut S, timeout: Duration) -> bool
where
    S: StreamExt<Item = ()> + Unpin,
{
    tokio::time::timeout(timeout, responses.next())
        .await
        .is_ok_and(|item| item.is_some())
}

#[tokio::test]
async fn running_phase_and_response_beat_on_ok() {
    let (_server, backend, _answer) = classic_backend(false).await;
    let mut phases = backend.phases();
    let mut responses = backend.responses();

    backend.start().await;

    let phase = await_phase(
        &mut phases,
        |phase| matches!(phase, Phase::Running),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(phase, Some(Phase::Running));
    assert!(
        await_beat(&mut responses, Duration::from_secs(5)).await,
        "no response beat"
    );

    backend.stop().await;
}

#[tokio::test]
async fn first_request_without_token_has_long_timeout_and_second_carries_since() {
    let (_server, backend, answer) = classic_backend(true).await;
    let mut responses = backend.responses();

    backend.start().await;
    assert!(
        await_beat(&mut responses, Duration::from_secs(5)).await,
        "no first response beat"
    );
    assert!(
        await_beat(&mut responses, Duration::from_secs(5)).await,
        "no second response beat"
    );
    backend.stop().await;

    let queries = answer.queries();
    assert!(queries.len() >= 2, "hits: {queries:?}");
    let (first, second) = (&queries[0], &queries[1]);

    assert_eq!(
        query_value(first, "since"),
        None,
        "first hit must carry no since: {first:?}"
    );
    assert_eq!(query_value(first, "timeout"), Some("300000"));
    assert_eq!(query_value(second, "since"), Some("tok-1"));
    assert_eq!(query_value(second, "timeout"), Some("30000"));

    let filter_raw = query_value(first, "filter").expect("first hit filter");
    let filter: serde_json::Value = serde_json::from_str(filter_raw).expect("filter is JSON");
    assert_eq!(filter["room"]["state"]["lazy_load_members"], true);
    assert_eq!(filter["room"]["timeline"]["limit"], 20);
    assert_eq!(
        filter["room"]["timeline"]["unread_thread_notifications"],
        true
    );
    assert_eq!(filter["presence"]["types"], serde_json::json!([]));
}

#[tokio::test]
async fn error_ends_the_loop_and_restart_after_recovery_runs() {
    let (_server, backend, answer) = classic_backend(false).await;
    let mut phases = backend.phases();
    let mut responses = backend.responses();
    answer.fail.store(true, Ordering::SeqCst);

    backend.start().await;

    // Generous timeout: the SDK HTTP layer may retry a 500 internally first.
    let phase = await_phase(
        &mut phases,
        |phase| matches!(phase, Phase::Error(_)),
        Duration::from_secs(30),
    )
    .await;
    assert!(
        matches!(phase, Some(Phase::Error(_))),
        "expected an error phase, got {phase:?}"
    );
    let hits_at_error = answer.queries().len();
    assert!(hits_at_error > 0, "the failing request was never recorded");

    answer.fail.store(false, Ordering::SeqCst);
    backend.start().await;

    let phase = await_phase(
        &mut phases,
        |phase| matches!(phase, Phase::Running),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(phase, Some(Phase::Running));
    assert!(
        await_beat(&mut responses, Duration::from_secs(5)).await,
        "no response beat after restart"
    );
    assert!(
        answer.queries().len() > hits_at_error,
        "no /sync hit after restart"
    );

    backend.stop().await;
}

#[tokio::test]
async fn stop_reports_idle() {
    let (_server, backend, _answer) = classic_backend(false).await;
    let mut phases = backend.phases();
    let mut responses = backend.responses();

    backend.start().await;
    let phase = await_phase(
        &mut phases,
        |phase| matches!(phase, Phase::Running),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(phase, Some(Phase::Running));
    assert!(
        await_beat(&mut responses, Duration::from_secs(5)).await,
        "no response beat"
    );

    backend.stop().await;

    let phase = await_phase(
        &mut phases,
        |phase| matches!(phase, Phase::Idle),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(phase, Some(Phase::Idle));
}
