//! Writes to a room's state, one at a time per room.
//!
//! A state write replaces the whole event. Two writes that each read the state, edit it and
//! send it back lose one of their edits when they overlap: the second one edited the state
//! it read before the first one was sent. [`modify`] avoids that. Per room, one edit runs at a
//! time: it reads the content the server holds now, applies the edit and sends the result.
//! The content is edited as raw JSON, so keys this code does not model are kept.
//!
//! The queues live in a registry keyed by the context and the room, like the pagers of
//! `space_hierarchy`. A queue exists while a write holds it or waits for it: the registry keeps
//! weak handles and drops the dead ones when it creates a queue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key::v3::Request as GetStateRequest;
use matrix_sdk::ruma::api::error::ErrorKind as RumaErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use serde_json::{Map, Value};

use super::RoomsError;
use crate::ctx::CoreCtx;

/// Identifies one queue: the context it runs in, and its room.
type QueueKey = (usize, OwnedRoomId);

/// The live queues. A queue is alive while a write holds or waits for its lock.
static QUEUES: OnceLock<Mutex<HashMap<QueueKey, Weak<tokio::sync::Mutex<()>>>>> = OnceLock::new();

/// The queue of a room. The caller keeps the returned `Arc` while it waits for or holds the lock.
fn queue_of(ctx: &CoreCtx, room: &OwnedRoomId) -> Arc<tokio::sync::Mutex<()>> {
    // The address of the list registry is shared by every clone of the context.
    let key = (std::ptr::from_ref(ctx.lists()) as usize, room.clone());
    let mut queues = QUEUES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(queue) = queues.get(&key).and_then(Weak::upgrade) {
        return queue;
    }
    queues.retain(|_, queue| queue.strong_count() > 0);
    let queue = Arc::new(tokio::sync::Mutex::new(()));
    queues.insert(key, Arc::downgrade(&queue));
    queue
}

/// Edits the content of the state event `event_type` / `state_key` of `room`, and sends it back.
///
/// The edit gets the content the server holds now, not the local copy. A missing event starts
/// from an empty object. When the edit changes nothing, nothing is sent. An error of the edit
/// is returned before anything is sent. A request that never answers holds the room's queue
/// until the SDK's HTTP timeout.
pub(super) async fn modify(
    ctx: &CoreCtx,
    room: &Room,
    event_type: &str,
    state_key: &str,
    edit: impl FnOnce(&mut Map<String, Value>) -> Result<(), RoomsError>,
) -> Result<(), RoomsError> {
    let queue = queue_of(ctx, &room.room_id().to_owned());
    let _turn = queue.lock().await;
    let current = current_content(room, event_type, state_key).await?;
    let mut content = current.clone();
    edit(&mut content)?;
    if content == current {
        return Ok(());
    }
    room.send_state_event_raw(event_type, state_key, Value::Object(content))
        .await
        .map(|_| ())
        .map_err(RoomsError::from_sdk)
}

/// The content the server holds for the state event, or an empty object when it has none.
async fn current_content(
    room: &Room,
    event_type: &str,
    state_key: &str,
) -> Result<Map<String, Value>, RoomsError> {
    let request = GetStateRequest::new(
        room.room_id().to_owned(),
        StateEventType::from(event_type),
        state_key.to_owned(),
    );
    let response = match room.client().send(request).await {
        Ok(response) => response,
        Err(err) if matches!(err.client_api_error_kind(), Some(RumaErrorKind::NotFound)) => {
            return Ok(Map::new());
        }
        Err(err) => return Err(RoomsError::Http(err)),
    };
    match serde_json::from_str::<Value>(response.event_or_content.get()) {
        Ok(Value::Object(content)) => Ok(content),
        _ => Err(RoomsError::Sdk(format!("malformed {event_type} content"))),
    }
}

/// The object under `key`, created empty when absent. Another type is an error: an edit must
/// not replace data it does not understand.
pub(super) fn object_mut<'a>(
    content: &'a mut Map<String, Value>,
    key: &str,
) -> Result<&'a mut Map<String, Value>, RoomsError> {
    content
        .entry(key)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| malformed(key))
}

