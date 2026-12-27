//! Composer drafts of a room or a thread, kept in the SDK state store (W11 F19a).

use matrix_sdk::ruma::{OwnedEventId, RoomId as SdkRoomId};
use matrix_sdk::{
    Client, ComposerDraft, ComposerDraftType, DraftAttachment, DraftAttachmentContent, Room,
};

use crate::api::timeline::{Draft, DraftFile, DraftKind, TimelineEvt};
use crate::api::{Area, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;

/// The most attachment data a stored draft keeps, in bytes: 20 MiB.
const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

/// The MIME type of an attachment whose type the store does not give.
const FALLBACK_MIME: &str = "application/octet-stream";

/// Handles `TimelineCmd::SaveDraft`: no answer. A `None` draft, or a new message without
/// text or files, clears the stored draft. Failures are logged only.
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
    match draft.map(within_limit).filter(|draft| !is_empty(draft)) {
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

/// The draft as it is stored. Attachments past the 20 MiB cap are dropped with a warning:
/// the text is kept.
fn within_limit(mut draft: Draft) -> Draft {
    let bytes: usize = draft.attachments.iter().map(|file| file.data.len()).sum();
    if bytes > MAX_ATTACHMENT_BYTES {
        tracing::warn!(
            bytes,
            files = draft.attachments.len(),
            "composer draft attachments are over 20 MiB, saving the text only"
        );
        draft.attachments.clear();
    }
    draft
}

/// A draft as the contract shows it, or `None` when there is nothing to restore (a new
/// message without text or files).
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
        attachments: draft.attachments.into_iter().map(file_to_vm).collect(),
    };
    (!is_empty(&draft)).then_some(draft)
}

/// The SDK form of `draft`.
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
        attachments: draft.attachments.into_iter().map(file_from_vm).collect(),
    })
}

/// A stored attachment as a file of the contract. A missing MIME type becomes
/// `application/octet-stream`.
fn file_to_vm(attachment: DraftAttachment) -> DraftFile {
    let (data, mimetype) = match attachment.content {
        DraftAttachmentContent::Image { data, mimetype, .. }
        | DraftAttachmentContent::Video { data, mimetype, .. }
        | DraftAttachmentContent::Audio { data, mimetype, .. }
        | DraftAttachmentContent::File { data, mimetype, .. } => (data, mimetype),
    };
    DraftFile {
        name: attachment.filename,
        mime: mimetype.unwrap_or_else(|| FALLBACK_MIME.to_owned()),
        data,
    }
}

/// A file of the contract as an SDK attachment: `Image`, `Video` or `Audio` by MIME type,
/// `File` otherwise. Only the data, the MIME type and the size are set.
fn file_from_vm(file: DraftFile) -> DraftAttachment {
    let size = u64::try_from(file.data.len()).ok();
    let mimetype = Some(file.mime.clone());
    // MIME types are case-insensitive: `IMAGE/PNG` is an image too.
    let kind = file.mime.to_lowercase();
    let data = file.data;
    let content = if kind.starts_with("image/") {
        DraftAttachmentContent::Image {
            data,
            mimetype,
            size,
            width: None,
            height: None,
            blurhash: None,
            thumbnail: None,
        }
    } else if kind.starts_with("video/") {
        DraftAttachmentContent::Video {
            data,
            mimetype,
            size,
            width: None,
            height: None,
            duration: None,
            blurhash: None,
            thumbnail: None,
        }
    } else if kind.starts_with("audio/") {
        DraftAttachmentContent::Audio {
            data,
            mimetype,
            size,
            duration: None,
        }
    } else {
        DraftAttachmentContent::File {
            data,
            mimetype,
            size,
        }
    };
    DraftAttachment {
        filename: file.name,
        content,
    }
}

