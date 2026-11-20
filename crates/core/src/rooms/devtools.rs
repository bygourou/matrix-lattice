//! Developer tools (F62a) for the `/devtools` dialog: the raw state events of a room, custom
//! events sent from JSON, and the account data (global and per room). The state listing and the
//! custom sends are server calls; the room account data and the list of global account data are
//! read from the local store; one global account data type is read from the server.

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::state::get_state_events::v3::Request as GetStateEventsRequest;
use matrix_sdk::ruma::events::{
    AnyGlobalAccountDataEventContent, AnyRoomAccountDataEventContent, AnyStateEvent,
    GlobalAccountDataEventType, RoomAccountDataEventType,
};
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;

use super::general::find;
use super::{RoomsError, report};
use crate::api::rooms::{AccountDataSource, StateEventSource};
use crate::api::{Event, EventId, RequestId, RoomId, RoomsEvt};
use crate::ctx::CoreCtx;

/// The global account data types the list reads: no endpoint lists all the types of an account.
const GLOBAL_TYPES: &[&str] = &[
    "m.direct",
    "m.push_rules",
    "m.ignored_user_list",
    "m.identity_server",
    "m.accepted_terms",
    "m.secret_storage.default_key",
    "m.cross_signing.master",
    "m.cross_signing.self_signing",
    "m.cross_signing.user_signing",
    "m.megolm_backup.v1",
    "im.vector.web.settings",
    "im.vector.setting.breadcrumbs",
    "io.element.recent_emoji",
    "im.ponies.user_emotes",
    "im.ponies.emote_rooms",
    "m.image_pack",
    "io.element.analytics",
];

/// The room account data types the list reads: no endpoint lists all the types of a room.
const ROOM_TYPES: &[&str] = &[
    "m.fully_read",
    "m.tag",
    "m.marked_unread",
    "com.famedly.marked_unread",
    "im.vector.web.settings",
    "org.matrix.room.preview_urls",
    "im.ponies.room_emotes",
];

