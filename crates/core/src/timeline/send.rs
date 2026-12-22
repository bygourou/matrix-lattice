//! Sending messages (W3.2a).

use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::events::{AnyMessageLikeEventContent, Mentions};
use matrix_sdk_ui::timeline::Timeline;

use crate::api::timeline::{Emoticon, TextFormat, TextKind, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::{TimelineError, compose, registry};

/// The fields of `TimelineCmd::SendText`.
pub(super) struct NewText {
    pub request: RequestId,
    pub room: RoomId,
    pub body: String,
    pub format: TextFormat,
    pub kind: TextKind,
    pub emoticons: Vec<Emoticon>,
    pub mentions_room: bool,
}

/// The content of a queued text: [`compose::text_content`], with `m.mentions.room` set when the
/// composer's `@room` pill is in the text.
fn content_of(
    body: &str,
    format: TextFormat,
    kind: TextKind,
    emoticons: &[Emoticon],
    mentions_room: bool,
) -> RoomMessageEventContent {
    let mut content = compose::text_content(body, format, kind, emoticons);
    if mentions_room {
        content.mentions.get_or_insert_with(Mentions::new).room = true;
    }
    content
}

/// Queues a text, emote or notice in `timeline`: the local echo appears at once, the
/// send goes on in the background.
async fn send_text(
    timeline: &Timeline,
    body: &str,
    format: TextFormat,
    kind: TextKind,
    emoticons: &[Emoticon],
    mentions_room: bool,
) -> Result<(), TimelineError> {
    let content = content_of(body, format, kind, emoticons, mentions_room);
    timeline
        .send(AnyMessageLikeEventContent::RoomMessage(content))
        .await?;
    Ok(())
}

/// Handles `TimelineCmd::SendText`: answers `Queued`, or an error when nothing was queued.
pub(super) async fn handle(reg: &registry::Registry, text: NewText, ctx: &CoreCtx) {
    let NewText {
        request,
        room,
        body,
        format,
        kind,
        emoticons,
        mentions_room,
    } = text;
    if body.trim().is_empty() {
        ctx.error(
            Area::Timeline,
            Some(request),
            ErrorKind::Other("empty message".to_owned()),
        );
        return;
    }
    // A message always goes to the live timeline, even while the room is focused on an
    // older event.
    let result = match registry::live_for_send(reg, ctx, &room).await {
        Ok((timeline, returned_to_live)) => {
            if returned_to_live {
                ctx.emit(Event::Timeline(TimelineEvt::ReturnedToLive {
                    room: room.clone(),
                }));
            }
            send_text(&timeline, &body, format, kind, &emoticons, mentions_room).await
        }
        Err(err) => Err(err),
    };
    match result {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(err) => {
            tracing::warn!(error = %err, "send text failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::{EventSendState, RoomExt, TimelineItem};
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    /// The send state of every local echo in `items`.
    fn local_send_states(items: &[std::sync::Arc<TimelineItem>]) -> Vec<EventSendState> {
        items
            .iter()
            .filter_map(|item| item.as_event()?.send_state().cloned())
            .collect()
    }

    #[tokio::test]
    async fn send_text_creates_local_echo_then_sent() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;
        let timeline = room.timeline().await.unwrap();
        // The room is not encrypted: the send queue asks for its encryption state first.
        server.mock_room_state_encryption().plain().mount().await;
        // The answer is delayed so the local echo is still pending when we look.
        server
            .mock_room_send()
            .with_delay(Duration::from_millis(300))
            .ok(event_id!("$sent:localhost"))
            .expect(1)
            .mount()
            .await;
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);

        send_text(
            &timeline,
            "hello",
            TextFormat::Plain,
            TextKind::Text,
            &[],
            false,
        )
        .await
        .unwrap();

        // The local echo reaches the timeline in the background: follow the diffs.
        let mut pending_seen = false;
        let sent = tokio::time::timeout(Duration::from_secs(5), async {
            while diffs.next().await.is_some() {
                let items: Vec<_> = timeline.items().await.iter().cloned().collect();
                match local_send_states(&items).as_slice() {
                    [EventSendState::NotSentYet { .. }] => pending_seen = true,
                    [EventSendState::Sent { event_id }] => return Some(event_id.clone()),
                    _ => {}
                }
            }
            None
        })
        .await;
        assert!(pending_seen, "the local echo was never pending");
        assert_eq!(sent.unwrap(), Some(event_id!("$sent:localhost").to_owned()));
    }

    #[test]
    fn room_mention_sets_m_mentions_room() {
        let with = content_of("hi @room", TextFormat::Plain, TextKind::Text, &[], true);
        assert!(with.mentions.is_some_and(|mentions| mentions.room));
        let without = content_of("hi", TextFormat::Plain, TextKind::Text, &[], false);
        assert!(without.mentions.is_none());
    }

    #[tokio::test]
    async fn empty_body_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        let text = NewText {
            request,
            room: RoomId::from("!room:example.org"),
            body: "  \n\t".to_owned(),
            format: TextFormat::Markdown,
            kind: TextKind::Text,
            emoticons: Vec::new(),
            mentions_room: false,
        };
        handle(&registry::Registry::default(), text, &ctx).await;

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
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
}