/// A new message without text or files: the same as no draft.
fn is_empty(draft: &Draft) -> bool {
    draft.kind == DraftKind::NewMessage && draft.text.is_empty() && draft.attachments.is_empty()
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
    use crate::api::{ErrorKind, TimelineCmd};
    use crate::ctx::AreaHandler;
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
            attachments: Vec::new(),
        }
    }

    /// A new-message draft.
    fn new_draft(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: Vec::new(),
        }
    }

    /// A file of `size` bytes with the MIME type `mime`.
    fn file(name: &str, mime: &str, size: usize) -> DraftFile {
        DraftFile {
            name: name.to_owned(),
            mime: mime.to_owned(),
            data: vec![7; size],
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

    #[tokio::test]
    async fn attachments_round_trip_through_the_store() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let draft = Draft {
            text: "photo and notes".to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: vec![
                file("cat.png", "image/png", 12),
                file("notes.txt", "text/plain", 5),
            ],
        };

        save(RoomId::from(ROOM), None, Some(draft.clone()), &ctx).await;

        assert_eq!(load_draft(&ctx, &mut rx, None).await, Some(draft));
    }

    #[tokio::test]
    async fn oversized_attachments_are_dropped_and_text_kept() {
        let (_server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        let draft = Draft {
            text: "too big".to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: vec![
                file(
                    "a.bin",
                    "application/octet-stream",
                    MAX_ATTACHMENT_BYTES / 2,
                ),
                file(
                    "b.bin",
                    "application/octet-stream",
                    MAX_ATTACHMENT_BYTES / 2 + 1,
                ),
            ],
        };

        save(RoomId::from(ROOM), None, Some(draft), &ctx).await;

        assert_eq!(
            load_draft(&ctx, &mut rx, None).await,
            Some(new_draft("too big"))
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
                attachments: Vec::new(),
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

    #[test]
    fn files_map_to_the_sdk_kind_of_their_mime_type() {
        let kind = |mime: &str| match file_from_vm(file("f", mime, 3)).content {
            DraftAttachmentContent::Image { .. } => "image",
            DraftAttachmentContent::Video { .. } => "video",
            DraftAttachmentContent::Audio { .. } => "audio",
            DraftAttachmentContent::File { .. } => "file",
        };

        assert_eq!(kind("image/png"), "image");
        assert_eq!(kind("IMAGE/PNG"), "image");
        assert_eq!(kind("video/mp4"), "video");
        assert_eq!(kind("audio/ogg"), "audio");
        assert_eq!(kind("application/pdf"), "file");
    }

    #[test]
    fn file_round_trips_through_the_sdk_form() {
        let image = file("cat.png", "image/png", 4);
        let back = file_to_vm(file_from_vm(image.clone()));
        assert_eq!(back, image);

        let missing_mime = DraftAttachment {
            filename: "x".to_owned(),
            content: DraftAttachmentContent::File {
                data: vec![1],
                mimetype: None,
                size: Some(1),
            },
        };
        assert_eq!(file_to_vm(missing_mime).mime, FALLBACK_MIME);
    }

    #[test]
    fn draft_within_the_cap_keeps_its_files() {
        let draft = Draft {
            text: String::new(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: vec![file("a", "image/png", MAX_ATTACHMENT_BYTES)],
        };

        assert_eq!(within_limit(draft.clone()), draft);
    }

    #[test]
    fn draft_over_the_cap_keeps_only_its_text() {
        let draft = Draft {
            text: "text".to_owned(),
            html: None,
            kind: DraftKind::NewMessage,
            attachments: vec![
                file("a", "image/png", MAX_ATTACHMENT_BYTES / 2),
                file("b", "image/png", MAX_ATTACHMENT_BYTES / 2 + 1),
            ],
        };

        assert_eq!(within_limit(draft), new_draft("text"));
    }

    #[tokio::test]
    async fn a_load_waits_for_the_save_sent_before_it() {
        let handler = crate::timeline::TimelineHandler::default();
        let room = RoomId::from("!room:localhost");
        let load = |thread: Option<&str>| TimelineCmd::LoadDraft {
            request: RequestId::next(),
            room: room.clone(),
            thread: thread.map(EventId::from),
        };
        let save = handler.turn(&TimelineCmd::SaveDraft {
            room: room.clone(),
            thread: None,
            draft: None,
        });
        let mut same = handler.turn(&load(None)).expect("a turn");
        let mut thread = handler.turn(&load(Some("$root"))).expect("a turn");
        let soon = Duration::from_millis(50);
        tokio::time::timeout(soon, thread.come())
            .await
            .expect("another draft does not wait");
        let mut comes = std::pin::pin!(same.come());
        assert!(tokio::time::timeout(soon, comes.as_mut()).await.is_err());
        drop(save);
        assert!(tokio::time::timeout(soon, comes).await.is_ok());
    }
}
