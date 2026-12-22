//! Recently viewed rooms (Element's Spotlight breadcrumbs): the global account data
//! `im.vector.setting.breadcrumbs` holds `{"recent_rooms": [room ids, newest first]}`.
//!
//! Reads fetch the server copy and fall back to the local store when the network fails. A room
//! opened through [`Breadcrumbs::record`] is put first, deduplicated and capped at 20 IDs; the
//! account data is written after a debounce, at most once per quiet interval, and skipped when
//! the server already holds the same list. A failed write keeps the change pending and retries
//! until it succeeds or a newer record restarts the debounce.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::events::{AnyGlobalAccountDataEventContent, GlobalAccountDataEventType};
use matrix_sdk::ruma::serde::Raw;
use serde_json::{Map, Value};
use tokio::sync::Mutex as AsyncMutex;

use crate::api::{RequestId, RoomId, SettingsEvt};
use crate::ctx::CoreCtx;

use super::SettingsError;

/// The global account data type that holds the breadcrumbs.
const EVENT_TYPE: &str = "im.vector.setting.breadcrumbs";
/// The key of the room ID list in that content.
const RECENT_ROOMS: &str = "recent_rooms";
/// Room IDs kept in the account data, newest first (Element keeps 20; the UI shows 9).
pub(super) const MAX_BREADCRUMBS: usize = 20;
/// Quiet time before a recorded room is written.
const DEBOUNCE: Duration = Duration::from_secs(2);
/// Delay before a failed write is retried.
const RETRY: Duration = Duration::from_secs(5);
/// Key of the debounce task in the core task registry.
const TASK_KEY: &str = "settings.breadcrumbs";

/// The breadcrumbs state of one core, shared by the command handlers and the write task.
#[derive(Debug, Default)]
pub(super) struct Breadcrumbs {
    inner: AsyncMutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// The account the state belongs to.
    user: Option<crate::api::UserId>,
    /// Whether the list was read for `user`.
    loaded: bool,
    /// The recent room IDs, newest first.
    rooms: Vec<RoomId>,
    /// The list last read from or written to the server.
    saved: Vec<RoomId>,
    /// Whether `rooms` still has a change to write.
    dirty: bool,
}

impl Breadcrumbs {
    /// Answers [`crate::api::SettingsCmd::GetBreadcrumbs`] with the server's latest list.
    pub(super) async fn get(
        &self,
        request: RequestId,
        ctx: &CoreCtx,
    ) -> Result<SettingsEvt, SettingsError> {
        let client = ctx.client().ok_or(SettingsError::NoSession)?;
        let mut state = self.inner.lock().await;
        let content = read_content(&client).await?;
        let server_rooms = recent_rooms(&content);
        let user = client_user(&client);
        // A local change not written yet outranks the server list (it is written next).
        if state.loaded && state.user == user && state.dirty {
            state.saved = server_rooms;
            if state.rooms == state.saved {
                state.dirty = false;
            }
            return Ok(SettingsEvt::Breadcrumbs {
                request,
                rooms: state.rooms.clone(),
            });
        }
        state.user = user;
        state.loaded = true;
        state.rooms = server_rooms.clone();
        state.saved = server_rooms.clone();
        state.dirty = false;
        Ok(SettingsEvt::Breadcrumbs {
            request,
            rooms: server_rooms,
        })
    }

