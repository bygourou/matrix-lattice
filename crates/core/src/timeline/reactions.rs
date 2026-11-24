//! Reactions (W3.4): adds the logged-in user's reaction to an event, or removes it when it is
//! already there.

use matrix_sdk_ui::timeline::TimelineEventItemId;

use crate::api::timeline::{EventKey, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::key::item_id;
use super::registry::{self, Registry};

/// Handles `TimelineCmd::ToggleReaction`: answers `ReactionToggled`, with `added` telling
/// whether the reaction was added or removed.
pub(super) async fn toggle(
    reg: &Registry,
    request: RequestId,
    room: RoomId,
    key: EventKey,
    reaction: String,
    ctx: &CoreCtx,
) {
    if reaction.trim().is_empty() {
        ctx.error(
            Area::Timeline,
            Some(request),
            ErrorKind::Other("empty reaction".to_owned()),
        );
        return;
    }
    let target = match item_id(&key) {
        Ok(target) => target,
        Err(kind) => {
            ctx.error(Area::Timeline, Some(request), kind);
            return;
        }
    };
    match toggle_once(reg, ctx, &room, &target, &reaction).await {
        Ok(added) => ctx.emit(Event::Timeline(TimelineEvt::ReactionToggled {
            request,
            added,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "toggle reaction failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

/// Toggles `reaction` on `target` in the timeline that holds it (a thread reply is not in the
/// main timeline). `true` when added.
async fn toggle_once(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    target: &TimelineEventItemId,
    reaction: &str,
) -> Result<bool, TimelineError> {
    let timeline = registry::timeline_of_item(reg, ctx, room, target).await?;
    Ok(timeline.toggle_reaction(target, reaction).await?)
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{UserId as SdkUserId, event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::{EventSendState, Timeline};
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::item::to_vm;
    use super::*;
    use crate::api::timeline::{ReactionGroup, TimelineItemKind};
    use crate::api::{EventId, UserId};
    use crate::test_util::{self, await_event};

    /// Upper bound for any wait in these tests. A passing test never comes close.
    const TIMEOUT: Duration = Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";
    /// The message the reactions go on.
    const TEXT: &str = "$text:localhost";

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

    /// Syncs one message from alice, `TEXT`, into `ROOM`.
    async fn sync_message(server: &MatrixMockServer, client: &Client) {
        let message: Value = json!({
            "type": "m.room.message",
            "event_id": TEXT,
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": "react to me" },
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s2",
                "rooms": { "join": { ROOM: {
                    "timeline": { "events": [message], "limited": false, "prev_batch": "t1" },
                    "state": { "events": [] }
                } } }
            })))
            .mount(server.server())
            .await;
        client
            .sync_once(Default::default())
            .await
            .expect("sync succeeds");
    }

    /// The answer to `request` (`ReactionToggled` or an error), within `TIMEOUT`.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Event {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Timeline(TimelineEvt::ReactionToggled { request: got, .. }) => *got == request,
            Event::Error {
                request: Some(got), ..
            } => *got == request,
            _ => false,
        })
        .await
        .expect("the request is answered")
    }

    /// Whether the logged-in user's reaction `👍` on `TEXT` is `present`, and no longer
    /// waiting to be sent.
    async fn settled(timeline: &Timeline, own: &SdkUserId, present: bool) -> bool {
        let items = timeline.items().await;
        let Some(event) = items
            .iter()
            .filter_map(|item| item.as_event())
            .find(|event| event.event_id() == Some(event_id!("$text:localhost")))
        else {
            return false;
        };
        let mine = event
            .content()
            .reactions()
            .and_then(|reactions| reactions.get("👍"))
            .and_then(|by_sender| by_sender.get(own));
        match mine {
            None => !present,
            Some(info) => {
                present && !matches!(info.send_state, Some(EventSendState::NotSentYet { .. }))
            }
        }
    }

    /// Waits until `settled` holds: the reaction's send has finished, or it is gone.
    async fn wait_until(timeline: &Arc<Timeline>, own: &SdkUserId, present: bool) {
        let (_, diffs) = Box::pin(timeline.subscribe()).await;
        let mut diffs = pin!(diffs);
        let settled_in_time = tokio::time::timeout(TIMEOUT, async {
            loop {
                if settled(timeline, own, present).await {
                    return true;
                }
                if diffs.next().await.is_none() {
                    return false;
                }
            }
        })
        .await;
        assert_eq!(settled_in_time, Ok(true), "the reaction did not settle");
    }

    /// The reactions of `TEXT` as the list shows them.
    async fn reactions_of(timeline: &Timeline, own: &SdkUserId) -> Vec<ReactionGroup> {
        let items = timeline.items().await;
        items
            .iter()
            .find_map(|item| match to_vm(item, own).kind {
                TimelineItemKind::Event(event)
                    if event.key == EventKey::Remote(EventId::from(TEXT)) =>
                {
                    Some(event.reactions)
                }
                _ => None,
            })
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn toggle_adds_then_removes_reaction() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let own = client.user_id().expect("logged in").to_owned();
        // The timeline is built before the sync: events synced earlier never reach it.
        let timeline = registry::current(&reg, &ctx, &room)
            .await
            .expect("timeline builds");
        sync_message(&server, &client).await;
        // The reaction goes through the send queue, which first reads the room's
        // encryption state; an unencrypted room answers 404.
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .ok(event_id!("$reaction:localhost"))
            .expect(1)
            .mount()
            .await;
        server
            .mock_room_redact()
            .ok(event_id!("$redaction:localhost"))
            .expect(1)
            .mount()
            .await;
        let key = EventKey::Remote(EventId::from(TEXT));
        let mine = vec![ReactionGroup {
            key: "👍".to_owned(),
            senders: vec![UserId::from(own.as_str())],
            reacted_by_me: true,
        }];

        let request = RequestId::next();
        toggle(
            &reg,
            request,
            room.clone(),
            key.clone(),
            "👍".to_owned(),
            &ctx,
        )
        .await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Event::Timeline(TimelineEvt::ReactionToggled {
                request,
                added: true
            })
        );
        wait_until(&timeline, &own, true).await;
        assert_eq!(reactions_of(&timeline, &own).await, mine);

        let request = RequestId::next();
        toggle(&reg, request, room.clone(), key, "👍".to_owned(), &ctx).await;
        assert_eq!(
            answer_of(&mut rx, request).await,
            Event::Timeline(TimelineEvt::ReactionToggled {
                request,
                added: false
            })
        );
        wait_until(&timeline, &own, false).await;
        assert!(reactions_of(&timeline, &own).await.is_empty());
    }

    /// The root of the thread of the test below.
    const THREAD_ROOT: &str = "$root:localhost";

    /// Opens the thread of `THREAD_ROOT` in `ROOM`, holding one reply `TEXT` by `own`, and
    /// returns its timeline. The reply is not in the main timeline.
    async fn open_thread_with_own_reply(
        server: &MatrixMockServer,
        ctx: &CoreCtx,
        reg: &Registry,
        own: &str,
        rx: &mut broadcast::Receiver<Event>,
    ) -> Arc<Timeline> {
        let root: Value = json!({
            "type": "m.room.message",
            "event_id": THREAD_ROOT,
            "sender": "@alice:localhost",
            "origin_server_ts": 1_700_000_000_000u64,
            "content": { "msgtype": "m.text", "body": "root" },
        });
        let reply: Value = json!({
            "type": "m.room.message",
            "event_id": TEXT,
            "sender": own,
            "origin_server_ts": 1_700_000_000_001u64,
            "content": {
                "msgtype": "m.text",
                "body": "react to me",
                "m.relates_to": {
                    "rel_type": "m.thread",
                    "event_id": THREAD_ROOT,
                    "is_falling_back": true,
                    "m.in_reply_to": { "event_id": THREAD_ROOT },
                },
            },
        });
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/rooms/[^/]+/event/[^/]+$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(root))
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
        let request = RequestId::next();
        registry::paginate_thread(
            reg,
            request,
            RoomId::from(ROOM),
            EventId::from(THREAD_ROOT),
            20,
            ctx,
        )
        .await;
        let paged = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Paginated { request: got, .. }) if *got == request)
        })
        .await;
        assert!(paged.is_some(), "the thread did not load");
        registry::thread(reg, ctx, &RoomId::from(ROOM), &EventId::from(THREAD_ROOT))
            .await
            .expect("the thread timeline is open")
    }

    #[tokio::test]
    async fn toggle_on_thread_reply_reacts_in_thread() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let own = client.user_id().expect("logged in").to_owned();
        let thread = open_thread_with_own_reply(&server, &ctx, &reg, own.as_str(), &mut rx).await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .ok(event_id!("$reaction:localhost"))
            .expect(1)
            .mount()
            .await;
        let request = RequestId::next();

        toggle(
            &reg,
            request,
            RoomId::from(ROOM),
            EventKey::Remote(EventId::from(TEXT)),
            "👍".to_owned(),
            &ctx,
        )
        .await;

        assert_eq!(
            answer_of(&mut rx, request).await,
            Event::Timeline(TimelineEvt::ReactionToggled {
                request,
                added: true
            })
        );
        wait_until(&thread, &own, true).await;
        let mine = vec![ReactionGroup {
            key: "👍".to_owned(),
            senders: vec![UserId::from(own.as_str())],
            reacted_by_me: true,
        }];
        assert_eq!(reactions_of(&thread, &own).await, mine);
    }

    #[tokio::test]
    async fn toggle_on_unknown_event_reports_error() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let reg = Registry::default();
        let request = RequestId::next();

        toggle(
            &reg,
            request,
            RoomId::from(ROOM),
            EventKey::Remote(EventId::from("$unknown:localhost")),
            "👍".to_owned(),
            &ctx,
        )
        .await;

        let Event::Error { kind, .. } = answer_of(&mut rx, request).await else {
            panic!("expected an error answer");
        };
        assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
    }

    #[tokio::test]
    async fn empty_reaction_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);

        // Blank keys (empty, spaces, tabs, newlines) are all refused the same way.
        for reaction in ["", "   ", "\t\n"] {
            let request = RequestId::next();
            toggle(
                &Registry::default(),
                request,
                RoomId::from(ROOM),
                EventKey::Remote(EventId::from(TEXT)),
                reaction.to_owned(),
                &ctx,
            )
            .await;

            let got = await_event(&mut rx, TIMEOUT, |evt| matches!(evt, Event::Error { .. })).await;
            assert_eq!(
                got,
                Some(Event::Error {
                    area: Area::Timeline,
                    request: Some(request),
                    kind: ErrorKind::Other("empty reaction".to_owned()),
                }),
                "reaction {reaction:?}"
            );
        }
        assert!(rx.try_recv().is_err(), "nothing else must be emitted");
    }
}
