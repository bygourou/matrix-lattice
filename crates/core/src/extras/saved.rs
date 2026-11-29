//! The saved messages of the account (W10 save message), persisted in the extras store. Saving a
//! message keeps a snapshot of what it showed: its text, its sender's name and avatar, and the room
//! name. Saving works whether the SaveMessage feature is on or not. The handler in `mod.rs` only
//! dispatches here.

use std::sync::Arc;

use matrix_sdk::Client;
use serde_json::Value;

use crate::api::extras::SavedMessage;
use crate::api::{Area, Event, EventId, ExtrasEvt, MxcUri, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::store::now_millis_u64;

/// The Matrix type of a message event.
const MESSAGE_TYPE: &str = "m.room.message";
/// The Matrix type of an event that is still encrypted (not decrypted by the client).
const ENCRYPTED_TYPE: &str = "m.room.encrypted";
/// The `format` of a message whose `formatted_body` is HTML.
const HTML_FORMAT: &str = "org.matrix.custom.html";
/// The `rel_type` of an edit (a `m.replace` relation).
const REPLACE_REL: &str = "m.replace";
/// The msgtypes of a message with text: the ones that are saved.
const TEXT_MSGTYPES: [&str; 3] = ["m.text", "m.notice", "m.emote"];

/// Handles `ExtrasCmd::SaveMessage`: snapshots the message, stores it, then answers with the saved
/// messages after the change.
pub(super) async fn save(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) {
    let result = save_and_read(state, room, event, ctx).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::RemoveSavedMessage`: removes the message, then answers with the saved
/// messages after the change.
pub(super) async fn remove(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) {
    let result = remove_and_read(state, room, event, ctx).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::GetSavedMessages`: answers with the saved messages.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = read(state, ctx).await;
    answer(request, result, ctx);
}

/// Snapshots the message first (async, through the client), then stores it and returns the saved
/// messages after the change.
async fn save_and_read(
    state: &Arc<StoreState>,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) -> Result<Vec<SavedMessage>, ExtrasError> {
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    let owner = client
        .user_id()
        .map(ToString::to_string)
        .ok_or(ExtrasError::NoAccount)?;
    let message = snapshot(&client, &room, &event).await?;
    // A logout or another login during the snapshot: the message must not land in the store of
    // an account it does not belong to.
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let messages = features::blocking(move || {
        store.save_message(&message)?;
        store.saved_messages()
    })
    .await?;
    // The account may have changed during the write: its answer must not go to another account.
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(messages)
}

/// Removes the message and returns the saved messages after the change.
async fn remove_and_read(
    state: &Arc<StoreState>,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) -> Result<Vec<SavedMessage>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let messages = features::blocking(move || {
        store.remove_saved_message(&room, &event)?;
        store.saved_messages()
    })
    .await?;
    // The account may have changed during the write: its answer must not go to another account.
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(messages)
}

/// The saved messages of the logged-in account.
async fn read(state: &Arc<StoreState>, ctx: &CoreCtx) -> Result<Vec<SavedMessage>, ExtrasError> {
    let store = features::account_store(state, ctx).await?;
    features::blocking(move || store.saved_messages()).await
}

