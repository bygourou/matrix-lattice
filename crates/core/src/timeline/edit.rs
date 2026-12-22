//! Replies, edits, redactions, edit history (W3.3).

use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::{EventId as SdkEventId, OwnedEventId, UserId as SdkUserId};
use matrix_sdk_ui::timeline::{
    EditRevision as SdkRevision, Error as SdkError, RedactError, Timeline, TimelineEventItemId,
};

use crate::api::timeline::{
    EditRevision, EventKey, TextFormat, TextKind, TimelineContent, TimelineEvt,
};
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::key::item_id;
use super::registry::{self, Registry};
use super::{TimelineError, compose, item};

/// The fields of `TimelineCmd::Reply`.
pub(super) struct Reply {
    pub request: RequestId,
    pub room: RoomId,
    pub to: EventId,
    pub body: String,
    pub format: TextFormat,
    pub kind: TextKind,
}

/// Handles `TimelineCmd::Reply`: answers `Queued`, or an error when nothing was queued.
pub(super) async fn reply(reg: &Registry, args: Reply, ctx: &CoreCtx) {
    let Reply {
        request,
        room,
        to,
        body,
        format,
        kind,
    } = args;
    if body.trim().is_empty() {
        return reject(ctx, request, blank_body());
    }
    let to = match parse_event_id(&to) {
        Ok(to) => to,
        Err(kind) => return reject(ctx, request, kind),
    };
    // A reply always goes to the live timeline, as a message does.
    let result = match registry::live_for_send(reg, ctx, &room).await {
        Ok((timeline, returned_to_live)) => {
            if returned_to_live {
                ctx.emit(Event::Timeline(TimelineEvt::ReturnedToLive {
                    room: room.clone(),
                }));
            }
            timeline
                .send_reply(compose::build(&body, format, kind, &[]), to)
                .await
                .map(|_handle| ())
                .map_err(TimelineError::from)
        }
        Err(err) => Err(err),
    };
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(err) => fail(ctx, request, err),
    }
}

/// Handles `TimelineCmd::Edit`: answers `Done`.
pub(super) async fn edit(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    key: EventKey,
    body: String,
    format: TextFormat,
    ctx: &CoreCtx,
) {
    if body.trim().is_empty() {
        return reject(ctx, request, blank_body());
    }
    let target = match item_id(&key) {
        Ok(target) => target,
        Err(kind) => return reject(ctx, request, kind),
    };
    let result = match registry::timeline_of_item(reg, ctx, &room, &target).await {
        Ok(timeline) => edit_item(&timeline, &target, &body, format).await,
        Err(err) => Err(err),
    };
    done(ctx, request, result);
}

/// Handles `TimelineCmd::Redact`: answers `Done`.
pub(super) async fn redact(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    key: EventKey,
    reason: Option<String>,
    ctx: &CoreCtx,
) {
    let target = match item_id(&key) {
        Ok(target) => target,
        Err(kind) => return reject(ctx, request, kind),
    };
    let result = match registry::timeline_of_item(reg, ctx, &room, &target).await {
        Ok(timeline) => timeline
            .redact(&target, reason.as_deref())
            .await
            .map_err(TimelineError::from),
        Err(err) => Err(err),
    };
    done(ctx, request, result);
}

/// Handles `TimelineCmd::FetchEditHistory`: answers `EditHistory`, oldest first.
pub(super) async fn history(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    event: EventId,
    ctx: &CoreCtx,
) {
    let event_id = match parse_event_id(&event) {
        Ok(event_id) => event_id,
        Err(kind) => return reject(ctx, request, kind),
    };
    let target = TimelineEventItemId::EventId(event_id.clone());
    let result = match registry::timeline_of_item(reg, ctx, &room, &target).await {
        Ok(timeline) => timeline
            .edit_revisions(&event_id)
            .await
            .map_err(TimelineError::from),
        Err(err) => Err(err),
    };
    let own_user = ctx
        .client()
        .and_then(|client| client.user_id().map(ToOwned::to_owned));
    match result {
        Ok(revisions) => ctx.emit(Event::Timeline(TimelineEvt::EditHistory {
            request,
            event,
            revisions: revisions
                .iter()
                .filter_map(|revision| revision_to_vm(revision, own_user.as_deref()))
                .collect(),
        })),
        Err(err) => fail(ctx, request, err),
    }
}