    /// Records a room as the most recently viewed and schedules its debounced write.
    pub(super) async fn record(
        self: &Arc<Self>,
        room: RoomId,
        ctx: &CoreCtx,
    ) -> Result<(), SettingsError> {
        let Some(client) = ctx.client() else {
            return Err(SettingsError::NoSession);
        };
        let schedule = {
            let mut state = self.inner.lock().await;
            let user = client_user(&client);
            if !state.loaded || state.user != user {
                let content = read_content(&client).await?;
                state.user = user;
                state.loaded = true;
                state.rooms = recent_rooms(&content);
                state.saved = state.rooms.clone();
                state.dirty = false;
            }
            let before = state.rooms.clone();
            let mut next = state.rooms.clone();
            next.retain(|id| id != &room);
            next.insert(0, room);
            next.truncate(MAX_BREADCRUMBS);
            if next == before {
                return Ok(());
            }
            state.rooms = next;
            if state.rooms == state.saved {
                state.dirty = false;
                false
            } else {
                state.dirty = true;
                true
            }
        };
        if schedule {
            let breadcrumbs = Arc::clone(self);
            let task_ctx = ctx.clone();
            let task = tokio::spawn(async move { breadcrumbs.write_loop(&task_ctx).await });
            ctx.replace_task(TASK_KEY, task.abort_handle());
        }
        Ok(())
    }

    /// Waits out the debounce, then writes the list and retries failed writes.
    async fn write_loop(self: Arc<Self>, ctx: &CoreCtx) {
        let mut delay = DEBOUNCE;
        loop {
            tokio::time::sleep(delay).await;
            match self.flush(ctx).await {
                Ok(()) => return,
                Err(err) => {
                    tracing::warn!(error = %err, "writing the breadcrumbs failed, retrying");
                    delay = RETRY;
                }
            }
        }
    }

    /// Writes the pending list to the account data, keeping unknown content keys and skipping
    /// the write when the server already has the same list.
    async fn flush(&self, ctx: &CoreCtx) -> Result<(), SettingsError> {
        let Some(client) = ctx.client() else {
            let mut state = self.inner.lock().await;
            state.dirty = false;
            return Ok(());
        };
        let mut state = self.inner.lock().await;
        if !state.dirty {
            return Ok(());
        }
        if state.user != client_user(&client) {
            state.dirty = false;
            state.loaded = false;
            return Ok(());
        }
        let target = state.rooms.clone();
        let mut content = fetch_content(&client).await?;
        let server_rooms = recent_rooms(&content);
        if server_rooms == target {
            state.saved = server_rooms;
            state.dirty = false;
            return Ok(());
        }
        content.insert(RECENT_ROOMS.to_owned(), rooms_value(&target));
        put_content(&client, content).await?;
        state.saved = target;
        state.dirty = false;
        Ok(())
    }
}

/// Reads the breadcrumbs from the server, or from the local store when the fetch fails.
async fn read_content(client: &Client) -> Result<Map<String, Value>, SettingsError> {
    match fetch_content(client).await {
        Ok(content) => Ok(content),
        Err(err) => match local_content(client).await {
            Ok(Some(content)) => {
                tracing::warn!(error = %err, "breadcrumbs fetch failed, using the local copy");
                Ok(content)
            }
            _ => Err(err),
        },
    }
}

/// The content of the account data on the server; absent data is an empty object.
async fn fetch_content(client: &Client) -> Result<Map<String, Value>, SettingsError> {
    match client.account().fetch_account_data(event_type()).await? {
        Some(raw) => parse_content(&raw),
        None => Ok(Map::new()),
    }
}

/// The content of the account data in the local store, `None` when absent.
async fn local_content(client: &Client) -> Result<Option<Map<String, Value>>, SettingsError> {
    match client.account().account_data_raw(event_type()).await? {
        Some(raw) => parse_content(&raw).map(Some),
        None => Ok(None),
    }
}

/// Writes the content to the account data on the server.
async fn put_content(client: &Client, content: Map<String, Value>) -> Result<(), SettingsError> {
    let json = serde_json::value::to_raw_value(&Value::Object(content))
        .map_err(|err| SettingsError::Malformed(err.to_string()))?;
    client
        .account()
        .set_account_data_raw(event_type(), Raw::from_json(json))
        .await?;
    Ok(())
}

