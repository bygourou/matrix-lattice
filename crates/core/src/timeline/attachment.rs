//! Sending attachments (W6 6.5b): one file as an image, video, audio or file message, through
//! the send queue (local echo first), and the upload progress of the queue.

use std::collections::HashMap;

use matrix_sdk::attachment::{
    AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo,
};
use matrix_sdk::ruma::events::room::message::TextMessageEventContent;
use matrix_sdk::ruma::{TransactionId, UInt};
use matrix_sdk::send_queue::{RoomSendQueueUpdate, SendQueueUpdate};
use matrix_sdk_ui::timeline::{AttachmentConfig, AttachmentSource};
use tokio::sync::broadcast::error::RecvError;

use crate::api::timeline::{EventKey, TimelineEvt};
use crate::api::{Area, ErrorKind, Event, EventId, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;
use super::registry::{self, Registry};

/// The fields of `TimelineCmd::SendAttachment`.
pub(super) struct Upload {
    pub request: RequestId,
    pub room: RoomId,
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub caption: Option<String>,
    pub in_reply_to: Option<EventId>,
}

/// Handles `TimelineCmd::SendAttachment`: answers `Queued`, or an error when nothing was queued.
pub(super) async fn send(reg: &Registry, upload: Upload, ctx: &CoreCtx) {
    let (request, room) = (upload.request, upload.room.clone());
    match queue(reg, upload, ctx).await {
        Ok(()) => ctx.emit(Event::Timeline(TimelineEvt::Queued { request, room })),
        Err(kind) => {
            tracing::warn!(?kind, "send attachment failed");
            ctx.error(Area::Timeline, Some(request), kind);
        }
    }
}

/// Checks the upload, then queues it in the live timeline of its room.
async fn queue(reg: &Registry, upload: Upload, ctx: &CoreCtx) -> Result<(), ErrorKind> {
    let Upload {
        room,
        name,
        mime,
        bytes,
        caption,
        in_reply_to,
        ..
    } = upload;
    // Everything is checked before anything is queued.
    if name.trim().is_empty() {
        return Err(TimelineError::EmptyFileName.kind());
    }
    if bytes.is_empty() {
        return Err(TimelineError::EmptyFile.kind());
    }
    // The type is the one `send_attachment` takes: it is not named here.
    let mime_type = mime
        .parse()
        .map_err(|_| TimelineError::InvalidMimeType.kind())?;
    let in_reply_to = in_reply_to
        .as_ref()
        .map(registry::parse_event)
        .transpose()
        .map_err(|failure| failure.kind())?;
    let size = u64::try_from(bytes.len()).ok().and_then(UInt::new);
    let info = info_for(&mime, size);
    let caption = caption
        .filter(|text| !text.trim().is_empty())
        .map(TextMessageEventContent::plain);

    let (timeline, returned_to_live) = registry::live_for_send(reg, ctx, &room)
        .await
        .map_err(|err| err.kind())?;
    if returned_to_live {
        ctx.emit(Event::Timeline(TimelineEvt::ReturnedToLive {
            room: room.clone(),
        }));
    }
    let client = ctx
        .client()
        .ok_or_else(|| TimelineError::NotLoggedIn.kind())?;
    client.send_queue().enable_upload_progress(true);

    let config = AttachmentConfig {
        txn_id: Some(TransactionId::new()),
        info: Some(info),
        caption,
        in_reply_to,
        ..Default::default()
    };
    let source = AttachmentSource::Data {
        bytes,
        filename: name,
    };
    let result = timeline
        .send_attachment(source, mime_type, config)
        .use_send_queue()
        .await;
    result.map_err(|err| TimelineError::from(err).kind())
}

/// The metadata sent with the file: its size, under the family the MIME type names. The
/// family is read from the string `queue` has just parsed, with the SDK's own rule (the
/// type before the `/`, compared without case).
fn info_for(mime: &str, size: Option<UInt>) -> AttachmentInfo {
    let family = mime
        .split('/')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match family.as_str() {
        "image" => AttachmentInfo::Image(BaseImageInfo {
            size,
            ..Default::default()
        }),
        "video" => AttachmentInfo::Video(BaseVideoInfo {
            size,
            ..Default::default()
        }),
        "audio" => AttachmentInfo::Audio(BaseAudioInfo {
            size,
            ..Default::default()
        }),
        _ => AttachmentInfo::File(BaseFileInfo { size }),
    }
}

/// Called by `TimelineHandler::start`: starts the upload progress watch now, and again
/// whenever the client changes (login, logout).
pub(super) fn start(ctx: &CoreCtx) {
    // Subscribed before the first watch starts, so no client change is missed.
    let mut changes = ctx.client_changes();
    start_progress_watch(ctx);
    let watch_ctx = ctx.clone();
    let task = tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            start_progress_watch(&watch_ctx);
        }
    });
    ctx.replace_task("timeline.upload_client", task.abort_handle());
}