/// Replaces the text of `target` with `body`, keeping its kind (an emote stays an emote).
async fn edit_item(
    timeline: &Timeline,
    target: &TimelineEventItemId,
    body: &str,
    format: TextFormat,
) -> Result<(), TimelineError> {
    let kind = original_kind(timeline, target).await;
    let content = EditedContent::RoomMessage(compose::build(body, format, kind, &[]));
    timeline.edit(target, content).await?;
    Ok(())
}

/// The kind of the message `target`. Text when the item is not in the timeline or is not
/// a message.
async fn original_kind(timeline: &Timeline, target: &TimelineEventItemId) -> TextKind {
    let rows = timeline.items().await;
    rows.iter()
        .filter_map(|row| row.as_event())
        .find(|event| event.identifier() == *target)
        .and_then(|event| event.content().as_message())
        .map_or(TextKind::Text, |message| match message.msgtype() {
            MessageType::Emote(_) => TextKind::Emote,
            MessageType::Notice(_) => TextKind::Notice,
            _ => TextKind::Text,
        })
}

/// An SDK revision as the contract shows it. A version that is not a message (the original
/// once redacted) has no text to show, so it is left out, as is a message without a
/// timestamp: its position in the history cannot be shown.
fn revision_to_vm(revision: &SdkRevision, own_user: Option<&SdkUserId>) -> Option<EditRevision> {
    let TimelineContent::Message(message) = item::content_to_vm_for(&revision.content, own_user)
    else {
        return None;
    };
    let Some(timestamp) = revision.timestamp.as_ref() else {
        tracing::warn!("edit revision without a timestamp left out of the history");
        return None;
    };
    Some(EditRevision {
        body: message.body,
        formatted_html: message.formatted_html,
        mentions_room: message.mentions_room,
        timestamp_ms: u64::from(timestamp.0),
    })
}

/// The SDK form of `id`, or the error to report for a malformed one.
fn parse_event_id(id: &EventId) -> Result<OwnedEventId, ErrorKind> {
    <&SdkEventId>::try_from(id.as_str())
        .map(ToOwned::to_owned)
        .map_err(|_| ErrorKind::Other("invalid event id".to_owned()))
}

fn blank_body() -> ErrorKind {
    ErrorKind::Other("empty message".to_owned())
}

/// Answers a command that is refused before it reaches the timeline.
fn reject(ctx: &CoreCtx, request: RequestId, kind: ErrorKind) {
    ctx.error(Area::Timeline, Some(request), kind);
}

/// Answers `Done`, or the error of a command that changes the timeline.
fn done(ctx: &CoreCtx, request: RequestId, result: Result<(), TimelineError>) {
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Done { request })),
        Err(err) => fail(ctx, request, err),
    }
}

/// Answers a failed command with the kind the UI shows for it.
fn fail(ctx: &CoreCtx, request: RequestId, err: TimelineError) {
    tracing::warn!(error = %err, "timeline edit command failed");
    reject(ctx, request, kind_of(&err));
}