/// The snapshot of the message `event` of `room`. The event is read from the client cache or the
/// server; the sender's name and avatar come from the room members known locally, and fall back to
/// the user ID and no avatar.
async fn snapshot(
    client: &Client,
    room: &RoomId,
    event: &EventId,
) -> Result<SavedMessage, ExtrasError> {
    let room_id = matrix_sdk::ruma::RoomId::parse(room.as_str()).map_err(unavailable)?;
    let sdk_room = client.get_room(&room_id).ok_or_else(|| {
        ExtrasError::EventUnavailable(format!("the room {} is unknown", room.as_str()))
    })?;
    let event_id = matrix_sdk::ruma::EventId::parse(event.as_str()).map_err(unavailable)?;
    let loaded = sdk_room
        .load_or_fetch_event(&event_id, None)
        .await
        .map_err(ExtrasError::Sdk)?;
    let value: Value = serde_json::from_str(loaded.raw().json().get()).map_err(unavailable)?;
    let text = message_text(&value)?;

    let sender_id =
        matrix_sdk::ruma::UserId::parse(&text.sender).map_err(|_| ExtrasError::NotAMessage)?;
    let member = sdk_room.get_member_no_sync(&sender_id).await.ok().flatten();
    let sender_name = member
        .as_ref()
        .and_then(|member| member.display_name())
        .map_or_else(|| text.sender.clone(), |name| name.to_owned());
    let sender_avatar = member
        .as_ref()
        .and_then(|member| member.avatar_url())
        .map(|url| MxcUri::from(url.as_str()));
    let room_name = sdk_room.cached_display_name().map_or_else(
        || room.as_str().to_owned(),
        |name| crate::rooms::name::name_text(&name),
    );

    Ok(SavedMessage {
        room: room.clone(),
        event: event.clone(),
        room_name,
        sender: UserId(text.sender),
        sender_name,
        sender_avatar,
        ts_ms: text.ts_ms,
        body: text.body,
        formatted_body: text.formatted_body,
        saved_at_ms: now_millis_u64(),
    })
}

/// The parts of a message event that a snapshot keeps.
#[derive(Debug, PartialEq)]
struct MessageText {
    /// The sender's user ID.
    sender: String,
    /// The `origin_server_ts` of the event.
    ts_ms: u64,
    /// The `content.body`.
    body: String,
    /// The `content.formatted_body`, kept only when the format is HTML.
    formatted_body: Option<String>,
}

/// The text of a message event. Fails with `NotDecrypted` when the event is still encrypted, and
/// with `NotAMessage` when it is not a plain text message: an edit, another msgtype (image, file…),
/// a redacted event (its content is gone), or an event without a string body, sender or timestamp.
fn message_text(value: &Value) -> Result<MessageText, ExtrasError> {
    let event_type = value.get("type").and_then(Value::as_str);
    if event_type == Some(ENCRYPTED_TYPE) {
        return Err(ExtrasError::NotDecrypted);
    }
    if event_type != Some(MESSAGE_TYPE) {
        return Err(ExtrasError::NotAMessage);
    }
    let content = value.get("content").ok_or(ExtrasError::NotAMessage)?;
    // An edit replaces the text of another message: only the original is saved.
    if content
        .pointer("/m.relates_to/rel_type")
        .and_then(Value::as_str)
        == Some(REPLACE_REL)
    {
        return Err(ExtrasError::NotAMessage);
    }
    let msgtype = content.get("msgtype").and_then(Value::as_str);
    if !msgtype.is_some_and(|msgtype| TEXT_MSGTYPES.contains(&msgtype)) {
        return Err(ExtrasError::NotAMessage);
    }
    let body = content
        .get("body")
        .and_then(Value::as_str)
        .ok_or(ExtrasError::NotAMessage)?;
    let formatted_body = if content.get("format").and_then(Value::as_str) == Some(HTML_FORMAT) {
        content
            .get("formatted_body")
            .and_then(Value::as_str)
            .map(|html| html.to_owned())
    } else {
        None
    };
    let sender = value
        .get("sender")
        .and_then(Value::as_str)
        .ok_or(ExtrasError::NotAMessage)?;
    let ts_ms = value
        .get("origin_server_ts")
        .and_then(Value::as_u64)
        .ok_or(ExtrasError::NotAMessage)?;
    Ok(MessageText {
        sender: sender.to_owned(),
        ts_ms,
        body: body.to_owned(),
        formatted_body,
    })
}