/// Parses the content object of the account data.
fn parse_content(
    raw: &Raw<AnyGlobalAccountDataEventContent>,
) -> Result<Map<String, Value>, SettingsError> {
    let value: Value = raw
        .deserialize_as_unchecked()
        .map_err(|err| SettingsError::Malformed(err.to_string()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(SettingsError::Malformed(
            "breadcrumbs content is not an object".to_owned(),
        )),
    }
}

fn event_type() -> GlobalAccountDataEventType {
    GlobalAccountDataEventType::from(EVENT_TYPE.to_owned())
}

/// The logged-in account as the API's user ID.
fn client_user(client: &Client) -> Option<crate::api::UserId> {
    client
        .user_id()
        .map(|id| crate::api::UserId::from(id.as_str()))
}

/// The `recent_rooms` of the content, newest first, deduplicated and capped.
fn recent_rooms(content: &Map<String, Value>) -> Vec<RoomId> {
    let mut rooms = Vec::new();
    let Some(items) = content.get(RECENT_ROOMS).and_then(Value::as_array) else {
        return rooms;
    };
    for item in items {
        let Some(id) = item.as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        let id = RoomId::from(id);
        if !rooms.contains(&id) {
            rooms.push(id);
            if rooms.len() == MAX_BREADCRUMBS {
                break;
            }
        }
    }
    rooms
}

/// The JSON array of room IDs, newest first.
fn rooms_value(rooms: &[RoomId]) -> Value {
    Value::Array(
        rooms
            .iter()
            .map(|room| Value::String(room.as_str().to_owned()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use crate::api::{Area, RequestId, SettingsCmd};
    use crate::ctx::AreaHandler;
    use crate::settings::SettingsHandler;
    use crate::test_util;

    use super::*;

    /// The breadcrumbs endpoint on the mock homeserver: GET serves `stored`, PUT replaces it
    /// and records the body in `puts`.
    #[derive(Clone, Default)]
    struct Endpoint {
        stored: Arc<Mutex<Option<Value>>>,
        puts: Arc<Mutex<Vec<Value>>>,
        put_calls: Arc<AtomicUsize>,
        failed_gets: Arc<AtomicUsize>,
        reject_put: Arc<AtomicBool>,
    }

    impl Endpoint {
        fn seeded(content: Value) -> Self {
            Self {
                stored: Arc::new(Mutex::new(Some(content))),
                ..Self::default()
            }
        }

        fn stored(&self) -> Option<Value> {
            self.stored.lock().unwrap().clone()
        }

        fn puts(&self) -> Vec<Value> {
            self.puts.lock().unwrap().clone()
        }

        fn put_calls(&self) -> usize {
            self.put_calls.load(Ordering::SeqCst)
        }
    }

    /// Answers one request of the breadcrumbs endpoint.
    struct Answer {
        endpoint: Endpoint,
        put: bool,
    }

    impl Respond for Answer {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            if !self.put {
                let failed = self.endpoint.failed_gets.load(Ordering::SeqCst);
                if failed > 0 {
                    self.endpoint.failed_gets.fetch_sub(1, Ordering::SeqCst);
                    return ResponseTemplate::new(500);
                }
                return match self.endpoint.stored() {
                    Some(content) => ResponseTemplate::new(200).set_body_json(content),
                    None => ResponseTemplate::new(404).set_body_json(json!({
                        "errcode": "M_NOT_FOUND",
                        "error": "Account data not found"
                    })),
                };
            }
            self.endpoint.put_calls.fetch_add(1, Ordering::SeqCst);
            if self.endpoint.reject_put.load(Ordering::SeqCst) {
                return ResponseTemplate::new(500).set_body_json(json!({
                    "errcode": "M_UNKNOWN",
                    "error": "rejected"
                }));
            }
            let content: Value = serde_json::from_slice(&request.body).unwrap();
            *self.endpoint.stored.lock().unwrap() = Some(content.clone());
            self.endpoint.puts.lock().unwrap().push(content);
            ResponseTemplate::new(200).set_body_json(json!({}))
        }
    }

    /// A logged-in client on a mock homeserver whose breadcrumbs endpoint is `endpoint`.
    async fn setup(endpoint: &Endpoint) -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        for put in [true, false] {
            Mock::given(method(if put { "PUT" } else { "GET" }))
                .and(path_regex(
                    r"^/_matrix/client/v3/user/[^/]+/account_data/im\.vector\.setting\.breadcrumbs$",
                ))
                .respond_with(Answer {
                    endpoint: endpoint.clone(),
                    put,
                })
                .mount(server.server())
                .await;
        }
        let client = server.client_builder().build().await;
        (server, client)
    }

    /// A core context on `client` and its event receiver.
    fn core(
        dir: &tempfile::TempDir,
        client: Client,
    ) -> (CoreCtx, broadcast::Receiver<crate::api::Event>) {
        let (events, rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// Runs `GetBreadcrumbs` through the handler and returns its request and answer event.
    async fn get(
        handler: &SettingsHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<crate::api::Event>,
    ) -> (RequestId, crate::api::Event) {
        let request = RequestId::next();
        handler
            .handle(SettingsCmd::GetBreadcrumbs { request }, ctx)
            .await;
        let event = rx.try_recv().expect("the read is answered");
        (request, event)
    }

    /// Lets the spawned tasks run, under either the paused or the running clock.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    /// Waits for `check` to hold under the running clock, for at most 5 s.
    async fn wait_until(mut check: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if check() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("condition was not reached");
    }

    #[tokio::test]
    async fn get_reads_recent_rooms_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({
            "recent_rooms": ["!b:x", "!a:x", "!b:x"],
            "other": 1
        }));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();

        let (request, event) = get(&handler, &ctx, &mut rx).await;

        assert_eq!(
            event,
            crate::api::Event::Settings(SettingsEvt::Breadcrumbs {
                request,
                rooms: vec![RoomId::from("!b:x"), RoomId::from("!a:x")],
            })
        );
    }

    #[tokio::test]
    async fn get_answers_empty_when_absent() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::default();
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();

        let (_request, event) = get(&handler, &ctx, &mut rx).await;

        assert!(matches!(
            event,
            crate::api::Event::Settings(SettingsEvt::Breadcrumbs { rooms, .. }) if rooms.is_empty()
        ));
    }

    #[tokio::test]
    async fn get_failure_answers_error_for_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::default();
        endpoint.failed_gets.store(1, Ordering::SeqCst);
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();
        let request = RequestId::next();

        handler
            .handle(SettingsCmd::GetBreadcrumbs { request }, &ctx)
            .await;

        let event = rx.try_recv().expect("the failure is answered");
        assert!(matches!(
            event,
            crate::api::Event::Error {
                area: Area::Settings,
                request: Some(got),
                ..
            } if got == request
        ));
    }

    #[tokio::test]
    async fn record_debounces_and_keeps_the_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({
            "recent_rooms": ["!old:x"],
            "other": 1
        }));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();
        let _ = get(&handler, &ctx, &mut rx).await;
        tokio::time::pause();

        for room in ["!a:x", "!b:x"] {
            handler
                .handle(
                    SettingsCmd::RecordRecentlyViewed {
                        room: RoomId::from(room),
                    },
                    &ctx,
                )
                .await;
        }
        settle().await;
        assert_eq!(endpoint.put_calls(), 0, "the write is debounced");

        tokio::time::advance(DEBOUNCE).await;
        tokio::time::resume();
        wait_until(|| !endpoint.puts().is_empty()).await;

        assert_eq!(
            endpoint.puts(),
            vec![json!({
                "recent_rooms": ["!b:x", "!a:x", "!old:x"],
                "other": 1
            })]
        );
    }

    #[tokio::test]
    async fn record_skips_writes_when_the_list_does_not_change() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"recent_rooms": ["!a:x", "!b:x"]}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();
        let _ = get(&handler, &ctx, &mut rx).await;
        tokio::time::pause();

        // Already first: no change. Opening another room and then the first again brings the
        // list back to what the server holds: still no write.
        for room in ["!a:x", "!b:x", "!a:x"] {
            handler
                .handle(
                    SettingsCmd::RecordRecentlyViewed {
                        room: RoomId::from(room),
                    },
                    &ctx,
                )
                .await;
        }
        settle().await;
        tokio::time::advance(DEBOUNCE).await;
        tokio::time::resume();
        tokio::time::sleep(Duration::from_millis(20)).await;

        assert_eq!(endpoint.put_calls(), 0);
        assert_eq!(
            endpoint.stored(),
            Some(json!({"recent_rooms": ["!a:x", "!b:x"]}))
        );
    }

    #[tokio::test]
    async fn record_caps_the_list_at_twenty_rooms() {
        let dir = tempfile::tempdir().unwrap();
        let old: Vec<String> = (0..20).map(|i| format!("!old{i}:x")).collect();
        let endpoint = Endpoint::seeded(json!({"recent_rooms": old}));
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();
        let _ = get(&handler, &ctx, &mut rx).await;
        tokio::time::pause();

        handler
            .handle(
                SettingsCmd::RecordRecentlyViewed {
                    room: RoomId::from("!new:x"),
                },
                &ctx,
            )
            .await;
        settle().await;
        tokio::time::advance(DEBOUNCE).await;
        tokio::time::resume();
        wait_until(|| !endpoint.puts().is_empty()).await;

        let puts = endpoint.puts();
        let rooms = puts[0]["recent_rooms"].as_array().unwrap();
        assert_eq!(rooms.len(), MAX_BREADCRUMBS);
        assert_eq!(rooms[0], json!("!new:x"));
        assert_eq!(rooms[19], json!("!old18:x"));
    }

    #[tokio::test]
    async fn failed_write_retries_after_the_retry_delay() {
        let dir = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::seeded(json!({"recent_rooms": ["!old:x"]}));
        endpoint.reject_put.store(true, Ordering::SeqCst);
        let (_server, client) = setup(&endpoint).await;
        let (ctx, mut rx) = core(&dir, client);
        let handler = SettingsHandler::default();
        let _ = get(&handler, &ctx, &mut rx).await;
        tokio::time::pause();

        handler
            .handle(
                SettingsCmd::RecordRecentlyViewed {
                    room: RoomId::from("!new:x"),
                },
                &ctx,
            )
            .await;
        settle().await;
        tokio::time::advance(DEBOUNCE).await;
        tokio::time::resume();
        wait_until(|| endpoint.put_calls() >= 1).await;
        assert!(endpoint.puts().is_empty());
        tokio::time::sleep(Duration::from_millis(20)).await;

        endpoint.reject_put.store(false, Ordering::SeqCst);
        tokio::time::pause();
        tokio::time::advance(RETRY).await;
        tokio::time::resume();
        wait_until(|| !endpoint.puts().is_empty()).await;

        assert_eq!(
            endpoint.puts(),
            vec![json!({"recent_rooms": ["!new:x", "!old:x"]})]
        );
    }

    #[test]
    fn recent_rooms_skips_non_strings_and_caps() {
        let many: Vec<Value> = (0..25).map(|i| Value::String(format!("!r{i}:x"))).collect();
        let mut content = Map::new();
        content.insert(
            RECENT_ROOMS.to_owned(),
            Value::Array(
                [
                    vec![Value::from(7), Value::from(""), Value::from("!r1:x")],
                    many,
                ]
                .concat(),
            ),
        );

        let rooms = recent_rooms(&content);

        assert_eq!(rooms.len(), MAX_BREADCRUMBS);
        assert_eq!(rooms[0], RoomId::from("!r1:x"));
    }
}