/// The array under `key`, created empty when absent. Another type is an error, as for
/// [`object_mut`].
pub(super) fn array_mut<'a>(
    content: &'a mut Map<String, Value>,
    key: &str,
) -> Result<&'a mut Vec<Value>, RoomsError> {
    content
        .entry(key)
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| malformed(key))
}

fn malformed(key: &str) -> RoomsError {
    RoomsError::Sdk(format!(
        "malformed room state: {key} has an unexpected type"
    ))
}

/// A fake homeserver for the state writes, shared by the tests of the areas that write state.
#[cfg(test)]
pub(super) mod test_support {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    /// The content of one state event, as the fake homeserver holds it.
    #[derive(Clone, Default)]
    pub(in crate::rooms) struct Stored(Arc<Mutex<Option<Value>>>);

    impl Stored {
        pub(in crate::rooms) fn new(content: Option<Value>) -> Self {
            Self(Arc::new(Mutex::new(content)))
        }

        /// The content now held by the homeserver; `None` when the event does not exist.
        pub(in crate::rooms) fn content(&self) -> Option<Value> {
            self.lock().clone()
        }

        /// The lock of the content; a poisoned lock still holds the last content.
        fn lock(&self) -> MutexGuard<'_, Option<Value>> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    /// Answers a GET with the stored content, or 404 when there is none, after `delay`.
    struct Get(Stored, Duration);

    impl Respond for Get {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            let response = match self.0.content() {
                Some(content) => ResponseTemplate::new(200).set_body_json(content),
                None => ResponseTemplate::new(404).set_body_json(json!({
                    "errcode": "M_NOT_FOUND", "error": "State event not found"
                })),
            };
            response.set_delay(self.1)
        }
    }

    /// Stores the body of a PUT, so the next GET sees it.
    struct Put(Stored);

    impl Respond for Put {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            match request.body_json::<Value>() {
                Ok(content) => {
                    *self.0.lock() = Some(content);
                    ResponseTemplate::new(200)
                        .set_body_json(json!({ "event_id": "$new:localhost" }))
                }
                Err(_) => ResponseTemplate::new(400).set_body_json(json!({
                    "errcode": "M_BAD_JSON", "error": "body is not JSON"
                })),
            }
        }
    }

    /// The path of the state event `event_type` (empty state key) in any room.
    fn state_path(event_type: &str) -> String {
        format!(
            r"^/_matrix/client/v3/rooms/.*/state/{}/?$",
            event_type.replace('.', r"\.")
        )
    }

    /// Serves GET of `event_type` from `content`, which writes do not change.
    pub(in crate::rooms) async fn mount_get(
        server: &MatrixMockServer,
        event_type: &str,
        content: Option<Value>,
    ) {
        Mock::given(method("GET"))
            .and(path_regex(state_path(event_type)))
            .respond_with(Get(Stored::new(content), Duration::ZERO))
            .mount(server.server())
            .await;
    }

    /// Serves GET and PUT of `event_type` from one stored content, starting at `content`. A PUT
    /// replaces it, so the next GET sees the write. Returns the stored content.
    pub(in crate::rooms) async fn mount_stored(
        server: &MatrixMockServer,
        event_type: &str,
        content: Option<Value>,
    ) -> Stored {
        mount_stored_delayed(server, event_type, content, Duration::ZERO).await
    }

    /// As `mount_stored`, but each GET answers after `delay`. The delay is the homeserver's
    /// latency: a write that reads during another write's round trip sees the old content.
    pub(in crate::rooms) async fn mount_stored_delayed(
        server: &MatrixMockServer,
        event_type: &str,
        content: Option<Value>,
        delay: Duration,
    ) -> Stored {
        let stored = Stored::new(content);
        Mock::given(method("GET"))
            .and(path_regex(state_path(event_type)))
            .respond_with(Get(stored.clone(), delay))
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(state_path(event_type)))
            .respond_with(Put(stored.clone()))
            .mount(server.server())
            .await;
        stored
    }
}
