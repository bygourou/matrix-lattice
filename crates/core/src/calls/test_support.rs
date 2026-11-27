//! Fixtures shared by the calls tests: a joined room with given state, and membership events.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::api::calls::{ScreenSourceInfo, ScreenSourceKind};
use crate::ports::{
    CameraCapture, CameraSource, PortError, RgbaFrame, ScreenCapture, ScreenSource,
};

/// A camera for the tests: every start sends 2x2 frames every 10 ms until its capture is dropped,
/// and records the device it was started with. [`FakeCamera::failing`] refuses every start.
/// [`FakeCamera::end_captures`] ends the running captures on their own (their frames channel closes).
#[derive(Default)]
pub(crate) struct FakeCamera {
    /// The index of the first start that fails (starts count from 0), and every later one.
    fail_from: Option<usize>,
    /// Set to end every running capture: its task stops and its frames channel closes.
    ends: Arc<AtomicBool>,
    devices: StdMutex<Vec<Option<String>>>,
    /// The captures running now: a capture leaves the count when it is dropped.
    live: Arc<AtomicUsize>,
    /// The number of running captures seen by each start, oldest first.
    live_at_start: StdMutex<Vec<usize>>,
    /// How long each start blocks its thread, as a real camera does while it opens.
    start_delay: Duration,
}

impl FakeCamera {
    /// A camera whose every start fails.
    pub(crate) fn failing() -> Self {
        Self::failing_after(0)
    }

    /// A camera whose every start blocks its thread for `delay` before it succeeds.
    pub(crate) fn slow(delay: Duration) -> Self {
        Self {
            start_delay: delay,
            ..Self::default()
        }
    }

    /// A camera whose starts succeed until the `starts`-th one (counted from 0), which fails, and
    /// so does every later start.
    pub(crate) fn failing_after(starts: usize) -> Self {
        Self {
            fail_from: Some(starts),
            ..Self::default()
        }
    }

