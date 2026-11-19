//! Sending into a thread (W6 task 6.8): the `m.thread` relation, and the local echo in the
//! thread's list.

use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk_ui::timeline::Timeline;

use crate::api::timeline::{Emoticon, TextFormat, TextKind, TimelineEvt};
use crate::api::{Area, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::registry::{self, Failure, Registry};
use super::{TimelineError, compose};

/// The fields of `TimelineCmd::SendThreadText`.
pub(super) struct ThreadText {
    pub request: RequestId,
    pub room: RoomId,
    pub root: EventId,
    pub body: String,
    pub format: TextFormat,
    pub kind: TextKind,
    pub in_reply_to: Option<EventId>,
    pub emoticons: Vec<Emoticon>,
}

/// Handles `TimelineCmd::SendThreadText`: answers `Queued`, or an error when nothing was
/// queued.
pub(super) async fn send(reg: &Registry, args: ThreadText, ctx: &CoreCtx) {
    let ThreadText {
        request,
        room,
        root,
        body,
        format,
        kind,
        in_reply_to,
        emoticons,
    } = args;
    if body.trim().is_empty() {
        ctx.error(
            Area::Timeline,
            Some(request),
            TimelineError::EmptyMessage.kind(),
        );
        return;
    }
    let in_reply_to = match in_reply_to.as_ref().map(registry::parse_event).transpose() {
        Ok(id) => id,
        Err(failure) => {
            ctx.error(Area::Timeline, Some(request), failure.kind());
            return;
        }
    };
    let result = match registry::thread(reg, ctx, &room, &root).await {
        Ok(timeline) => queue(&timeline, &body, format, kind, in_reply_to, &emoticons)
            .await
            .map_err(Failure::from),
        Err(failure) => Err(failure),
    };
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(failure) => {
            tracing::warn!(error = ?failure, "send into thread failed");
            ctx.error(Area::Timeline, Some(request), failure.kind());
        }
    }
}

/// Queues the text in the thread's `timeline`. Without `in_reply_to` the SDK infers the
/// fallback reply, which makes the message part of the thread; with it, the message
/// replies to that event inside the thread.
async fn queue(
    timeline: &Timeline,
    body: &str,
    format: TextFormat,
    kind: TextKind,
    in_reply_to: Option<OwnedEventId>,
    emoticons: &[Emoticon],
) -> Result<(), TimelineError> {
    let content = compose::build(body, format, kind, emoticons);
    match in_reply_to {
        Some(to) => timeline
            .send_reply(content, to)
            .await
            .map(|_handle| ())
            .map_err(TimelineError::from),
        None => timeline
            .send(AnyMessageLikeEventContent::RoomMessage(
                content.with_relation(None),
            ))
            .await
            .map(|_handle| ())
            .map_err(TimelineError::from),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";
    const ROOT: &str = "$root:localhost";

    /// A core context on `client`, with a temporary data directory.
    fn context(
        client: &matrix_sdk::Client,
    ) -> (tempfile::TempDir, CoreCtx, broadcast::Receiver<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));
        (dir, ctx, rx)
    }

    #[tokio::test]
    async fn thread_text_carries_thread_relation() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        let own = client.user_id().unwrap().to_owned();
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        // The root is fetched for the fallback reply: the thread has no event yet.
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type": "m.room.message",
                "event_id": ROOT,
                "sender": "@alice:localhost",
                "origin_server_ts": 1_700_000_000_000u64,
                "content": { "msgtype": "m.text", "body": "root" },
            })))
            .mount(server.server())
            .await;
        let (sent, mock) = server
            .mock_room_send()
            .ok_with_capture(event_id!("$reply:localhost"), own.clone());
        mock.mount().await;
        let request = RequestId::next();

        send(
            &reg,
            ThreadText {
                request,
                room: RoomId::from(ROOM),
                root: EventId::from(ROOT),
                body: "in the thread".to_owned(),
                format: TextFormat::Plain,
                kind: TextKind::Text,
                in_reply_to: None,
                emoticons: Vec::new(),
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
            "the message was not queued: {answer:?}"
        );
        let event = tokio::time::timeout(TIMEOUT, sent)
            .await
            .expect("the message is sent in time")
            .expect("the message reached the server");
        let event = serde_json::to_value(&event).expect("the event serialises");
        assert_eq!(event["content"]["body"], "in the thread");
        assert_eq!(event["content"]["m.relates_to"]["rel_type"], "m.thread");
        assert_eq!(event["content"]["m.relates_to"]["event_id"], ROOT);
    }

    #[tokio::test]
    async fn blank_thread_text_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        send(
            &Registry::default(),
            ThreadText {
                request,
                room: RoomId::from(ROOM),
                root: EventId::from(ROOT),
                body: " \n\t".to_owned(),
                format: TextFormat::Markdown,
                kind: TextKind::Text,
                in_reply_to: None,
                emoticons: Vec::new(),
            },
            &ctx,
        )
        .await;

        let got = await_event(
            &mut rx,
            TIMEOUT,
            |evt| matches!(evt, Event::Error { request: Some(got), .. } if *got == request),
        )
        .await;
        assert!(
            matches!(
                got,
                Some(Event::Error {
                    kind: ErrorKind::Other(ref msg),
                    ..
                }) if msg == "empty message"
            ),
            "{got:?}"
        );
    }
}
