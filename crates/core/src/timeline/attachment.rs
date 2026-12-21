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
    /// The thread root when the file goes into a thread; `None` for the main timeline.
    pub thread: Option<EventId>,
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
            thread: None,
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
        thread,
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

    let (timeline, returned_to_live) = match thread {
        Some(root) => {
            let timeline = registry::thread(reg, ctx, &room, &root)
                .await
                .map_err(|failure| failure.kind())?;
            (timeline, false)
        }
        None => registry::live_for_send(reg, ctx, &room)
            .await
            .map_err(|err| err.kind())?,
    };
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
mod tests;