    /// The devices the camera was started with, oldest first (`None` is the default camera).
    pub(crate) fn devices(&self) -> Vec<Option<String>> {
        self.devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// For each start, oldest first, how many captures ran when it started.
    pub(crate) fn live_at_start(&self) -> Vec<usize> {
        self.live_at_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Ends the running captures on their own, as a port does when its camera is unplugged.
    pub(crate) fn end_captures(&self) {
        self.ends.store(true, Ordering::SeqCst);
    }
}

impl CameraSource for FakeCamera {
    fn start(
        &self,
        device: Option<&str>,
        frames: mpsc::Sender<RgbaFrame>,
    ) -> Result<CameraCapture, PortError> {
        let index = {
            let mut devices = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
            devices.push(device.map(str::to_owned));
            devices.len() - 1
        };
        if !self.start_delay.is_zero() {
            std::thread::sleep(self.start_delay);
        }
        if self.fail_from.is_some_and(|from| index >= from) {
            return Err(PortError::Failed("the fake camera is unplugged".to_owned()));
        }
        self.live_at_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.live.load(Ordering::SeqCst));
        self.live.fetch_add(1, Ordering::SeqCst);
        let ends = Arc::clone(&self.ends);
        let task = tokio::spawn(async move {
            loop {
                if ends.load(Ordering::SeqCst) {
                    break;
                }
                let frame = RgbaFrame {
                    width: 2,
                    height: 2,
                    data: vec![200; 16],
                };
                if frames.send(frame).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        Ok(CameraCapture(Box::new(FakeCapture {
            task,
            live: Arc::clone(&self.live),
        })))
    }
}

/// A screen source for the tests: every start sends 2x2 frames every 10 ms until its capture is
/// dropped, and records the source it was started with. [`FakeScreen::failing`] refuses every start.
/// [`FakeScreen::end_captures`] ends the running captures on their own (their frames channel closes).
#[derive(Default)]
pub(crate) struct FakeScreen {
    fail: bool,
    /// Set to end every running capture: its task stops and its frames channel closes.
    ends: Arc<AtomicBool>,
    started: StdMutex<Vec<String>>,
    /// The captures running now: a capture leaves the count when it is dropped.
    live: Arc<AtomicUsize>,
    /// The number of running captures seen by each start, oldest first.
    live_at_start: StdMutex<Vec<usize>>,
}

impl FakeScreen {
    /// A screen source whose every start fails.
    pub(crate) fn failing() -> Self {
        Self {
            fail: true,
            ..Self::default()
        }
    }

    /// The sources the screen was started with, oldest first.
    pub(crate) fn started(&self) -> Vec<String> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// For each start, oldest first, how many captures ran when it started.
    pub(crate) fn live_at_start(&self) -> Vec<usize> {
        self.live_at_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How many captures run now.
    pub(crate) fn live(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }

    /// Ends the running captures on their own, as a port does when its capture fails.
    pub(crate) fn end_captures(&self) {
        self.ends.store(true, Ordering::SeqCst);
    }
}

impl ScreenSource for FakeScreen {
    fn sources(&self) -> Vec<ScreenSourceInfo> {
        vec![
            ScreenSourceInfo {
                id: "screen:1".to_owned(),
                name: "Display 1".to_owned(),
                kind: ScreenSourceKind::Monitor,
            },
            ScreenSourceInfo {
                id: "window:7".to_owned(),
                name: "Notes".to_owned(),
                kind: ScreenSourceKind::Window,
            },
        ]
    }

    fn start(
        &self,
        source: &str,
        frames: mpsc::Sender<RgbaFrame>,
    ) -> Result<ScreenCapture, PortError> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(source.to_owned());
        if self.fail {
            return Err(PortError::Failed("the fake screen is gone".to_owned()));
        }
        self.live_at_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.live.load(Ordering::SeqCst));
        self.live.fetch_add(1, Ordering::SeqCst);
        let ends = Arc::clone(&self.ends);
        let task = tokio::spawn(async move {
            loop {
                if ends.load(Ordering::SeqCst) {
                    break;
                }
                let frame = RgbaFrame {
                    width: 2,
                    height: 2,
                    data: vec![90; 16],
                };
                if frames.send(frame).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        Ok(CameraCapture(Box::new(FakeCapture {
            task,
            live: Arc::clone(&self.live),
        })))
    }
}

/// A running fake capture: its task stops, and the count goes down, when it is dropped.
struct FakeCapture {
    task: JoinHandle<()>,
    live: Arc<AtomicUsize>,
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        self.task.abort();
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The room of the fixtures.
pub(crate) const ROOM: &str = "!room:localhost";
/// The LiveKit service of the fixtures.
pub(crate) const SERVICE: &str = "https://livekit.example";

/// Serves one sync answer `body` to the next `sync_once` of `client`, and runs that sync. A second
/// call mounts a new answer, which the next sync takes once the first one is used up.
pub(crate) async fn serve_sync(server: &MatrixMockServer, client: &Client, body: Value) {
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .up_to_n_times(1)
        .mount(server.server())
        .await;
    client.sync_once(SyncSettings::default()).await.unwrap();
}

/// A client of `server` in a room that is joined, with the sync answer `events` in its state.
pub(crate) async fn joined_room_with_state(
    server: &MatrixMockServer,
    events: Vec<Value>,
) -> (Client, Room) {
    let client = server.client_builder().build().await;
    joined_room_of(server, client, events).await
}

/// Like [`joined_room_with_state`], for a client given by the caller (a logged-in one, say).
pub(crate) async fn joined_room_of(
    server: &MatrixMockServer,
    client: Client,
    events: Vec<Value>,
) -> (Client, Room) {
    // The room is not encrypted: the SDK asks for the encryption state, and the answer is not found.
    Mock::given(method("GET"))
        .and(path(format!(
            "/_matrix/client/v3/rooms/{ROOM}/state/m.room.encryption/"
        )))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "the room has no encryption state",
        })))
        .mount(server.server())
        .await;
    let body = json!({
        "next_batch": "s1",
        "rooms": {
            "join": {
                ROOM: {
                    "state": {"events": events},
                    "timeline": {"events": [], "limited": false, "prev_batch": "p0"},
                }
            }
        }
    });
    serve_sync(server, &client, body).await;
    let room = client.get_room(&RoomId::parse(ROOM).unwrap()).unwrap();
    (client, room)
}

/// A sync-shaped state event `event_id` of `sender` under `state_key`, sent at 1000 ms.
pub(crate) fn member_event(event_id: &str, sender: &str, state_key: &str, content: Value) -> Value {
    json!({
        "type": crate::calls::membership::MEMBER_EVENT_TYPE,
        "state_key": state_key,
        "sender": sender,
        "event_id": event_id,
        "origin_server_ts": 1000,
        "content": content,
    })
}

/// The state key of Bob's membership from his laptop.
const BOB_LAPTOP_KEY: &str = "_@bob:localhost_LAPTOP_m.call";

/// Bob's state event `event_id` joining the room call from his laptop, created at `created` (in
/// milliseconds since the Unix epoch). The call is live until four hours after `created`.
pub(crate) fn bob_joins_call(event_id: &str, created: u64) -> Value {
    let mut content = crate::calls::membership::join_content(
        "@bob:localhost",
        "LAPTOP",
        SERVICE,
        None,
        ROOM,
        &crate::api::calls::CallIntent::Video,
    );
    content["created_ts"] = json!(created);
    member_event(event_id, "@bob:localhost", BOB_LAPTOP_KEY, content)
}

/// Bob's state event `event_id` leaving the room call from his laptop.
pub(crate) fn bob_leaves_call(event_id: &str) -> Value {
    member_event(event_id, "@bob:localhost", BOB_LAPTOP_KEY, json!({}))
}
