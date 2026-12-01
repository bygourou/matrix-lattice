//! Sending attachments (W6 6.5b): one file as an image, video, audio or file message, through
//! the send queue (local echo first), and the upload progress of the queue.

use std::collections::HashMap;
use std::io::Cursor;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use matrix_sdk::attachment::{
    AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail,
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
use super::item::{MAX_WAVEFORM, waveform_value};
use super::registry::{self, Registry};

/// The fields of `TimelineCmd::SendAttachment`, and of `TimelineCmd::SendVoice` through
/// [`Upload::voice`].
pub(super) struct Upload {
    pub request: RequestId,
    pub room: RoomId,
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub caption: Option<String>,
    pub in_reply_to: Option<EventId>,
    /// Set for a voice message: its metadata replaces the file's.
    pub voice: Option<VoiceMeta>,
}

/// The name a voice message is sent under.
const VOICE_NAME: &str = "Voice message.ogg";
/// The MIME type a voice message is sent under.
const VOICE_MIME: &str = "audio/ogg";

/// The metadata of a voice message: its duration and its waveform.
pub(super) struct VoiceMeta {
    pub duration_ms: u64,
    pub waveform: Vec<f32>,
}

impl Upload {
    /// The upload of a voice message: the Ogg Opus recording `ogg`, under the name and MIME type
    /// every voice message has.
    pub(super) fn voice(
        request: RequestId,
        room: RoomId,
        ogg: Vec<u8>,
        voice: VoiceMeta,
        in_reply_to: Option<EventId>,
    ) -> Self {
        Self {
            request,
            room,
            name: VOICE_NAME.to_owned(),
            mime: VOICE_MIME.to_owned(),
            bytes: ogg,
            caption: None,
            in_reply_to,
            voice: Some(voice),
        }
    }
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
        voice,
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
    check_upload_size(ctx, bytes.len()).await?;
    let size = u64::try_from(bytes.len()).ok().and_then(UInt::new);
    let meta = image_meta_for(&mime, &bytes).await;
    let info = match voice {
        Some(voice) => voice_info(voice, size),
        None => info_for(&mime, size, meta.as_ref()),
    };
    let thumbnail = meta.and_then(|meta| meta.thumbnail).and_then(sdk_thumbnail);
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
        thumbnail,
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

/// How long the upload size limit may take to be read before the file is queued without it.
/// Offline, the SDK checks again when it uploads.
const UPLOAD_LIMIT_WAIT: Duration = Duration::from_secs(2);

/// Refuses a file over the server's upload limit, before anything is decoded or queued. When
/// the limit cannot be read in time, nothing is refused here: the SDK checks again at upload.
async fn check_upload_size(ctx: &CoreCtx, len: usize) -> Result<(), ErrorKind> {
    // Not logged in: `queue` reports it with the other client checks.
    let Some(client) = ctx.client() else {
        return Ok(());
    };
    let limit =
        tokio::time::timeout(UPLOAD_LIMIT_WAIT, client.load_or_fetch_max_upload_size()).await;
    let max = match limit {
        Ok(Ok(max)) => u64::from(max),
        Ok(Err(err)) => {
            tracing::debug!(
                ?err,
                "upload size limit unknown, the SDK checks it at upload"
            );
            return Ok(());
        }
        Err(elapsed) => {
            tracing::debug!(
                ?elapsed,
                "upload size limit not read in time, the SDK checks it at upload"
            );
            return Ok(());
        }
    };
    if u64::try_from(len).unwrap_or(u64::MAX) > max {
        return Err(TimelineError::FileTooLarge { max }.kind());
    }
    Ok(())
}

/// The family of a MIME type: the type before the `/`, lowercased, as the SDK reads it.
fn family(mime: &str) -> String {
    mime.split('/')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// Whether a MIME type is SVG, which is an image that is not decoded.
fn is_svg(mime: &str) -> bool {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("image/svg+xml")
}

/// The metadata sent with the file: its size, under the family the MIME type names. The
/// family is read from the string `queue` has just parsed, with the SDK's own rule (the
/// type before the `/`, compared without case). `meta` is the image metadata, for images.
fn info_for(mime: &str, size: Option<UInt>, meta: Option<&ImageMeta>) -> AttachmentInfo {
    match family(mime).as_str() {
        "image" => AttachmentInfo::Image(BaseImageInfo {
            size,
            width: meta.map(|meta| UInt::from(meta.width)),
            height: meta.map(|meta| UInt::from(meta.height)),
            blurhash: meta.and_then(|meta| meta.blurhash.clone()),
            is_animated: meta.and_then(|meta| meta.is_animated),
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

/// The metadata of a voice message: its size, its duration and its waveform, clamped to 0..=1
/// and cut to `MAX_WAVEFORM` values. The SDK adds the MSC1767 and MSC3245 blocks from them.
fn voice_info(voice: VoiceMeta, size: Option<UInt>) -> AttachmentInfo {
    AttachmentInfo::Voice(BaseAudioInfo {
        duration: Some(Duration::from_millis(voice.duration_ms)),
        size,
        waveform: Some(
            voice
                .waveform
                .iter()
                .take(MAX_WAVEFORM)
                .map(|value| waveform_value(*value))
                .collect(),
        ),
    })
}

/// Files over this size are not decoded for their metadata.
const MAX_META_BYTES: usize = 20 * 1024 * 1024;
/// The most memory the decoder may allocate for one image.
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
/// The most pixels per side the decoder accepts.
const MAX_SIDE: u32 = 16_384;
/// An image wider than 800 or taller than 600 gets a thumbnail, fitted in this box (width, height).
const THUMB_BOX: (u32, u32) = (800, 600);
/// The JPEG quality of a thumbnail of an image without alpha.
const JPEG_QUALITY: u8 = 80;

/// What is read from an image before it is sent.
#[derive(Debug)]
struct ImageMeta {
    width: u32,
    height: u32,
    blurhash: Option<String>,
    thumbnail: Option<Thumb>,
    /// Whether the image is animated, `None` for a format that has no animation flag here.
    is_animated: Option<bool>,
}

/// A thumbnail made from an image, not yet an SDK thumbnail.
#[derive(Debug)]
struct Thumb {
    data: Vec<u8>,
    mime: &'static str,
    width: u32,
    height: u32,
}

/// The image metadata of an `image/*` upload (not SVG), read on a blocking task so the decode
/// does not hold up the runtime. No metadata for other types, or when the decode fails.
async fn image_meta_for(mime: &str, bytes: &[u8]) -> Option<ImageMeta> {
    // The size guard is also here so a big image is not copied only to be skipped.
    if family(mime) != "image" || is_svg(mime) || bytes.len() > MAX_META_BYTES {
        return None;
    }
    let owned = bytes.to_vec();
    match tokio::task::spawn_blocking(move || image_meta(&owned)).await {
        Ok(meta) => meta,
        Err(err) => {
            tracing::debug!(?err, "image metadata task did not finish");
            None
        }
    }
}

/// The size, blurhash and thumbnail of an image file, turned as its Exif orientation says. `None`
/// when the bytes are not an image the decoder reads within its limits.
fn image_meta(bytes: &[u8]) -> Option<ImageMeta> {
    if bytes.len() > MAX_META_BYTES {
        return None;
    }
    let mut limits = decode_limits();
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // What `ImageReader::decode` does before it reads the pixels: the pixel buffer counts
    // against the allocation limit, and the decoder is given what is left.
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(ImageMeta {
        width: img.width(),
        height: img.height(),
        blurhash: blurhash_of(&img),
        thumbnail: thumbnail_of(&img, bytes),
        is_animated: animation_of(format, bytes),
    })
}

/// The limits every decode of an uploaded image runs under.
fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits
}

/// Whether an image of `format` is animated: a GIF with more than one frame, a WebP or a PNG
/// (APNG) that says so. `None` for the other formats, for bytes over the size guard, and when
/// the decoder fails.
fn animation_of(format: ImageFormat, bytes: &[u8]) -> Option<bool> {
    if bytes.len() > MAX_META_BYTES {
        return None;
    }
    match format {
        ImageFormat::Gif => gif_is_animated(bytes),
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            decoder.set_limits(decode_limits()).ok()?;
            Some(decoder.has_animation())
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(Cursor::new(bytes), decode_limits()).ok()?;
            decoder.is_apng().ok()
        }
        _ => None,
    }
}

/// Whether a GIF has more than one frame. The frames are read one by one, and counting stops
/// at two: a second frame is enough to tell an animation.
fn gif_is_animated(bytes: &[u8]) -> Option<bool> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
    decoder.set_limits(decode_limits()).ok()?;
    let mut frames: usize = 0;
    for frame in decoder.into_frames() {
        frame.ok()?;
        frames += 1;
        if frames == 2 {
            break;
        }
    }
    Some(frames > 1)
}

/// The BlurHash of an image, from a 32×32 preview (4×3 components). `None` if the encoder
/// refuses the preview.
fn blurhash_of(img: &DynamicImage) -> Option<String> {
    let preview = img.thumbnail(32, 32).to_rgba8();
    let (width, height) = preview.dimensions();
    blurhash::encode(4, 3, width, height, preview.as_raw()).ok()
}

/// A thumbnail of an image wider than 800 or taller than 600, fitted in 800×600. It is PNG when
/// the image has alpha, JPEG otherwise, and is kept only when smaller than the original bytes.
fn thumbnail_of(img: &DynamicImage, original: &[u8]) -> Option<Thumb> {
    let (box_width, box_height) = THUMB_BOX;
    if img.width() <= box_width && img.height() <= box_height {
        return None;
    }
    let small = img.thumbnail(box_width, box_height);
    let (width, height) = (small.width(), small.height());
    let mut data = Vec::new();
    let mime = if img.color().has_alpha() {
        small
            .write_to(Cursor::new(&mut data), ImageFormat::Png)
            .ok()?;
        "image/png"
    } else {
        let rgb = DynamicImage::from(small.to_rgb8());
        rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY))
            .ok()?;
        "image/jpeg"
    };
    (data.len() < original.len()).then_some(Thumb {
        data,
        mime,
        width,
        height,
    })
}

/// The SDK thumbnail of a thumbnail made here. `None` when its sizes or its type do not fit.
fn sdk_thumbnail(thumb: Thumb) -> Option<Thumbnail> {
    let size = UInt::new(u64::try_from(thumb.data.len()).ok()?)?;
    let content_type = thumb.mime.parse().ok()?;
    Some(Thumbnail {
        data: thumb.data,
        content_type,
        height: UInt::from(thumb.height),
        width: UInt::from(thumb.width),
        size,
    })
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

    use futures_util::StreamExt;
    use image::codecs::gif::GifEncoder;
    use image::{Frame, Rgb, RgbImage, Rgba, RgbaImage};
    use matrix_sdk::Client;
    use matrix_sdk::ruma::{event_id, mxc_uri, room_id, uint};
    use matrix_sdk::send_queue::AbstractProgress;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_ui::timeline::{EventSendState, TimelineItem};
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_string_contains, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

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
            voice: None,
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

    /// The state label of the only local echo, with `failed` for a send that gave up.
    fn state_of(items: &[Arc<TimelineItem>]) -> Option<&'static str> {
        let states: Vec<EventSendState> = items
            .iter()
            .filter_map(|item| item.as_event()?.send_state().cloned())
            .collect();
        match states.as_slice() {
            [EventSendState::SendingFailed { .. }] => Some("failed"),
            [EventSendState::Sent { .. }] => Some("sent"),
            _ => None,
        }
    }

    /// The server answers 401 to the upload or to the event send (an expired token): the echo
    /// must turn into a failed one, never stay "Sending…", and the client must tell the session
    /// watcher (the re-auth state) about the rejection. Returns the echo's state and whether
    /// the rejection (with its `soft_logout` flag) was broadcast.
    async fn echo_after_rejection(
        soft_logout: bool,
        on_upload: bool,
    ) -> (Option<&'static str>, bool) {
        let (server, client) = logged_in_room().await;
        let mut changes = client.subscribe_to_session_changes();
        let (_dir, ctx, _rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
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
        let rejected = || {
            ResponseTemplate::new(401).set_body_json(json!({
                "errcode": "M_UNKNOWN_TOKEN",
                "error": "token expired",
                "soft_logout": soft_logout,
            }))
        };
        if on_upload {
            Mock::given(method("POST"))
                .and(path_regex(r"/media/v3/upload"))
                .respond_with(rejected())
                .mount(server.server())
                .await;
        } else {
            server
                .mock_upload()
                .ok(mxc_uri!("mxc://localhost/pixel"))
                .mount()
                .await;
            Mock::given(method("PUT"))
                .and(path_regex(r"/rooms/.*/send/"))
                .respond_with(rejected())
                .mount(server.server())
                .await;
        }
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        send(
            &reg,
            upload(RequestId::next(), "pixel.png", "image/png"),
            &ctx,
        )
        .await;
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        let label = tokio::time::timeout(TIMEOUT, async {
            loop {
                let items: Vec<_> = timeline.items().await.iter().cloned().collect();
                if let Some(label) = state_of(&items) {
                    return Some(label);
                }
                diffs.next().await?;
            }
        })
        .await
        .unwrap_or(None);
        let broadcast = matches!(
            changes.try_recv(),
            Ok(matrix_sdk::SessionChange::UnknownToken(data)) if data.soft_logout == soft_logout
        );
        (label, broadcast)
    }

    #[tokio::test]
    async fn rejected_token_fails_the_image_echo() {
        assert_eq!(
            echo_after_rejection(false, false).await,
            (Some("failed"), true)
        );
    }

    #[tokio::test]
    async fn rejected_token_fails_the_image_echo_at_upload() {
        assert_eq!(
            echo_after_rejection(false, true).await,
            (Some("failed"), true)
        );
    }

    #[tokio::test]
    async fn soft_logout_fails_the_image_echo() {
        assert_eq!(
            echo_after_rejection(true, false).await,
            (Some("failed"), true)
        );
    }

    /// A PNG wider than the thumbnail box, so the send uploads a thumbnail then the file.
    fn big_png() -> Vec<u8> {
        let img = RgbImage::from_fn(1200, 900, |x, y| {
            Rgb([(x * 7 + y) as u8, (y * 3) as u8, (x ^ y) as u8])
        });
        let mut out = Vec::new();
        DynamicImage::from(img)
            .write_to(Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[tokio::test]
    async fn slow_image_upload_with_thumbnail_is_sent() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_media_config()
            .ok(uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_authenticated_media_config()
            .ok(uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_upload()
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(300))
                    .set_body_json(json!({"content_uri": "mxc://localhost/pixel"})),
            )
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
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let mut up = upload(RequestId::next(), "big.png", "image/png");
        up.bytes = big_png();
        send(&reg, up, &ctx).await;
        let (_, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        let got = tokio::time::timeout(TIMEOUT, async {
            loop {
                let items: Vec<_> = timeline.items().await.iter().cloned().collect();
                if send_label(&items) == Some("sent") {
                    return true;
                }
                if diffs.next().await.is_none() {
                    return false;
                }
            }
        })
        .await;
        assert_eq!(got.ok(), Some(true));
    }

    /// Cancels an attachment while its upload is in flight (the server answers after 30 s): the
    /// echo leaves the timeline, and no event is ever sent.
    async fn cancel_during_upload(encrypted: bool, name: &str, mime: &str, bytes: Vec<u8>) {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        if encrypted {
            server
                .mock_room_state_encryption()
                .encrypted()
                .mount()
                .await;
        } else {
            server.mock_room_state_encryption().plain().mount().await;
        }
        server
            .mock_media_config()
            .ok(uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_authenticated_media_config()
            .ok(uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_upload()
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(30))
                    .set_body_json(json!({"content_uri": "mxc://localhost/pixel"})),
            )
            .mount()
            .await;
        server
            .mock_room_send()
            .ok(event_id!("$never:localhost"))
            .expect(0)
            .mount()
            .await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let mut up = upload(RequestId::next(), name, mime);
        up.bytes = bytes;
        send(&reg, up, &ctx).await;

        // The upload request is on the wire, and the echo is there.
        let in_flight = tokio::time::timeout(TIMEOUT, async {
            loop {
                let requests = server.server().received_requests().await;
                let uploading = requests
                    .iter()
                    .flatten()
                    .any(|request| request.url.path().contains("/upload"));
                let items: Vec<_> = timeline.items().await.iter().cloned().collect();
                let echo = items.iter().any(|item| {
                    item.as_event()
                        .is_some_and(|event| event.transaction_id().is_some())
                });
                if uploading && echo {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(in_flight.is_ok(), "the upload never started");
        let items: Vec<_> = timeline.items().await.iter().cloned().collect();
        let key = items
            .iter()
            .filter_map(|item| item.as_event())
            .find_map(|event| {
                event
                    .transaction_id()
                    .map(|txn| EventKey::Local(txn.to_string()))
            })
            .expect("a local echo");

        let request = RequestId::next();
        crate::timeline::queue::cancel(&reg, request, room.clone(), key, &ctx).await;

        let done = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Done { .. }))
        })
        .await;
        assert_eq!(done, Some(Event::Timeline(TimelineEvt::Done { request })));
        let gone = tokio::time::timeout(TIMEOUT, async {
            loop {
                let items: Vec<_> = timeline.items().await.iter().cloned().collect();
                if !items.iter().any(|item| item.as_event().is_some()) {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(gone.is_ok(), "the echo is still there");
    }

    #[tokio::test]
    async fn cancel_aborts_upload_in_flight_in_a_plain_room() {
        cancel_during_upload(false, "doc.bin", "application/octet-stream", vec![1, 2, 3]).await;
    }

    #[tokio::test]
    async fn cancel_aborts_upload_in_flight_in_an_encrypted_room() {
        cancel_during_upload(true, "doc.bin", "application/octet-stream", vec![1, 2, 3]).await;
    }

    #[tokio::test]
    async fn cancel_aborts_image_upload_in_flight() {
        cancel_during_upload(false, "big.png", "image/png", big_png()).await;
    }

    #[tokio::test]
    async fn file_over_the_server_limit_is_rejected() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_media_config().ok(uint!(3)).mount().await;
        server
            .mock_authenticated_media_config()
            .ok(uint!(3))
            .mount()
            .await;
        let request = RequestId::next();

        send(
            &Registry::default(),
            upload(request, "pixel.png", "image/png"),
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
                kind: ErrorKind::Other(
                    "file too large: the server takes at most 3 bytes".to_owned()
                ),
            })
        );
        // Nothing is queued for a refused file.
        let queued = await_event(&mut rx, Duration::from_millis(200), |evt| {
            matches!(evt, Event::Timeline(TimelineEvt::Queued { .. }))
        })
        .await;
        assert_eq!(queued, None);
    }

    #[tokio::test]
    async fn file_at_the_limit_is_accepted() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, mut rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
        server.mock_media_config().ok(uint!(4)).mount().await;
        server
            .mock_authenticated_media_config()
            .ok(uint!(4))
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
            .mount()
            .await;
        let request = RequestId::next();

        // `upload` sends 4 bytes: exactly the limit.
        send(
            &Registry::default(),
            upload(request, "pixel.png", "image/png"),
            &ctx,
        )
        .await;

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

    #[tokio::test]
    async fn send_voice_uploads_and_sends_voice_event() {
        let (server, client) = logged_in_room().await;
        let (_dir, ctx, _rx) = context(&client);
        server.mock_room_state_encryption().plain().mount().await;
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
            .ok(mxc_uri!("mxc://localhost/voice"))
            .mount()
            .await;
        // The sent event must carry both MSC blocks and the duration: anything else is refused.
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/rooms/(!|%21)room(:|%3A)localhost/send/m\.room\.message/",
            ))
            .and(body_string_contains("org.matrix.msc3245.voice"))
            .and(body_string_contains("org.matrix.msc1767.audio"))
            .and(body_string_contains("\"duration\":4200"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$voice:localhost" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let reg = Registry::default();
        let room = RoomId::from(ROOM);
        let request = RequestId::next();
        let timeline = registry::current(&reg, &ctx, &room).await.unwrap();
        let (mut items, diffs) = timeline.subscribe().await;
        let mut diffs = pin!(diffs);
        let voice = VoiceMeta {
            duration_ms: 4200,
            waveform: vec![0.0, 0.5, 1.5, -1.0],
        };

        send(
            &reg,
            Upload::voice(request, room, vec![1, 2, 3, 4], voice, None),
            &ctx,
        )
        .await;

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
        assert_eq!(
            sent.ok(),
            Some(true),
            "the voice message was not sent: {sequence:?}"
        );
    }

    #[tokio::test]
    async fn send_voice_rejects_empty() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();
        let voice = VoiceMeta {
            duration_ms: 1000,
            waveform: vec![0.5],
        };

        send(
            &Registry::default(),
            Upload::voice(request, RoomId::from(ROOM), Vec::new(), voice, None),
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
                kind: ErrorKind::Other("empty file".to_owned()),
            })
        );
    }

    #[test]
    fn voice_info_clamps_and_caps_the_waveform() {
        let waveform = vec![0.25; MAX_WAVEFORM + 5];
        let info = voice_info(
            VoiceMeta {
                duration_ms: 1500,
                waveform,
            },
            UInt::new(4),
        );

        assert!(matches!(
            info,
            AttachmentInfo::Voice(info)
                if info.duration == Some(Duration::from_millis(1500))
                    && info.size == UInt::new(4)
                    && info.waveform.as_ref().map(Vec::len) == Some(MAX_WAVEFORM)
        ));
    }

    #[test]
    fn info_follows_the_mime_family() {
        let size = UInt::new(4);
        assert!(matches!(
            info_for("image/png", size, None),
            AttachmentInfo::Image(info) if info.size == size
        ));
        assert!(matches!(
            info_for("Video/mp4", size, None),
            AttachmentInfo::Video(info) if info.size == size
        ));
        assert!(matches!(
            info_for("audio/ogg", size, None),
            AttachmentInfo::Audio(info) if info.size == size
        ));
        assert!(matches!(
            info_for("application/pdf", size, None),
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

    /// The PNG bytes of an image.
    fn png(img: &DynamicImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        img.write_to(Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn image_meta_reads_size_and_blurhash() {
        let bytes = png(&DynamicImage::from(RgbaImage::from_pixel(
            100,
            50,
            Rgba([10, 200, 30, 255]),
        )));

        let meta = image_meta(&bytes).unwrap();

        assert_eq!((meta.width, meta.height), (100, 50));
        // 4×3 components: one size, one maximum, four for the DC and two per AC component.
        assert_eq!(meta.blurhash.as_deref().map(str::len), Some(28));
        assert!(meta.thumbnail.is_none());
    }

    #[test]
    fn png_with_alpha_gets_a_png_thumbnail() {
        let bytes = png(&DynamicImage::from(RgbaImage::from_fn(
            2000,
            1000,
            |x, y| Rgba([(x % 256) as u8, (y % 256) as u8, 90, 128]),
        )));

        let thumb = image_meta(&bytes).unwrap().thumbnail.unwrap();

        assert_eq!(thumb.mime, "image/png");
        assert!(thumb.data.starts_with(b"\x89PNG"), "{thumb:?}");
        assert!(thumb.width <= 800 && thumb.height <= 600, "{thumb:?}");
        assert!(thumb.data.len() < bytes.len());
    }

    #[test]
    fn info_for_fills_image_meta() {
        let meta = ImageMeta {
            width: 3,
            height: 2,
            blurhash: Some("LEHV6nWB2yk8".to_owned()),
            thumbnail: None,
            is_animated: Some(true),
        };

        let info = info_for("image/png", UInt::new(4), Some(&meta));

        assert!(matches!(
            info,
            AttachmentInfo::Image(info)
                if info.width == Some(uint!(3))
                    && info.height == Some(uint!(2))
                    && info.blurhash.as_deref() == Some("LEHV6nWB2yk8")
                    && info.is_animated == Some(true)
        ));
    }

    /// A GIF of `frames` solid 4×4 frames, as the encoder writes them.
    fn gif(frames: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder
                .encode_frames((0..frames).map(|shade| {
                    let red = u8::try_from(shade * 80).unwrap_or(u8::MAX);
                    Frame::new(RgbaImage::from_pixel(4, 4, Rgba([red, 20, 30, 255])))
                }))
                .unwrap();
        }
        bytes
    }

    #[test]
    fn animated_gif_is_animated() {
        let bytes = gif(2);

        assert_eq!(animation_of(ImageFormat::Gif, &bytes), Some(true));
        assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(true));
    }

    #[test]
    fn still_gif_is_not_animated() {
        let bytes = gif(1);

        assert_eq!(animation_of(ImageFormat::Gif, &bytes), Some(false));
        assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(false));
    }

    #[test]
    fn png_is_not_animated() {
        let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
            4,
            4,
            Rgb([200, 120, 40]),
        )));

        assert_eq!(animation_of(ImageFormat::Png, &bytes), Some(false));
        assert_eq!(image_meta(&bytes).unwrap().is_animated, Some(false));
    }

    #[test]
    fn jpeg_has_no_animation_flag() {
        let mut bytes = Vec::new();
        DynamicImage::from(RgbImage::from_pixel(4, 4, Rgb([200, 120, 40])))
            .write_to(Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .unwrap();

        assert_eq!(animation_of(ImageFormat::Jpeg, &bytes), None);
        assert_eq!(image_meta(&bytes).unwrap().is_animated, None);
    }

    #[tokio::test]
    async fn svg_has_no_meta() {
        let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
            10,
            10,
            Rgb([1, 2, 3]),
        )));

        // The same bytes are read as a PNG, so the SVG answer comes from the type alone.
        assert!(image_meta_for("image/png", &bytes).await.is_some());
        assert!(image_meta_for("image/svg+xml", &bytes).await.is_none());
    }

    /// A JPEG of `width`×`height` whose Exif holds `orientation` (the TIFF orientation tag).
    fn jpeg_with_orientation(width: u32, height: u32, orientation: u16) -> Vec<u8> {
        let mut jpeg = Vec::new();
        DynamicImage::from(RgbImage::from_pixel(width, height, Rgb([200, 120, 40])))
            .write_to(Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .unwrap();
        // "Exif\0\0", then a big-endian TIFF: its header, one IFD with the orientation entry
        // (SHORT, count 1, left-justified value), and no next IFD.
        let mut payload = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
        payload.extend_from_slice(&1u16.to_be_bytes());
        payload.extend_from_slice(&0x0112u16.to_be_bytes());
        payload.extend_from_slice(&3u16.to_be_bytes());
        payload.extend_from_slice(&1u32.to_be_bytes());
        payload.extend_from_slice(&[(orientation >> 8) as u8, orientation as u8, 0, 0]);
        payload.extend_from_slice(&0u32.to_be_bytes());
        // An APP1 segment right after SOI (FF D8); its length counts itself.
        let length = u16::try_from(payload.len() + 2).unwrap();
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&payload);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn oriented_jpeg_reports_the_rotated_size() {
        // Stored 40×20; orientation 6 is a quarter turn, so it is reported 20×40.
        let turned = image_meta(&jpeg_with_orientation(40, 20, 6)).unwrap();
        assert_eq!((turned.width, turned.height), (20, 40));
        // Orientation 1 leaves the stored size alone.
        let upright = image_meta(&jpeg_with_orientation(40, 20, 1)).unwrap();
        assert_eq!((upright.width, upright.height), (40, 20));
    }

    #[test]
    fn big_image_gets_a_smaller_thumbnail() {
        // Opaque pixels: an RGB PNG, so the thumbnail is JPEG.
        let bytes = png(&DynamicImage::from(RgbImage::from_pixel(
            2000,
            1000,
            Rgb([200, 120, 40]),
        )));

        let thumb = image_meta(&bytes).unwrap().thumbnail.unwrap();

        assert!(thumb.width <= 800 && thumb.height <= 600, "{thumb:?}");
        assert_eq!(thumb.width, thumb.height * 2, "{thumb:?}");
        assert_eq!(thumb.mime, "image/jpeg");
        assert!(thumb.data.len() < bytes.len());
    }

    #[test]
    fn non_image_bytes_have_no_meta() {
        assert!(image_meta(b"not an image").is_none());
    }
}