/// The SDK error as the error of a message that cannot be loaded.
fn unavailable(err: impl std::fmt::Display) -> ExtrasError {
    ExtrasError::EventUnavailable(err.to_string())
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<SavedMessage>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(messages) => ctx.emit(Event::Extras(ExtrasEvt::SavedMessages {
            request: Some(request),
            messages,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::deserialized_responses::TimelineEvent;
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{ErrorKind, ExtrasCmd};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    /// A context over `config`, and the receiver for the events it emits.
    fn ctx_with(config: crate::ports::CoreConfig) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(64);
        (CoreCtx::new(config, events), rx)
    }

    /// The answer to `request`: a `SavedMessages` answer or an error carrying the request.
    async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, Duration::from_secs(5), move |evt| match evt {
            Event::Extras(ExtrasEvt::SavedMessages {
                request: Some(r), ..
            }) => *r == request,
            Event::Error {
                request: Some(r), ..
            } => *r == request,
            _ => false,
        })
        .await
    }

    /// Handles `cmd` and returns its answer.
    async fn send(
        handler: &ExtrasHandler,
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: ExtrasCmd,
        request: RequestId,
    ) -> Option<Event> {
        handler.handle(cmd, ctx).await;
        next_answer(rx, request).await
    }

    /// A saved text message of `event` in `room`, saved at `saved_at_ms`.
    fn saved(room: &str, event: &str, saved_at_ms: u64) -> SavedMessage {
        SavedMessage {
            room: RoomId::from(room),
            event: EventId::from(event),
            room_name: "General".to_owned(),
            sender: UserId::from("@alice:localhost"),
            sender_name: "Alice".to_owned(),
            sender_avatar: None,
            ts_ms: 1_000,
            body: "hello".to_owned(),
            formatted_body: None,
            saved_at_ms,
        }
    }

    #[tokio::test]
    async fn get_lists_nothing_at_first() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let get = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::GetSavedMessages { request: get },
            get,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::SavedMessages {
                request: Some(get),
                messages: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn save_unknown_room_answers_error() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let save = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SaveMessage {
                request: save,
                room: RoomId::from("!unknown:localhost"),
                event: EventId::from("$event:localhost"),
            },
            save,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Error {
                area: Area::Extras,
                request: Some(save),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn remove_answers_without_message() {
        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        // The message is saved straight through the store.
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        store
            .save_message(&saved("!room:localhost", "$event:localhost", 1))
            .unwrap();
        let remove = RequestId::next();

        let answer = send(
            &handler,
            &ctx,
            &mut rx,
            ExtrasCmd::RemoveSavedMessage {
                request: remove,
                room: RoomId::from("!room:localhost"),
                event: EventId::from("$event:localhost"),
            },
            remove,
        )
        .await;

        assert_eq!(
            answer,
            Some(Event::Extras(ExtrasEvt::SavedMessages {
                request: Some(remove),
                messages: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn login_pushes_saved_messages() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        // The config is shared by both contexts: the same data dir and the same keyring.
        let config = test_util::test_config(dir.path());
        // An earlier session saves a message.
        let (ctx, _rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let handler = ExtrasHandler::default();
        let message = saved("!room:localhost", "$event:localhost", 1);
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        store.save_message(&message).unwrap();
        drop(store);

        // A new session of the same account: the watcher pushes the saved messages at login.
        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        features::warm_account_store(&handler.state, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::SavedMessages { request: None, .. })
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Extras(ExtrasEvt::SavedMessages {
                request: None,
                messages: vec![message],
            }))
        );
    }

    #[tokio::test]
    async fn logout_pushes_empty_saved_messages() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        // The config is shared by both contexts: the same data dir and the same keyring.
        let config = test_util::test_config(dir.path());
        // An earlier session saves a message for the account.
        let (ctx, _rx) = ctx_with(config.clone());
        ctx.set_client(Some(client.clone()));
        let handler = ExtrasHandler::default();
        let store = features::account_store(&handler.state, &ctx).await.unwrap();
        store
            .save_message(&saved("!room:localhost", "$event:localhost", 1))
            .unwrap();
        drop(store);

        let (ctx, mut rx) = ctx_with(config);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(client));
        features::warm_account_store(&handler.state, &ctx).await;
        // The watcher pushes the login state first: the saved message is there.
        let login = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::SavedMessages { request: None, messages })
                    if !messages.is_empty()
            )
        })
        .await;
        assert!(login.is_some(), "no login push of the saved messages");

        ctx.set_client(None);

        let logout = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::SavedMessages { request: None, messages })
                    if messages.is_empty()
            )
        })
        .await;
        assert_eq!(
            logout,
            Some(Event::Extras(ExtrasEvt::SavedMessages {
                request: None,
                messages: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn save_text_message_snapshots_it() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_with(test_util::test_config(dir.path()));
        ctx.set_client(Some(client.clone()));
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        let event = json!({
            "type": "m.room.message",
            "event_id": "$msg:localhost",
            "room_id": "!room:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": {
                "msgtype": "m.text",
                "body": "hello",
                "format": HTML_FORMAT,
                "formatted_body": "<b>hello</b>",
            },
        });
        server
            .mock_room_event()
            .room(room_id!("!room:localhost"))
            .ok(TimelineEvent::from_plaintext(
                serde_json::from_value::<Raw<AnySyncTimelineEvent>>(event).expect("event parses"),
            ))
            .mount()
            .await;
        let save = RequestId::next();

        let answer = send(
            &ExtrasHandler::default(),
            &ctx,
            &mut rx,
            ExtrasCmd::SaveMessage {
                request: save,
                room: RoomId::from("!room:localhost"),
                event: EventId::from("$msg:localhost"),
            },
            save,
        )
        .await;

        let Some(Event::Extras(ExtrasEvt::SavedMessages {
            request: Some(_),
            messages,
        })) = answer
        else {
            panic!("no saved message answer: {answer:?}");
        };
        assert_eq!(messages.len(), 1);
        let got = &messages[0];
        assert_eq!(got.room, RoomId::from("!room:localhost"));
        assert_eq!(got.event, EventId::from("$msg:localhost"));
        assert_eq!(got.sender, UserId::from("@alice:localhost"));
        // No member is known locally: the user ID stands for the name, with no avatar.
        assert_eq!(got.sender_name, "@alice:localhost");
        assert_eq!(got.sender_avatar, None);
        assert_eq!(got.ts_ms, 1_700_000_000_000);
        assert_eq!(got.body, "hello");
        assert_eq!(got.formatted_body.as_deref(), Some("<b>hello</b>"));
    }

    #[test]
    fn message_text_keeps_html_only_in_html_format() {
        let other_format = json!({
            "type": "m.room.message",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {
                "msgtype": "m.text",
                "body": "hi",
                "format": "org.example.other",
                "formatted_body": "<i>hi</i>",
            },
        });

        let text = message_text(&other_format).unwrap();

        assert_eq!(text.body, "hi");
        assert_eq!(text.formatted_body, None);
    }

    #[test]
    fn message_text_refuses_other_events() {
        let reaction = json!({
            "type": "m.reaction",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {},
        });

        assert!(matches!(
            message_text(&reaction),
            Err(ExtrasError::NotAMessage)
        ));
    }

    #[test]
    fn message_text_refuses_edits() {
        let edit = json!({
            "type": "m.room.message",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {
                "msgtype": "m.text",
                "body": "* fixed",
                "m.new_content": { "msgtype": "m.text", "body": "fixed" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$orig:localhost" },
            },
        });

        assert!(matches!(message_text(&edit), Err(ExtrasError::NotAMessage)));
    }

    #[test]
    fn message_text_refuses_other_msgtypes() {
        let image = json!({
            "type": "m.room.message",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {
                "msgtype": "m.image",
                "body": "cat.png",
                "url": "mxc://localhost/cat",
            },
        });

        assert!(matches!(
            message_text(&image),
            Err(ExtrasError::NotAMessage)
        ));
    }

    #[test]
    fn message_text_refuses_undecrypted() {
        let encrypted = json!({
            "type": "m.room.encrypted",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {
                "algorithm": "m.megolm.v1.aes-sha2",
                "ciphertext": "AwgAEnACgAkLmt6qF84IK",
            },
        });

        assert!(matches!(
            message_text(&encrypted),
            Err(ExtrasError::NotDecrypted)
        ));
    }

    #[test]
    fn message_text_refuses_redacted() {
        // A redaction keeps the event but empties its content.
        let redacted = json!({
            "type": "m.room.message",
            "sender": "@alice:localhost",
            "origin_server_ts": 5,
            "content": {},
            "unsigned": { "redacted_because": { "event_id": "$redaction:localhost" } },
        });

        assert!(matches!(
            message_text(&redacted),
            Err(ExtrasError::NotAMessage)
        ));
    }
}