/// The kind of `err`. The SDK reports a target that is no longer in the timeline with one
/// of two errors, depending on the command: both are `NotFound`.
fn kind_of(err: &TimelineError) -> ErrorKind {
    match err {
        TimelineError::Timeline(SdkError::EventNotInTimeline(_))
        | TimelineError::Timeline(SdkError::RedactError(RedactError::ItemNotFound(_))) => {
            ErrorKind::NotFound
        }
        _ => err.kind(),
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{UserId as SdkUserId, event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::timeline::{EventItem, TimelineItemKind};
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A logged-in client that has joined `ROOM`.
    async fn logged_in_room() -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        (server, client)
    }

    /// A core context holding `client`, with a temporary data directory.
    fn context(client: &Client) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    /// Syncs `events` into `ROOM`. Each call answers with its own batch, once. Every batch
    /// has a new token: a sync that repeats the last one is taken for a replay.
    async fn sync_events(server: &MatrixMockServer, client: &Client, events: Value) {
        static BATCH: AtomicU64 = AtomicU64::new(10);
        let batch = BATCH.fetch_add(1, Ordering::Relaxed);
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": format!("s{batch}"),
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": events, "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] }
                } } }
            })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    fn message(id: &str, sender: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// A message of `msgtype` (`m.emote`, `m.notice`…) whose text is `body`.
    fn typed_message(id: &str, sender: &str, msgtype: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": msgtype, "body": body },
        })
    }

    /// An edit of `target` whose new text is `body`.
    fn edit_of(id: &str, sender: &str, target: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_001_000u64,
            "content": {
                "msgtype": "m.text",
                "body": format!("* {body}"),
                "m.new_content": { "msgtype": "m.text", "body": body },
                "m.relates_to": { "rel_type": "m.replace", "event_id": target },
            },
        })
    }

    /// The row of `key` in `timeline`, as the contract shows it.
    async fn find_event(timeline: &Timeline, own: &SdkUserId, key: &EventKey) -> Option<EventItem> {
        let rows = timeline.items().await;
        rows.iter()
            .find_map(|row| match item::to_vm(row, own).kind {
                TimelineItemKind::Event(event) if event.key == *key => Some(*event),
                _ => None,
            })
    }

    /// Follows the timeline until the row of `key` satisfies `ready`, within `TIMEOUT`.
    async fn wait_for(
        timeline: &Timeline,
        own: &SdkUserId,
        key: &EventKey,
        ready: impl Fn(&EventItem) -> bool,
    ) -> EventItem {
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if let Some(event) = find_event(timeline, own, key).await.filter(&ready) {
                    return event;
                }
                if diffs.next().await.is_none() {
                    panic!("the timeline stopped");
                }
            }
        })
        .await
        .expect("the row reaches the expected state in time")
    }

    /// The text of a message row.
    fn body_of(event: &EventItem) -> Option<&str> {
        match &event.content {
            TimelineContent::Message(message) => Some(message.body.as_str()),
            _ => None,
        }
    }

    #[tokio::test]
    async fn reply_sends_with_reply_relation() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        // The room is open while the target arrives, as in the app: its events are cached,
        // so the SDK does not fetch the replied-to event from the server.
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", "@alice:localhost", "question")]),
        )
        .await;
        wait_for(&timeline, &own, &key, |_| true).await;
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        let (sent, mock) = server
            .mock_room_send()
            .ok_with_capture(event_id!("$reply:localhost"), own.clone());
        mock.mount().await;
        let request = RequestId::next();

        reply(
            &reg,
            Reply {
                request,
                room: room.clone(),
                to: EventId::from("$orig:localhost"),
                body: "answer".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
            },
            &ctx,
        )
        .await;

        let answer = await_event(&mut rx, TIMEOUT, |evt| match evt {
            Event::Timeline(TimelineEvt::Queued { request: got, .. }) => *got == request,
            Event::Error {
                request: Some(got), ..
            } => *got == request,
            _ => false,
        })
        .await;
        assert!(
            matches!(answer, Some(Event::Timeline(TimelineEvt::Queued { .. }))),
            "the reply was not queued: {answer:?}"
        );
        let event = tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("the reply is sent in time")
            .expect("the reply reached the server");
        let event = serde_json::to_value(&event).expect("the event serialises");
        assert_eq!(event["content"]["body"], "answer");
        assert_eq!(
            event["content"]["m.relates_to"]["m.in_reply_to"]["event_id"],
            "$orig:localhost"
        );
    }

    #[tokio::test]
    async fn edit_replaces_body_of_own_message() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        // The timeline is built first, so the synced message arrives as a diff.
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "first")]),
        )
        .await;
        wait_for(&timeline, &own, &key, |_| true).await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .ok(event_id!("$edit:localhost"))
            .mount()
            .await;
        let request = RequestId::next();

        edit(
            &reg,
            request,
            room.clone(),
            key.clone(),
            "second".to_owned(),
            TextFormat::Plain,
            &ctx,
        )
        .await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { request: got }) if *got == request)
        })
        .await;
        assert!(done.is_some(), "the edit was not answered with Done");
        // The server echoes the edit; the timeline applies it to the original row.
        sync_events(
            &server,
            &client,
            json!([edit_of(
                "$edit:localhost",
                own.as_str(),
                "$orig:localhost",
                "second"
            )]),
        )
        .await;
        let edited = wait_for(&timeline, &own, &key, |event| {
            body_of(event) == Some("second")
        })
        .await;
        assert!(edited.edited, "the row is not marked as edited");
        // The local echo already shows the edit on the row, but only the server's echo adds
        // the revision to the history: this proves the remote edit was applied.
        let revisions = timeline
            .edit_revisions(event_id!("$orig:localhost"))
            .await
            .expect("the edit history is readable");
        let bodies: Vec<String> = revisions
            .iter()
            .filter_map(|revision| revision_to_vm(revision, Some(&*own)))
            .map(|rev| rev.body)
            .collect();
        assert_eq!(bodies, ["first", "second"]);
    }

    #[tokio::test]
    async fn redact_marks_event_redacted() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "oops")]),
        )
        .await;
        wait_for(&timeline, &own, &key, |_| true).await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_redact()
            .ok(event_id!("$redaction:localhost"))
            .mount()
            .await;
        let request = RequestId::next();

        redact(
            &reg,
            request,
            room.clone(),
            key.clone(),
            Some("spam".to_owned()),
            &ctx,
        )
        .await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { request: got }) if *got == request)
        })
        .await;
        assert!(done.is_some(), "the redaction was not answered with Done");
        let pending = wait_for(&timeline, &own, &key, |event| event.redaction_pending).await;
        assert!(
            pending.redaction_pending,
            "our redaction is pending before the sync"
        );
        sync_events(
            &server,
            &client,
            json!([{
                "type": "m.room.redaction",
                "event_id": "$redaction:localhost",
                "sender": own.as_str(),
                "origin_server_ts": 1_700_000_002_000u64,
                "redacts": "$orig:localhost",
                "content": {},
            }]),
        )
        .await;
        let redacted = wait_for(&timeline, &own, &key, |event| {
            matches!(event.content, TimelineContent::Redacted) && !event.redaction_pending
        })
        .await;
        assert!(matches!(redacted.content, TimelineContent::Redacted));
        assert!(
            !redacted.redaction_pending,
            "the remote echo confirms the redaction"
        );
    }

    #[tokio::test]
    async fn redact_own_reply_marks_it_redacted() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$reply:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let reply = json!({
            "type": "m.room.message",
            "event_id": "$reply:localhost",
            "sender": own.as_str(),
            "origin_server_ts": 1_700_000_001_000u64,
            "content": {
                "msgtype": "m.text",
                "body": "answer",
                "m.relates_to": { "m.in_reply_to": { "event_id": "$orig:localhost" } },
            },
        });
        sync_events(
            &server,
            &client,
            json!([message("$orig:localhost", own.as_str(), "question"), reply]),
        )
        .await;
        wait_for(&timeline, &own, &key, |_| true).await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_redact()
            .ok(event_id!("$redaction:localhost"))
            .mount()
            .await;
        let request = RequestId::next();
        redact(&reg, request, room.clone(), key.clone(), None, &ctx).await;
        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { request: got }) if *got == request)
        })
        .await;
        assert!(done.is_some(), "the redaction was not answered with Done");
        sync_events(
            &server,
            &client,
            json!([{
                "type": "m.room.redaction",
                "event_id": "$redaction:localhost",
                "sender": own.as_str(),
                "origin_server_ts": 1_700_000_002_000u64,
                "redacts": "$reply:localhost",
                "content": {},
            }]),
        )
        .await;
        let redacted = wait_for(&timeline, &own, &key, |event| {
            matches!(event.content, TimelineContent::Redacted) && !event.redaction_pending
        })
        .await;
        assert!(matches!(redacted.content, TimelineContent::Redacted));
    }

    #[tokio::test]
    async fn edit_history_lists_revisions() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        // The room is open while its events arrive, so their revisions are cached.
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([
                message("$orig:localhost", own.as_str(), "first"),
                edit_of(
                    "$edit1:localhost",
                    own.as_str(),
                    "$orig:localhost",
                    "second"
                ),
                edit_of("$edit2:localhost", own.as_str(), "$orig:localhost", "third"),
            ]),
        )
        .await;
        wait_for(&timeline, &own, &key, |event| {
            body_of(event) == Some("third")
        })
        .await;
        let request = RequestId::next();

        history(
            &reg,
            request,
            RoomId::from(ROOM),
            EventId::from("$orig:localhost"),
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::EditHistory { request: got, .. }) if *got == request)
        })
        .await;
        let Some(Event::Timeline(TimelineEvt::EditHistory { revisions, .. })) = got else {
            panic!("no edit history: {got:?}");
        };
        let bodies: Vec<&str> = revisions.iter().map(|rev| rev.body.as_str()).collect();
        assert_eq!(bodies, ["first", "second", "third"]);
    }

    /// Edits an own message of `msgtype` and checks the edit is sent with the same msgtype,
    /// at the top level and in `m.new_content`.
    async fn assert_edit_keeps_msgtype(msgtype: &str, body: &str) {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$orig:localhost"));
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        sync_events(
            &server,
            &client,
            json!([typed_message(
                "$orig:localhost",
                own.as_str(),
                msgtype,
                body
            )]),
        )
        .await;
        wait_for(&timeline, &own, &key, |_| true).await;
        server.mock_room_state_encryption().plain().mount().await;
        let (sent, mock) = server
            .mock_room_send()
            .ok_with_capture(event_id!("$edit:localhost"), own.clone());
        mock.mount().await;
        let request = RequestId::next();

        edit(
            &reg,
            request,
            room.clone(),
            key.clone(),
            "changed".to_owned(),
            TextFormat::Plain,
            &ctx,
        )
        .await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { request: got }) if *got == request)
        })
        .await;
        assert!(done.is_some(), "the edit was not answered with Done");
        let event = tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("the edit is sent in time")
            .expect("the edit reached the server");
        let event = serde_json::to_value(&event).expect("the event serialises");
        assert_eq!(event["content"]["msgtype"], msgtype);
        assert_eq!(event["content"]["m.new_content"]["msgtype"], msgtype);
        assert_eq!(event["content"]["m.new_content"]["body"], "changed");
    }

    #[tokio::test]
    async fn redact_of_unknown_event_is_not_found() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let request = RequestId::next();
        // The room is open, but the event is not in its timeline.
        registry::current(&reg, &ctx, &room).await.unwrap();

        redact(
            &reg,
            request,
            room.clone(),
            EventKey::Remote(EventId::from("$unknown:localhost")),
            None,
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Timeline,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::NotFound,
            })
        );
    }

    #[tokio::test]
    async fn edit_keeps_emote_msgtype() {
        assert_edit_keeps_msgtype("m.emote", "waves").await;
    }

    #[tokio::test]
    async fn edit_keeps_notice_msgtype() {
        assert_edit_keeps_msgtype("m.notice", "maintenance tonight").await;
    }

    /// The root of the thread of the tests below.
    const THREAD_ROOT: &str = "$root:localhost";

    /// A reply `id` by `sender` in the thread of `THREAD_ROOT`, as the server returns it.
    fn thread_reply(id: &str, sender: &str, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": 1_700_000_000_001u64,
            "content": {
                "msgtype": "m.text",
                "body": body,
                "m.relates_to": {
                    "rel_type": "m.thread",
                    "event_id": THREAD_ROOT,
                    "is_falling_back": true,
                    "m.in_reply_to": { "event_id": THREAD_ROOT },
                },
            },
        })
    }

    /// Serves the root of the thread and `reply` as its only reply, for any room.
    async fn mount_thread_with_reply(server: &MatrixMockServer, reply: Value) {
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(message(
                THREAD_ROOT,
                "@alice:localhost",
                "root",
            )))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"/_matrix/client/v1/rooms/[^/]+/relations/[^/]+(/m\.thread)?$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chunk": [reply],
                "prev_batch": null,
            })))
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn edit_of_thread_reply_is_sent() {
        let (server, client) = logged_in_room().await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let key = EventKey::Remote(EventId::from("$reply:localhost"));
        mount_thread_with_reply(
            &server,
            thread_reply("$reply:localhost", own.as_str(), "first"),
        )
        .await;
        // Opening the thread loads its reply, as the thread view does.
        let request = RequestId::next();
        registry::paginate_thread(
            &reg,
            request,
            room.clone(),
            EventId::from(THREAD_ROOT),
            20,
            &ctx,
        )
        .await;
        let paged = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
                || matches!(evt, Event::Error { request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(
            matches!(paged, Some(Event::Timeline(TimelineEvt::Paginated { .. }))),
            "no Paginated event: {paged:?}"
        );
        let thread = registry::thread(&reg, &ctx, &room, &EventId::from(THREAD_ROOT))
            .await
            .unwrap();
        wait_for(&thread, &own, &key, |_| true).await;
        // The main timeline hides thread replies: the reply is only in the thread.
        let main = registry::current(&reg, &ctx, &room).await.unwrap();
        assert!(find_event(&main, &own, &key).await.is_none());
        server.mock_room_state_encryption().plain().mount().await;
        let (sent, mock) = server
            .mock_room_send()
            .ok_with_capture(event_id!("$edit:localhost"), own.clone());
        mock.mount().await;
        let request = RequestId::next();

        edit(
            &reg,
            request,
            room.clone(),
            key,
            "second".to_owned(),
            TextFormat::Plain,
            &ctx,
        )
        .await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { request: got }) if *got == request)
        })
        .await;
        assert!(done.is_some(), "the edit of a thread reply was not Done");
        let event = tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("the edit is sent in time")
            .expect("the edit reached the server");
        let event = serde_json::to_value(&event).expect("the event serialises");
        assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.replace");
        assert_eq!(
            event["content"]["m.relates_to"]["event_id"],
            "$reply:localhost"
        );
        assert_eq!(event["content"]["m.new_content"]["body"], "second");
    }

    #[tokio::test]
    async fn blank_reply_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        reply(
            &Registry::default(),
            Reply {
                request,
                room: RoomId::from(ROOM),
                to: EventId::from("$orig:localhost"),
                body: "  \n\t".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
            },
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Timeline,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Other("empty message".to_owned()),
            })
        );
        assert!(rx.try_recv().is_err(), "nothing else must be emitted");
    }

    #[tokio::test]
    async fn invalid_event_id_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        reply(
            &Registry::default(),
            Reply {
                request,
                room: RoomId::from(ROOM),
                to: EventId::from("not-an-event-id"),
                body: "hello".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
            },
            &ctx,
        )
        .await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(
                evt,
                Event::Error {
                    area: Area::Timeline,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Timeline,
                request: Some(request),
                kind: ErrorKind::Other("invalid event id".to_owned()),
            })
        );
        assert!(rx.try_recv().is_err(), "nothing else must be emitted");
    }
}