/// Answers `RoomsCmd::GetRoomState`, from the server. The events are sorted by type, then state key.
pub(super) async fn room_state(request: RequestId, room: RoomId, ctx: &CoreCtx) {
    match state_of(&room, ctx).await {
        Ok(events) => ctx.emit(Event::Rooms(RoomsEvt::RoomState {
            request,
            room,
            events,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "reading room state failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `RoomsCmd::SendCustomEvent`. The content and the event type are checked before any
/// request is made.
pub(super) async fn send_custom_event(
    request: RequestId,
    room: RoomId,
    event_type: String,
    state_key: Option<String>,
    content: String,
    ctx: &CoreCtx,
) {
    match send_of(&room, &event_type, state_key.as_deref(), &content, ctx).await {
        Ok(event_id) => ctx.emit(Event::Rooms(RoomsEvt::CustomEventSent {
            request,
            event_id,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "sending custom event failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `RoomsCmd::GetAccountData`: the known account data types that are set, of the room
/// or global, read from the local store.
pub(super) async fn list_account_data(request: RequestId, room: Option<RoomId>, ctx: &CoreCtx) {
    let outcome = match &room {
        Some(room_id) => room_entries(room_id, ctx).await,
        None => global_entries(ctx).await,
    };
    match outcome {
        Ok(entries) => ctx.emit(Event::Rooms(RoomsEvt::AccountData {
            request,
            room,
            entries,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "listing account data failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `RoomsCmd::GetAccountDataEntry`. Global data is read from the server, room data from
/// the local store.
pub(super) async fn get_account_data_entry(
    request: RequestId,
    room: Option<RoomId>,
    event_type: String,
    ctx: &CoreCtx,
) {
    match entry_of(room.as_ref(), &event_type, ctx).await {
        Ok(json) => ctx.emit(Event::Rooms(RoomsEvt::AccountDataEntry {
            request,
            room,
            event_type,
            json,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "reading account data failed");
            report(request, &err, ctx);
        }
    }
}

/// Answers `RoomsCmd::SetAccountData`. The content must be a JSON object.
pub(super) async fn set_account_data(
    request: RequestId,
    room: Option<RoomId>,
    event_type: String,
    content: String,
    ctx: &CoreCtx,
) {
    match set_of(room.as_ref(), &event_type, &content, ctx).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::AccountDataSet { request })),
        Err(err) => {
            tracing::warn!(error = %err, "writing account data failed");
            report(request, &err, ctx);
        }
    }
}

/// The client of the session, or the auth error when there is none.
fn client_of(ctx: &CoreCtx) -> Result<Client, RoomsError> {
    ctx.client().ok_or(RoomsError::NotLoggedIn)
}

/// The raw state events of `room`, from the server, sorted by type then state key.
async fn state_of(room: &RoomId, ctx: &CoreCtx) -> Result<Vec<StateEventSource>, RoomsError> {
    let local = find(room, ctx)?;
    let client = client_of(ctx)?;
    let request = GetStateEventsRequest::new(local.room_id().to_owned());
    let response = client.send(request).await?;
    let mut events: Vec<StateEventSource> = response
        .room_state
        .iter()
        .filter_map(state_source)
        .collect();
    events.sort_by(|a, b| (&a.event_type, &a.state_key).cmp(&(&b.event_type, &b.state_key)));
    Ok(events)
}

/// The listed form of a state event. `None` when it has no type or state key.
fn state_source(raw: &Raw<AnyStateEvent>) -> Option<StateEventSource> {
    let event: Value = match raw.deserialize_as_unchecked() {
        Ok(event) => event,
        Err(err) => {
            tracing::warn!(error = %err, "a state event cannot be read");
            return None;
        }
    };
    let (Some(event_type), Some(state_key)) = (text(&event, "type"), text(&event, "state_key"))
    else {
        tracing::warn!("a state event has no type or state key");
        return None;
    };
    let json = pretty(&event).ok()?;
    Some(StateEventSource {
        event_type: event_type.to_owned(),
        state_key: state_key.to_owned(),
        json,
    })
}

/// Sends the custom event and returns the ID the server gave it.
async fn send_of(
    room: &RoomId,
    event_type: &str,
    state_key: Option<&str>,
    content: &str,
    ctx: &CoreCtx,
) -> Result<EventId, RoomsError> {
    check_event_type(event_type)?;
    let value = json_object(content)?;
    let local = find(room, ctx)?;
    let event_id = match state_key {
        Some(key) => local
            .send_state_event_raw(event_type, key, value)
            .await
            .map(|response| response.event_id),
        None => local
            .send_raw(event_type, value)
            .await
            .map(|sent| sent.response.event_id),
    }
    .map_err(RoomsError::from_sdk)?;
    Ok(EventId::from(event_id.as_str()))
}

/// The known room account data types that are set in `room`, sorted by type.
async fn room_entries(room: &RoomId, ctx: &CoreCtx) -> Result<Vec<AccountDataSource>, RoomsError> {
    let local = find(room, ctx)?;
    let mut entries = Vec::new();
    for &event_type in ROOM_TYPES {
        let read = local
            .account_data(RoomAccountDataEventType::from(event_type))
            .await
            .map_err(RoomsError::from_sdk)?;
        // Not set: skipped. A value that cannot be read fails the command.
        let Some(raw) = read else {
            continue;
        };
        let event = value_of(&raw)?;
        entries.extend(
            event
                .get("content")
                .and_then(|content| source(event_type, content)),
        );
    }
    entries.sort_by(|a, b| a.event_type.cmp(&b.event_type));
    Ok(entries)
}

/// The known global account data types that are set, sorted by type.
async fn global_entries(ctx: &CoreCtx) -> Result<Vec<AccountDataSource>, RoomsError> {
    let client = client_of(ctx)?;
    let account = client.account();
    let mut entries = Vec::new();
    for &event_type in GLOBAL_TYPES {
        let read = account
            .account_data_raw(GlobalAccountDataEventType::from(event_type))
            .await
            .map_err(RoomsError::from_sdk)?;
        // Not set: skipped. A value that cannot be read fails the command.
        let Some(raw) = read else {
            continue;
        };
        let content = value_of(&raw)?;
        entries.extend(source(event_type, &content));
    }
    entries.sort_by(|a, b| a.event_type.cmp(&b.event_type));
    Ok(entries)
}

/// The pretty JSON of one account data type. `None` when the JSON cannot be printed.
fn source(event_type: &str, content: &Value) -> Option<AccountDataSource> {
    let json = pretty(content).ok()?;
    Some(AccountDataSource {
        event_type: event_type.to_owned(),
        json,
    })
}

/// The pretty JSON of one account data type, or `None` when it is not set.
async fn entry_of(
    room: Option<&RoomId>,
    event_type: &str,
    ctx: &CoreCtx,
) -> Result<Option<String>, RoomsError> {
    match room {
        Some(room_id) => {
            let local = find(room_id, ctx)?;
            let Some(raw) = local
                .account_data(RoomAccountDataEventType::from(event_type))
                .await
                .map_err(RoomsError::from_sdk)?
            else {
                return Ok(None);
            };
            match value_of(&raw)?.get("content") {
                Some(content) => pretty(content).map(Some),
                None => Ok(None),
            }
        }
        None => {
            let client = client_of(ctx)?;
            let Some(raw) = client
                .account()
                .fetch_account_data(GlobalAccountDataEventType::from(event_type))
                .await
                .map_err(RoomsError::from_sdk)?
            else {
                return Ok(None);
            };
            pretty(&value_of(&raw)?).map(Some)
        }
    }
}

/// Writes the content of one account data type. The content must be a JSON object.
async fn set_of(
    room: Option<&RoomId>,
    event_type: &str,
    content: &str,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let value = json_object(content)?;
    match room {
        Some(room_id) => {
            let local = find(room_id, ctx)?;
            let raw = raw_of::<AnyRoomAccountDataEventContent>(&value)?;
            local
                .set_account_data_raw(RoomAccountDataEventType::from(event_type), raw)
                .await
                .map(|_| ())
                .map_err(RoomsError::from_sdk)
        }
        None => {
            let client = client_of(ctx)?;
            let raw = raw_of::<AnyGlobalAccountDataEventContent>(&value)?;
            client
                .account()
                .set_account_data_raw(GlobalAccountDataEventType::from(event_type), raw)
                .await
                .map(|_| ())
                .map_err(RoomsError::from_sdk)
        }
    }
}

/// Refuses an empty event type.
fn check_event_type(event_type: &str) -> Result<(), RoomsError> {
    if event_type.is_empty() {
        return Err(RoomsError::InvalidContent("event type is empty".to_owned()));
    }
    Ok(())
}

/// Parses `content` as JSON text and checks that it is an object.
fn json_object(content: &str) -> Result<Value, RoomsError> {
    let value: Value = serde_json::from_str(content)
        .map_err(|err| RoomsError::InvalidContent(format!("invalid JSON: {err}")))?;
    if !value.is_object() {
        return Err(RoomsError::InvalidContent(
            "invalid JSON: expected a JSON object".to_owned(),
        ));
    }
    Ok(value)
}

/// The raw form of `value`, for an SDK write.
fn raw_of<T>(value: &Value) -> Result<Raw<T>, RoomsError> {
    serde_json::value::to_raw_value(value)
        .map(Raw::from_json)
        .map_err(|err| RoomsError::InvalidContent(err.to_string()))
}

/// The JSON value of a raw SDK object.
fn value_of<T>(raw: &Raw<T>) -> Result<Value, RoomsError> {
    raw.deserialize_as_unchecked()
        .map_err(|err| RoomsError::InvalidContent(err.to_string()))
}

/// The value as pretty-printed JSON text.
fn pretty(value: &Value) -> Result<String, RoomsError> {
    serde_json::to_string_pretty(value).map_err(|err| RoomsError::InvalidContent(err.to_string()))
}

/// A string field of `value`, if any.
fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use matrix_sdk::Client;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::upgrade::test_support::{ROOM, TIMEOUT};
    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::await_event;

    /// A context on `client`, which has joined `ROOM`. `global` and `room_data` are its account
    /// data, as a sync response carries them.
    async fn synced(
        server: &MatrixMockServer,
        client: Client,
        dir: &Path,
        global: Vec<Value>,
        room_data: Vec<Value>,
    ) -> (CoreCtx, broadcast::Receiver<Event>) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "account_data": { "events": global },
                "rooms": { "join": { ROOM: {
                    "state": { "events": [] },
                    "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                    "account_data": { "events": room_data }
                } } }
            })))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
        let (tx, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(crate::test_util::test_config(dir), tx);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// The answer to `request`: a devtools event that carries it, or an error for it.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::RoomState { request: got, .. })
            | Event::Rooms(RoomsEvt::CustomEventSent { request: got, .. })
            | Event::Rooms(RoomsEvt::AccountData { request: got, .. })
            | Event::Rooms(RoomsEvt::AccountDataEntry { request: got, .. })
            | Event::Rooms(RoomsEvt::AccountDataSet { request: got }) => *got == request,
            Event::Error {
                area: Area::Rooms,
                request: Some(got),
                ..
            } => *got == request,
            _ => false,
        })
        .await
    }

    /// A global or room account data event, as a sync response carries it.
    fn account_event(kind: &str, content: Value) -> Value {
        json!({ "type": kind, "content": content })
    }

    /// A state event of `ROOM` as the server lists it.
    fn state_event(kind: &str, state_key: &str, content: Value) -> Value {
        json!({
            "type": kind,
            "state_key": state_key,
            "event_id": format!("${kind}_{state_key}:localhost"),
            "sender": "@carol:localhost",
            "origin_server_ts": 1,
            "content": content,
        })
    }

    /// The pretty JSON the handlers must return for `value`.
    fn pretty_of(value: &Value) -> String {
        serde_json::to_string_pretty(value).unwrap()
    }

    /// The error message of an `Other` answer to `request`.
    async fn other_message(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> String {
        match answer_of(rx, request).await {
            Some(Event::Error {
                kind: ErrorKind::Other(message),
                ..
            }) => message,
            other => panic!("expected an Other error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn room_state_lists_sorted_events() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let topic = state_event("m.room.topic", "", json!({ "topic": "hi" }));
        let member_b = state_event(
            "m.room.member",
            "@b:localhost",
            json!({ "membership": "join" }),
        );
        let member_a = state_event(
            "m.room.member",
            "@a:localhost",
            json!({ "membership": "join" }),
        );
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/state$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                topic.clone(),
                member_b.clone(),
                member_a.clone(),
            ])))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;
        let request = RequestId::next();

        room_state(request, RoomId::from(ROOM), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::RoomState {
                request,
                room: RoomId::from(ROOM),
                events: vec![
                    StateEventSource {
                        event_type: "m.room.member".to_owned(),
                        state_key: "@a:localhost".to_owned(),
                        json: pretty_of(&member_a),
                    },
                    StateEventSource {
                        event_type: "m.room.member".to_owned(),
                        state_key: "@b:localhost".to_owned(),
                        json: pretty_of(&member_b),
                    },
                    StateEventSource {
                        event_type: "m.room.topic".to_owned(),
                        state_key: String::new(),
                        json: pretty_of(&topic),
                    },
                ],
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn send_custom_event_rejects_invalid_json() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$x:localhost" })),
            )
            .expect(0)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;

        let request = RequestId::next();
        send_custom_event(
            request,
            RoomId::from(ROOM),
            "io.example.thing".to_owned(),
            Some("key".to_owned()),
            "{not json".to_owned(),
            &ctx,
        )
        .await;
        let message = other_message(&mut rx, request).await;
        assert!(message.starts_with("invalid JSON: "), "{message}");

        let request = RequestId::next();
        send_custom_event(
            request,
            RoomId::from(ROOM),
            "io.example.msg".to_owned(),
            None,
            "[1, 2]".to_owned(),
            &ctx,
        )
        .await;
        let message = other_message(&mut rx, request).await;
        assert!(message.starts_with("invalid JSON: "), "{message}");

        let request = RequestId::next();
        send_custom_event(
            request,
            RoomId::from(ROOM),
            String::new(),
            None,
            "{}".to_owned(),
            &ctx,
        )
        .await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("event type is empty".to_owned()),
            })
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn send_custom_event_with_state_key_puts_state() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/io\.example\.thing/key1$",
            ))
            .and(body_partial_json(json!({ "answer": 42 })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;
        let request = RequestId::next();

        send_custom_event(
            request,
            RoomId::from(ROOM),
            "io.example.thing".to_owned(),
            Some("key1".to_owned()),
            r#"{"answer": 42}"#.to_owned(),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::CustomEventSent {
                request,
                event_id: EventId::from("$sent:localhost"),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn send_custom_event_without_state_key_sends_message() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/send/io\.example\.msg/.*$",
            ))
            .and(body_partial_json(json!({ "hello": "world" })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$msg:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        server.mock_room_state_encryption().plain().mount().await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;
        let request = RequestId::next();

        send_custom_event(
            request,
            RoomId::from(ROOM),
            "io.example.msg".to_owned(),
            None,
            r#"{"hello": "world"}"#.to_owned(),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::CustomEventSent {
                request,
                event_id: EventId::from("$msg:localhost"),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn account_data_lists_known_types_present() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let global = vec![
            account_event("im.vector.web.settings", json!({ "theme": "dark" })),
            account_event("m.direct", json!({ "@bob:localhost": [ROOM] })),
            // Not in the known list: never read.
            account_event("io.example.unknown", json!({ "kept": false })),
        ];
        let room_data = vec![account_event(
            "m.tag",
            json!({ "tags": { "m.favourite": { "order": 0.5 } } }),
        )];
        let (ctx, mut rx) = synced(&server, client, dir.path(), global, room_data).await;

        let request = RequestId::next();
        list_account_data(request, None, &ctx).await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountData {
                request,
                room: None,
                entries: vec![
                    AccountDataSource {
                        event_type: "im.vector.web.settings".to_owned(),
                        json: pretty_of(&json!({ "theme": "dark" })),
                    },
                    AccountDataSource {
                        event_type: "m.direct".to_owned(),
                        json: pretty_of(&json!({ "@bob:localhost": [ROOM] })),
                    },
                ],
            }))
        );

        let request = RequestId::next();
        list_account_data(request, Some(RoomId::from(ROOM)), &ctx).await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountData {
                request,
                room: Some(RoomId::from(ROOM)),
                entries: vec![AccountDataSource {
                    event_type: "m.tag".to_owned(),
                    json: pretty_of(&json!({ "tags": { "m.favourite": { "order": 0.5 } } })),
                }],
            }))
        );
    }

    #[tokio::test]
    async fn set_account_data_rejects_non_object() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/io\.example\.set$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;
        let request = RequestId::next();

        set_account_data(
            request,
            None,
            "io.example.set".to_owned(),
            r#""just a string""#.to_owned(),
            &ctx,
        )
        .await;

        let message = other_message(&mut rx, request).await;
        assert!(message.starts_with("invalid JSON: "), "{message}");
        server.server().verify().await;
    }

    #[tokio::test]
    async fn account_data_entry_absent_is_none() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/io\.example\.absent$",
            ))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Account data not found",
            })))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;

        let request = RequestId::next();
        get_account_data_entry(request, None, "io.example.absent".to_owned(), &ctx).await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataEntry {
                request,
                room: None,
                event_type: "io.example.absent".to_owned(),
                json: None,
            }))
        );

        let request = RequestId::next();
        get_account_data_entry(request, Some(RoomId::from(ROOM)), "m.tag".to_owned(), &ctx).await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataEntry {
                request,
                room: Some(RoomId::from(ROOM)),
                event_type: "m.tag".to_owned(),
                json: None,
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn account_data_entry_room_returns_content() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let content = json!({ "tags": { "m.favourite": { "order": 0.5 } } });
        let room_data = vec![account_event("m.tag", content.clone())];
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], room_data).await;

        let request = RequestId::next();
        get_account_data_entry(request, Some(RoomId::from(ROOM)), "m.tag".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataEntry {
                request,
                room: Some(RoomId::from(ROOM)),
                event_type: "m.tag".to_owned(),
                json: Some(pretty_of(&content)),
            }))
        );
    }

    #[tokio::test]
    async fn account_data_entry_global_fetches_content() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        let content = json!({ "theme": "dark" });
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/im\.vector\.web\.settings$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(content.clone()))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;

        let request = RequestId::next();
        get_account_data_entry(request, None, "im.vector.web.settings".to_owned(), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataEntry {
                request,
                room: None,
                event_type: "im.vector.web.settings".to_owned(),
                json: Some(pretty_of(&content)),
            }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn set_account_data_puts_room_and_global() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/rooms/.*/account_data/io\.example\.room$",
            ))
            .and(body_partial_json(json!({ "x": 1 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/account_data/io\.example\.global$",
            ))
            .and(body_partial_json(json!({ "y": 2 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;

        let request = RequestId::next();
        set_account_data(
            request,
            Some(RoomId::from(ROOM)),
            "io.example.room".to_owned(),
            r#"{"x": 1}"#.to_owned(),
            &ctx,
        )
        .await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataSet { request }))
        );

        let request = RequestId::next();
        set_account_data(
            request,
            None,
            "io.example.global".to_owned(),
            r#"{"y": 2}"#.to_owned(),
            &ctx,
        )
        .await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Rooms(RoomsEvt::AccountDataSet { request }))
        );
        server.server().verify().await;
    }

    #[tokio::test]
    async fn room_state_unknown_room_is_not_found() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/rooms/.*/state$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(0)
            .mount(server.server())
            .await;
        let (ctx, mut rx) = synced(&server, client, dir.path(), vec![], vec![]).await;

        let request = RequestId::next();
        room_state(request, RoomId::from("!unknown:localhost"), &ctx).await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
        server.server().verify().await;
    }
}
