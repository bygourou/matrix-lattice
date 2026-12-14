use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::sync_service::State;
use tokio::sync::{broadcast, watch};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

use super::super::super::RoomsState;
use super::super::backend::{SyncBackend, SyncMode};
use super::*;
use crate::api::RoomId;
use crate::ctx::CoreCtx;
use crate::test_util;

#[test]
fn a_service_that_terminates_is_a_failure_and_only_a_stop_is_idle() {
    assert_eq!(phase(State::Idle), Phase::Idle);
    assert!(matches!(phase(State::Terminated), Phase::Error(_)));
}

/// Records every sliding-sync request body and answers with an empty sync. `hit` flips
/// when a request carries the focused room.
struct SlidingAnswer {
    bodies: Arc<Mutex<Vec<String>>>,
    hit: watch::Sender<bool>,
    room: String,
}

impl Respond for SlidingAnswer {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body = String::from_utf8_lossy(&request.body).into_owned();
        if body.contains(&self.room) {
            self.hit.send_replace(true);
        }
        self.bodies.lock().unwrap().push(body);
        ResponseTemplate::new(200).set_body_json(serde_json::json!({ "pos": "0" }))
    }
}

/// The timeline-room watcher reaches the sliding-sync room subscriptions: with the
/// backend installed and a timeline room open, the started backend's requests carry
/// that room as a subscription (and drop the ID that does not parse).
#[tokio::test]
async fn focus_rooms_reach_the_sliding_sync_room_subscriptions() {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    let room = "!focus:example.com";
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let (hit, mut hit_rx) = watch::channel(false);
    let answer = SlidingAnswer {
        bodies: Arc::clone(&bodies),
        hit,
        room: room.to_owned(),
    };
    Mock::given(method("POST"))
        .and(path_regex("simplified_msc3575/sync"))
        .respond_with(answer)
        .mount(server.server())
        .await;
    let client = server.client_builder().build().await;
    let backend = Arc::new(SyncBackend::Sliding(
        SlidingBackend::new(client).await.unwrap(),
    ));
    assert_eq!(backend.mode(), SyncMode::Sliding);

    let dir = tempfile::tempdir().unwrap();
    let (events, _rx) = broadcast::channel(16);
    let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
    let state = Arc::new(RoomsState::default());
    state.sync.send_replace(Some(Arc::clone(&backend)));
    let follow_state = Arc::clone(&state);
    let follow_ctx = ctx.clone();
    let follow = tokio::spawn(async move {
        follow_timeline_rooms(&follow_state, &follow_ctx).await;
    });

    ctx.set_timeline_rooms(BTreeSet::from([
        RoomId::from(room),
        RoomId::from("not-a-room"),
    ]));
    backend.start().await;

    let reached = tokio::time::timeout(Duration::from_secs(5), hit_rx.wait_for(|seen| *seen)).await;
    backend.stop().await;
    follow.abort();

    assert!(reached.is_ok(), "no sliding sync request carried the room");
    let bodies = bodies.lock().unwrap();
    assert!(
        bodies
            .iter()
            .any(|body| body.contains("room_subscriptions") && body.contains(room)),
        "requests: {bodies:?}"
    );
    assert!(
        bodies.iter().all(|body| !body.contains("not-a-room")),
        "requests: {bodies:?}"
    );
}