/// Forwards the upload progress of the send queue of the current client as
/// `TimelineEvt::UploadProgress`. Registered under `timeline.upload_progress`: a later call
/// replaces the watch. Logged out: the watch is stopped.
///
/// The watch covers every room at once, so no task is needed per attachment: uploads are
/// only ever started by this area.
fn start_progress_watch(ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        ctx.abort_task("timeline.upload_progress");
        return;
    };
    let mut updates = client.send_queue().subscribe();
    let watch_ctx = ctx.clone();
    let task = tokio::spawn(async move {
        let mut throttle = Throttle::default();
        loop {
            match updates.recv().await {
                Ok(update) => {
                    if let Some(evt) = progress_event(update).filter(|evt| throttle.admit(evt)) {
                        watch_ctx.emit(Event::Timeline(evt));
                    }
                }
                Err(RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "upload progress updates were missed");
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
    ctx.replace_task("timeline.upload_progress", task.abort_handle());
}

/// The progress event of one send queue update, if the update reports an upload. Every other
/// update (queued, sent, failed, cancelled…) is left to the timeline's local echo.
fn progress_event(update: SendQueueUpdate) -> Option<TimelineEvt> {
    let room = RoomId::from(update.room_id.to_string());
    match update.update {
        RoomSendQueueUpdate::MediaUpload {
            related_to,
            progress,
            ..
        } => Some(TimelineEvt::UploadProgress {
            room,
            key: EventKey::Local(related_to.to_string()),
            sent: u64::try_from(progress.current).unwrap_or(u64::MAX),
            total: u64::try_from(progress.total).unwrap_or(u64::MAX),
        }),
        RoomSendQueueUpdate::NewLocalEvent(_)
        | RoomSendQueueUpdate::CancelledLocalEvent { .. }
        | RoomSendQueueUpdate::ReplacedLocalEvent { .. }
        | RoomSendQueueUpdate::SendError { .. }
        | RoomSendQueueUpdate::RetryEvent { .. }
        | RoomSendQueueUpdate::SentEvent { .. } => None,
    }
}

/// A progress move smaller than this many percent points is not reported.
const PROGRESS_STEP: u128 = 1;

/// Whether a progress update showing `sent` of `total` is worth emitting, given the last
/// `(sent, total)` emitted for the same upload. The first update is always emitted, and so
/// is the last one (`sent == total`). Between them, an update is emitted only when the
/// whole percentage moved by at least `PROGRESS_STEP`.
fn should_emit(last: Option<(u64, u64)>, sent: u64, total: u64) -> bool {
    if sent == total {
        return true;
    }
    let Some((last_sent, last_total)) = last else {
        return true;
    };
    percent(sent, total) >= percent(last_sent, last_total) + PROGRESS_STEP
}

/// The whole percentage of `sent` out of `total`. Cannot overflow or divide by zero.
fn percent(sent: u64, total: u64) -> u128 {
    u128::from(sent).saturating_mul(100) / u128::from(total.max(1))
}

/// The last progress emitted per upload, so the watch drops the updates that barely move.
#[derive(Debug, Default)]
struct Throttle {
    last: HashMap<EventKey, (u64, u64)>,
}

impl Throttle {
    /// Whether `evt` is worth emitting. Remembers what is emitted, and forgets an upload
    /// once it is complete. Other events always pass.
    fn admit(&mut self, evt: &TimelineEvt) -> bool {
        let TimelineEvt::UploadProgress {
            key, sent, total, ..
        } = evt
        else {
            return true;
        };
        let emit = should_emit(self.last.get(key).copied(), *sent, *total);
        if sent == total {
            self.last.remove(key);
        } else if emit {
            self.last.insert(key.clone(), (*sent, *total));
        }
        emit
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::StreamExt;
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{event_id, mxc_uri, room_id, uint};
    use matrix_sdk::send_queue::AbstractProgress;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::{EventSendState, TimelineItem};
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

    const ROOM: &str = "!room:localhost";

    /// A logged-in client that has joined `ROOM`, whose room is not encrypted.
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

    /// A small attachment to `ROOM`, with no caption and no reply.
    fn upload(request: RequestId, name: &str, mime: &str) -> Upload {
        Upload {
            request,
            room: RoomId::from(ROOM),
            name: name.to_owned(),
            mime: mime.to_owned(),
            bytes: vec![1, 2, 3, 4],
            caption: None,
            in_reply_to: None,
        }
    }

    /// The label of a local echo's send state, when it is one the test follows.
    fn send_label<'a>(
        items: impl IntoIterator<Item = &'a Arc<TimelineItem>>,
    ) -> Option<&'static str> {
        let states: Vec<EventSendState> = items
            .into_iter()
            .filter_map(|item| item.as_event()?.send_state().cloned())
            .collect();
        match states.as_slice() {
            [EventSendState::NotSentYet { .. }] => Some("pending"),
            [EventSendState::Sent { .. }] => Some("sent"),
            _ => None,
        }
    }

    #[tokio::test]
    async fn send_attachment_creates_local_echo_then_sent() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        // The size limit is read before the upload (either endpoint, depending on the server).
        server
            .mock_media_config()
            .ok(uint!(1_000_000))
            .mount()
            .await;
        server
            .mock_authenticated_media_config()
            .ok(uint!(1_000_000))
            .mount()
            .await;
        server
            .mock_upload()
            .ok(mxc_uri!("mxc://localhost/pixel"))
            .mount()
            .await;
        server
            .mock_room_send()
            .ok(event_id!("$sent:localhost"))
            .expect(1)
            .mount()
            .await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let request = RequestId::next();
        // Subscribed before the send, so every state of the echo is seen as a diff.
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let (mut items, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);

        send(&reg, upload(request, "pixel.png", "image/png"), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Timeline(TimelineEvt::Queued {
                request,
                room: RoomId::from(ROOM),
            }))
        );
        let mut sequence: Vec<&'static str> = Vec::new();
        let sent = tokio::time::timeout(TIMEOUT, async {
            while let Some(batch) = diffs.next().await {
                for diff in batch {
                    diff.apply(&mut items);
                    if let Some(label) =
                        send_label(&items).filter(|label| sequence.last() != Some(label))
                    {
                        sequence.push(label);
                    }
                }
                if sequence.contains(&"sent") {
                    return true;
                }
            }
            false
        })
        .await;
        assert_eq!(sent.ok(), Some(true), "the echo was not sent: {sequence:?}");
        let pending = sequence.iter().position(|label| *label == "pending");
        let sent_at = sequence.iter().position(|label| *label == "sent");
        assert!(
            matches!((pending, sent_at), (Some(p), Some(s)) if p < s),
            "expected pending then sent, got {sequence:?}"
        );
    }

    #[tokio::test]
    async fn empty_name_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        send(
            &Registry::default(),
            upload(request, "  ", "image/png"),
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
                kind: ErrorKind::Other("empty file name".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn unparsable_mime_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        send(
            &Registry::default(),
            upload(request, "pixel.png", "not a mime"),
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
                kind: ErrorKind::Other("invalid mime type".to_owned()),
            })
        );
    }

    #[test]
    fn info_follows_the_mime_family() {
        let size = UInt::new(4);
        assert!(matches!(
            info_for("image/png", size),
            AttachmentInfo::Image(info) if info.size == size
        ));
        assert!(matches!(
            info_for("Video/mp4", size),
            AttachmentInfo::Video(info) if info.size == size
        ));
        assert!(matches!(
            info_for("audio/ogg", size),
            AttachmentInfo::Audio(info) if info.size == size
        ));
        assert!(matches!(
            info_for("application/pdf", size),
            AttachmentInfo::File(info) if info.size == size
        ));
    }

    #[test]
    fn first_and_last_progress_are_always_emitted() {
        assert!(should_emit(None, 0, 1_000));
        assert!(should_emit(Some((500, 1_000)), 1_000, 1_000));
    }

    #[test]
    fn progress_is_emitted_per_percent_point() {
        // 10% already emitted: 10.5% is the same point, 11% is the next one.
        assert!(!should_emit(Some((100, 1_000)), 105, 1_000));
        assert!(should_emit(Some((100, 1_000)), 110, 1_000));
        // No move is reported before the percentage changes, even in a small total.
        assert!(!should_emit(Some((0, 3)), 0, 3));
        assert!(should_emit(Some((0, 3)), 1, 3));
    }

    #[test]
    fn throttle_forgets_an_upload_once_complete() {
        let key = EventKey::Local("txn".to_owned());
        let progress = |sent, total| TimelineEvt::UploadProgress {
            room: RoomId::from(ROOM),
            key: key.clone(),
            sent,
            total,
        };
        let mut throttle = Throttle::default();
        assert!(throttle.admit(&progress(100, 1_000)));
        assert!(!throttle.admit(&progress(105, 1_000)));
        assert!(throttle.admit(&progress(1_000, 1_000)));
        assert!(throttle.last.is_empty());
    }

    #[test]
    fn upload_progress_maps_to_event() {
        let txn = TransactionId::new();
        let update = SendQueueUpdate {
            room_id: room_id!("!room:localhost").to_owned(),
            update: RoomSendQueueUpdate::MediaUpload {
                related_to: txn.clone(),
                file: None,
                index: 0,
                progress: AbstractProgress {
                    current: 5,
                    total: 10,
                },
            },
        };

        assert_eq!(
            progress_event(update),
            Some(TimelineEvt::UploadProgress {
                room: RoomId::from(ROOM),
                key: EventKey::Local(txn.to_string()),
                sent: 5,
                total: 10,
            })
        );
    }

    #[test]
    fn sent_update_is_not_progress() {
        let update = SendQueueUpdate {
            room_id: room_id!("!room:localhost").to_owned(),
            update: RoomSendQueueUpdate::SentEvent {
                transaction_id: TransactionId::new(),
                event_id: event_id!("$sent:localhost").to_owned(),
            },
        };

        assert_eq!(progress_event(update), None);
    }
}
