//! Composer drafts of a room or a thread, kept in the SDK state store (W11 F19a).

use matrix_sdk::ruma::{OwnedEventId, RoomId as SdkRoomId};
use matrix_sdk::{Client, ComposerDraft, ComposerDraftType, Room};

use crate::api::timeline::{Draft, DraftKind, TimelineEvt};
use crate::api::{Area, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;

/// Handles `TimelineCmd::SaveDraft`: no answer. A `None` draft, or a new message without
/// text, clears the stored draft. Failures are logged only.
pub(super) async fn save(
    room: RoomId,
    thread: Option<EventId>,
    draft: Option<Draft>,
    ctx: &CoreCtx,
) {
    if let Err(err) = store(&room, thread.as_ref(), draft, ctx).await {
        tracing::warn!(error = %err, "save composer draft failed");
    }
}

/// Handles `TimelineCmd::LoadDraft`: answers `Draft`, with the stored draft or `None`.
pub(super) async fn load(request: RequestId, room: RoomId, thread: Option<EventId>, ctx: &CoreCtx) {
    match fetch(&room, thread.as_ref(), ctx).await {
        Ok(draft) => ctx.emit(Event::Timeline(TimelineEvt::Draft {
            request,
            room,
            thread,
            draft,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "load composer draft failed");
            ctx.error(Area::Timeline, Some(request), err.kind());
        }
    }
}

/// Stores `draft` for the room and thread, or clears the stored one.
async fn store(
    room: &RoomId,
    thread: Option<&EventId>,
    draft: Option<Draft>,
    ctx: &CoreCtx,
) -> Result<(), TimelineError> {
    let room = sdk_room(ctx, room)?;
    let thread = parse_thread(thread)?;
    match draft.filter(|draft| !is_empty(draft)) {
        Some(draft) => {
            room.save_composer_draft(from_vm(draft)?, thread.as_deref())
                .await?
        }
        None => room.clear_composer_draft(thread.as_deref()).await?,
    }
    Ok(())
}

/// Reads the stored draft of the room and thread.
async fn fetch(
    room: &RoomId,
    thread: Option<&EventId>,
    ctx: &CoreCtx,
) -> Result<Option<Draft>, TimelineError> {
    let room = sdk_room(ctx, room)?;
    let thread = parse_thread(thread)?;
    let draft = room.load_composer_draft(thread.as_deref()).await?;
    Ok(draft.and_then(to_vm))
}

/// A draft as the contract shows it, or `None` when there is nothing to restore (a new
/// message without text). Attachments are not kept in the contract.
fn to_vm(draft: ComposerDraft) -> Option<Draft> {
    let kind = match draft.draft_type {
        ComposerDraftType::NewMessage => DraftKind::NewMessage,
        ComposerDraftType::Reply { event_id } => DraftKind::Reply(EventId::from(event_id.as_str())),
        ComposerDraftType::Edit { event_id } => DraftKind::Edit(EventId::from(event_id.as_str())),
    };
    let draft = Draft {
        text: draft.plain_text,
        html: draft.html_text,
        kind,
    };
    (!is_empty(&draft)).then_some(draft)
}

/// The SDK form of `draft`. A draft has no attachments: the SDK ones are never written.
fn from_vm(draft: Draft) -> Result<ComposerDraft, TimelineError> {
    let draft_type = match draft.kind {
        DraftKind::NewMessage => ComposerDraftType::NewMessage,
        DraftKind::Reply(event) => ComposerDraftType::Reply {
            event_id: parse_event_id(&event)?,
        },
        DraftKind::Edit(event) => ComposerDraftType::Edit {
            event_id: parse_event_id(&event)?,
        },
    };
    Ok(ComposerDraft {
        plain_text: draft.text,
        html_text: draft.html,
        draft_type,
        attachments: Vec::new(),
    })
}

/// A new message without text: the same as no draft.
fn is_empty(draft: &Draft) -> bool {
    draft.kind == DraftKind::NewMessage && draft.text.is_empty()
}

/// The SDK form of the thread root, `None` for the main timeline.
fn parse_thread(thread: Option<&EventId>) -> Result<Option<OwnedEventId>, TimelineError> {
    thread.map(parse_event_id).transpose()
}

/// The SDK form of `id`, or `InvalidEventId` for a malformed one.
fn parse_event_id(id: &EventId) -> Result<OwnedEventId, TimelineError> {
    OwnedEventId::try_from(id.as_str()).map_err(|_| TimelineError::InvalidEventId)
}

/// The logged-in client, or `NotLoggedIn`.
fn client(ctx: &CoreCtx) -> Result<Client, TimelineError> {
    ctx.client().ok_or(TimelineError::NotLoggedIn)
}

/// The SDK room of `room`: `RoomNotFound` when the id is malformed or the client does not
/// know the room.
fn sdk_room(ctx: &CoreCtx, room: &RoomId) -> Result<Room, TimelineError> {
    let id = SdkRoomId::parse(room.as_str()).map_err(|_| TimelineError::RoomNotFound)?;
    client(ctx)?
        .get_room(&id)
        .ok_or(TimelineError::RoomNotFound)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::ErrorKind;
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

    /// A reply draft to `$orig:localhost`.
    fn reply_draft(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            html: None,
            kind: DraftKind::Reply(EventId::from("$orig:localhost")),
        }
    }

    /// A new-message draft.
    fn new_draft(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
        }
    }

    /// Loads the draft of `thread` in `ROOM` and waits for the answer.
    async fn load_draft(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        thread: Option<EventId>,
    ) -> Option<Draft> {
        let request = RequestId::next();
        load(request, RoomId::from(ROOM), thread, ctx).await;
        let answer = await_event(rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Draft { request: got, .. }) if *got == request)
        })
        .await;
        let Some(Event::Timeline(TimelineEvt::Draft { draft, .. })) = answer else {
            panic!("no draft answer: {answer:?}");
        };
        draft
    }

    #[tokio::test]
    async fn draft_round_trips_for_room() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let draft = reply_draft("answer");

        save(RoomId::from(ROOM), None, Some(draft.clone()), &ctx).await;

        assert_eq!(load_draft(&ctx, &mut rx, None).await, Some(draft));
    }

    #[tokio::test]
    async fn draft_of_thread_is_separate_from_room() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let root = EventId::from("$root:localhost");
        save(RoomId::from(ROOM), None, Some(new_draft("main")), &ctx).await;
        save(
            RoomId::from(ROOM),
            Some(root.clone()),
            Some(new_draft("in thread")),
            &ctx,
        )
        .await;

        assert_eq!(
            load_draft(&ctx, &mut rx, None).await,
            Some(new_draft("main"))
        );
        assert_eq!(
            load_draft(&ctx, &mut rx, Some(root)).await,
            Some(new_draft("in thread"))
        );
    }

    #[tokio::test]
    async fn empty_draft_clears_stored_one() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);

        save(RoomId::from(ROOM), None, Some(new_draft("hello")), &ctx).await;
        save(RoomId::from(ROOM), None, Some(new_draft("")), &ctx).await;
        assert_eq!(load_draft(&ctx, &mut rx, None).await, None);

        save(RoomId::from(ROOM), None, Some(new_draft("hello")), &ctx).await;
        save(RoomId::from(ROOM), None, None, &ctx).await;
        assert_eq!(load_draft(&ctx, &mut rx, None).await, None);
    }

    #[tokio::test]
    async fn load_without_draft_answers_none() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);

        assert_eq!(load_draft(&ctx, &mut rx, None).await, None);
    }

    #[tokio::test]
    async fn load_with_invalid_thread_is_rejected() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let request = RequestId::next();

        load(
            request,
            RoomId::from(ROOM),
            Some(EventId::from("not-an-event-id")),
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
    }

    #[test]
    fn to_vm_maps_each_kind() {
        let text = |draft_type| ComposerDraft {
            plain_text: "text".to_owned(),
            html_text: Some("<p>text</p>".to_owned()),
            draft_type,
            attachments: Vec::new(),
        };
        let event_id = event_id!("$orig:localhost").to_owned();

        assert_eq!(
            to_vm(text(ComposerDraftType::NewMessage)),
            Some(Draft {
                text: "text".to_owned(),
                html: Some("<p>text</p>".to_owned()),
                kind: DraftKind::NewMessage,
            })
        );
        assert_eq!(
            to_vm(text(ComposerDraftType::Reply {
                event_id: event_id.clone()
            }))
            .map(|draft| draft.kind),
            Some(DraftKind::Reply(EventId::from("$orig:localhost")))
        );
        assert_eq!(
            to_vm(text(ComposerDraftType::Edit { event_id })).map(|draft| draft.kind),
            Some(DraftKind::Edit(EventId::from("$orig:localhost")))
        );
        let blank = ComposerDraft {
            plain_text: String::new(),
            html_text: None,
            draft_type: ComposerDraftType::NewMessage,
            attachments: Vec::new(),
        };
        assert_eq!(to_vm(blank), None);
    }
}
