//! The GStreamer side of the video player: a `playbin` that plays a file, or bytes fed from memory
//! through an `appsrc`, and an `appsink` that hands each frame to iced as RGBA.
//!
//! Nothing here is public: [`super::VideoPlayer`] wraps [`Engine`]. The pure helpers
//! ([`chunk`], [`copy_rgba_rows`]) are the only parts that tests can reach without a pipeline.

use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use gst::prelude::*;
use gst_video::prelude::VideoFrameExt;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use iced::widget::image::Handle;
use url::Url;

use super::{ControlMessage, VideoSource, VideoStatus};

/// The most bytes fed to the pipeline at once (64 KiB).
const CHUNK: usize = 64 * 1024;

/// The result of starting GStreamer, kept so that it starts once.
static INIT: OnceLock<Result<(), String>> = OnceLock::new();

/// A frame as iced takes it: RGBA rows packed without padding.
struct Frame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// A running playback. Dropping it without [`Engine::stop`] leaves the pipeline to GStreamer, so
/// the owner calls `stop` first.
pub(super) struct Engine {
    pipeline: gst::Element,
    bus: gst::Bus,
    /// The newest frame, written by the sink's streaming thread and taken by [`Engine::frame`].
    frames: Arc<Mutex<Option<Frame>>>,
    /// The handle of the last frame taken. It keeps its identity until a new frame replaces it.
    handle: Option<Handle>,
    size: Option<(u32, u32)>,
    /// The last position read, kept when a query fails.
    position_ms: u64,
    /// Whether the user asked the video to play.
    wanted_playing: bool,
    ended: bool,
    muted: bool,
    error: Option<String>,
}

impl Engine {
    /// Starts GStreamer if it is not started, then opens `source` paused on its first frame.
    pub(super) fn open(source: VideoSource) -> Result<Self, String> {
        init()?;
        let (uri, bytes) = match source {
            VideoSource::File(path) => {
                let url = Url::from_file_path(&path)
                    .map_err(|()| "the video path is not absolute".to_owned())?;
                (url.to_string(), None)
            }
            VideoSource::Bytes(bytes) => ("appsrc://".to_owned(), Some(bytes)),
        };

        let pipeline = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|_| "the video player could not be built".to_owned())?;

        if let Some(bytes) = bytes {
            let _ = pipeline.connect("source-setup", false, move |values| {
                let element = values.get(1)?.get::<gst::Element>().ok()?;
                let appsrc = element.dynamic_cast::<gst_app::AppSrc>().ok()?;
                feed_from_memory(&appsrc, Arc::clone(&bytes));
                None
            });
        }

        let frames = Arc::new(Mutex::new(None));
        let on_sample = Arc::clone(&frames);
        let on_preroll = Arc::clone(&frames);
        let sink = gst_app::AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "RGBA")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .sync(true)
            .build();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Error)?;
                    store_frame(&sample, &on_sample)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Error)?;
                    store_frame(&sample, &on_preroll)
                })
                .build(),
        );
        pipeline.set_property("video-sink", sink.upcast_ref::<gst::Element>());

        let bus = pipeline
            .bus()
            .ok_or_else(|| "the video player has no bus".to_owned())?;
        pipeline
            .set_state(gst::State::Paused)
            .map_err(|_| "the video could not start".to_owned())?;

        Ok(Self {
            pipeline,
            bus,
            frames,
            handle: None,
            size: None,
            position_ms: 0,
            wanted_playing: false,
            ended: false,
            muted: false,
            error: None,
        })
    }

    /// The playback as the controls show it. Drains the bus first.
    pub(super) fn status(&mut self) -> VideoStatus {
        self.drain_bus();
        if let Some(position) = self.pipeline.query_position::<gst::ClockTime>() {
            self.position_ms = position.mseconds();
        }
        VideoStatus {
            playing: self.wanted_playing && !self.ended && self.error.is_none(),
            position_ms: self.position_ms,
            duration_ms: self.duration_ms(),
            muted: self.muted,
            ended: self.ended,
            size: self.size,
        }
    }

    /// The error that stopped the playback, if any.
    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The current frame, `None` before the first one. A new frame replaces the handle; otherwise
    /// the same handle is returned, so iced keeps the uploaded image.
    pub(super) fn frame(&mut self) -> Option<Handle> {
        let fresh = self.frames.lock().ok().and_then(|mut slot| slot.take());
        if let Some(frame) = fresh {
            self.size = Some((frame.width, frame.height));
            self.handle = Some(Handle::from_rgba(frame.width, frame.height, frame.rgba));
        }
        self.handle.clone()
    }

    /// Applies a control from the controls.
    pub(super) fn apply(&mut self, message: ControlMessage) {
        match message {
            ControlMessage::TogglePlay => {
                if self.wanted_playing {
                    self.wanted_playing = false;
                    let _ = self.pipeline.set_state(gst::State::Paused);
                } else {
                    if self.ended {
                        self.ended = false;
                        self.seek_to(0);
                    }
                    self.wanted_playing = true;
                    if self.pipeline.set_state(gst::State::Playing).is_err() {
                        self.fail("playback could not start");
                    }
                }
            }
            ControlMessage::Seek(fraction) => {
                if let Some(total) = self.duration_ms() {
                    let target = (total as f64 * f64::from(fraction.clamp(0.0, 1.0))) as u64;
                    self.seek_to(target);
                }
            }
            ControlMessage::ToggleMute => {
                self.muted = !self.muted;
                self.pipeline.set_property("mute", self.muted);
            }
        }
    }

    /// Stops the pipeline and releases its resources.
    pub(super) fn stop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }

    /// The length of the video, `None` while GStreamer has not read it.
    fn duration_ms(&self) -> Option<u64> {
        self.pipeline
            .query_duration::<gst::ClockTime>()
            .map(|duration| duration.mseconds())
    }

    /// Seeks to `position_ms` and keeps the position the controls show.
    fn seek_to(&mut self, position_ms: u64) {
        let target = gst::ClockTime::from_mseconds(position_ms);
        if self
            .pipeline
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, target)
            .is_ok()
        {
            self.position_ms = position_ms;
        }
    }

    /// Reads the messages of the bus without waiting: the end of the stream and the errors.
    fn drain_bus(&mut self) {
        while let Some(message) = self.bus.pop() {
            match message.view() {
                gst::MessageView::Eos(_) => {
                    self.ended = true;
                    self.wanted_playing = false;
                    if let Some(total) = self.duration_ms() {
                        self.position_ms = total;
                    }
                    let _ = self.pipeline.set_state(gst::State::Paused);
                }
                gst::MessageView::Error(error) => {
                    let code = error.error().code();
                    self.fail(&format!("playback failed (code {code})"));
                }
                _ => {}
            }
        }
    }

    /// Stops the playback and keeps `reason` for [`Engine::error`].
    fn fail(&mut self, reason: &str) {
        self.wanted_playing = false;
        self.error.get_or_insert_with(|| reason.to_owned());
        let _ = self.pipeline.set_state(gst::State::Paused);
    }
}

/// Starts GStreamer once. The error text is kept, so every later open fails the same way.
fn init() -> Result<(), String> {
    INIT.get_or_init(|| gst::init().map_err(|_| "GStreamer could not start".to_owned()))
        .clone()
}

/// Feeds the bytes of a video to `appsrc`, in chunks, as the pipeline asks for them.
fn feed_from_memory(appsrc: &gst_app::AppSrc, bytes: Arc<[u8]>) {
    appsrc.set_stream_type(gst_app::AppStreamType::RandomAccess);
    appsrc.set_size(bytes.len() as i64);
    let offset = Arc::new(Mutex::new(0_usize));
    let needed_offset = Arc::clone(&offset);
    let seek_offset = Arc::clone(&offset);
    let needed = Arc::clone(&bytes);
    appsrc.set_callbacks(
        gst_app::AppSrcCallbacks::builder()
            .need_data(move |src, requested| {
                let Ok(mut at) = needed_offset.lock() else {
                    return;
                };
                let range = chunk(*at, needed.len(), requested as usize);
                let Some(part) = needed.get(range.clone()) else {
                    return;
                };
                if part.is_empty() {
                    let _ = src.end_of_stream();
                    return;
                }
                *at = range.end;
                let _ = src.push_buffer(gst::Buffer::from_slice(part.to_vec()));
            })
            .seek_data(move |_src, position| {
                let Ok(mut at) = seek_offset.lock() else {
                    return false;
                };
                *at = position as usize;
                true
            })
            .build(),
    );
}

/// Copies the frame of `sample` into the slot, for iced. Errors stop the streaming.
fn store_frame(
    sample: &gst::Sample,
    slot: &Mutex<Option<Frame>>,
) -> Result<gst::FlowSuccess, gst::FlowError> {
    let caps = sample.caps().ok_or(gst::FlowError::Error)?;
    let info = gst_video::VideoInfo::from_caps(caps).map_err(|_| gst::FlowError::Error)?;
    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info)
        .map_err(|_| gst::FlowError::Error)?;
    let stride = frame
        .plane_stride()
        .first()
        .and_then(|stride| usize::try_from(*stride).ok())
        .ok_or(gst::FlowError::Error)?;
    let data = frame.plane_data(0).map_err(|_| gst::FlowError::Error)?;
    let rgba =
        copy_rgba_rows(data, stride, frame.width(), frame.height()).ok_or(gst::FlowError::Error)?;
    if let Ok(mut current) = slot.lock() {
        *current = Some(Frame {
            width: frame.width(),
            height: frame.height(),
            rgba,
        });
    }
    Ok(gst::FlowSuccess::Ok)
}

/// The part of the input the next push takes: from `offset`, at most `requested` bytes (0 means
/// no hint, so one chunk), never more than [`CHUNK`], never past `len`. Empty at the end.
fn chunk(offset: usize, len: usize, requested: usize) -> Range<usize> {
    let size = if requested == 0 {
        CHUNK
    } else {
        requested.min(CHUNK)
    };
    let start = offset.min(len);
    let end = start.saturating_add(size).min(len);
    start..end
}

/// Copies the rows of an RGBA frame into a packed buffer, dropping the padding after each row.
/// `None` when the frame is empty, when a row is shorter than its pixels, or when `src` is too
/// short for the rows.
fn copy_rgba_rows(src: &[u8], stride: usize, width: u32, height: u32) -> Option<Vec<u8>> {
    let row = (width as usize).checked_mul(4)?;
    let rows = height as usize;
    if row == 0 || rows == 0 || stride < row {
        return None;
    }
    let mut out = Vec::with_capacity(row.checked_mul(rows)?);
    for index in 0..rows {
        let start = index.checked_mul(stride)?;
        let line = src.get(start..start.checked_add(row)?)?;
        out.extend_from_slice(line);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunk_is_at_most_the_chunk_size_and_never_past_the_end() {
        assert_eq!(chunk(0, 10, 0), 0..10);
        assert_eq!(chunk(0, 200_000, 0), 0..CHUNK);
        assert_eq!(chunk(0, 200_000, 4_096), 0..4_096);
        assert_eq!(chunk(0, 200_000, usize::MAX), 0..CHUNK);
        assert_eq!(chunk(CHUNK, 200_000, 0), CHUNK..2 * CHUNK);
        assert_eq!(chunk(199_990, 200_000, 0), 199_990..200_000);
    }

    #[test]
    fn a_chunk_past_the_end_is_empty() {
        assert_eq!(chunk(10, 10, 0), 10..10);
        assert_eq!(chunk(50, 10, 0), 10..10);
        assert!(chunk(0, 0, 0).is_empty());
    }

    #[test]
    fn rgba_rows_are_packed_without_the_padding() {
        // Two pixels per row (8 bytes), a stride of 12: four bytes of padding after each row.
        let src: Vec<u8> = vec![
            1, 2, 3, 4, 5, 6, 7, 8, 90, 90, 90, 90, //
            9, 10, 11, 12, 13, 14, 15, 16, 91, 91, 91, 91,
        ];
        let packed = copy_rgba_rows(&src, 12, 2, 2);
        assert_eq!(
            packed,
            Some(vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16])
        );
    }

    #[test]
    fn rgba_rows_without_padding_are_copied_as_they_are() {
        let src: Vec<u8> = (0..16).collect();
        assert_eq!(copy_rgba_rows(&src, 8, 2, 2), Some(src));
    }

    #[test]
    fn a_frame_that_does_not_fit_its_bytes_is_refused() {
        let src = vec![0_u8; 15];
        assert_eq!(copy_rgba_rows(&src, 8, 2, 2), None);
        assert_eq!(copy_rgba_rows(&src, 4, 2, 2), None);
        assert_eq!(copy_rgba_rows(&src, 8, 0, 2), None);
        assert_eq!(copy_rgba_rows(&src, 8, 2, 0), None);
    }

    /// Waits until `done` holds, polling the engine, for at most `limit`. Panics with `what`
    /// when the time runs out or an error stops the playback.
    fn wait_until(
        engine: &mut Engine,
        limit: std::time::Duration,
        what: &str,
        done: impl Fn(&VideoStatus) -> bool,
    ) -> VideoStatus {
        let deadline = std::time::Instant::now() + limit;
        loop {
            let _ = engine.frame();
            let status = engine.status();
            assert!(
                engine.error().is_none(),
                "{what}: error {:?}",
                engine.error()
            );
            if done(&status) {
                return status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{what}: timed out with {status:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Plays `source` for a real clip: a frame of 160x120, a length of about 2 s, the position
    /// moving, then a seek to the middle that lands past 800 ms.
    fn smoke_one(source: VideoSource, label: &str) {
        let mut engine = Engine::open(source).expect("open");
        engine.apply(ControlMessage::TogglePlay);
        let limit = std::time::Duration::from_secs(10);
        let first = wait_until(&mut engine, limit, label, |status| {
            status.size == Some((160, 120))
                && status.duration_ms.is_some()
                && status.position_ms > 0
        });
        let duration = first.duration_ms.expect("a length");
        assert!(
            (1_700..=2_300).contains(&duration),
            "{label}: length {duration} ms"
        );
        engine.apply(ControlMessage::Seek(0.5));
        let after = wait_until(
            &mut engine,
            std::time::Duration::from_secs(2),
            label,
            |status| status.position_ms >= 800,
        );
        assert!(after.position_ms >= 800, "{label}: {after:?}");
        engine.stop();
    }

    #[test]
    #[ignore = "plays a real file: set LATTICE_VIDEO_SMOKE"]
    fn smoke_plays_file_and_bytes() {
        let Some(path) = std::env::var_os("LATTICE_VIDEO_SMOKE") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        let bytes = std::fs::read(&path).expect("read the smoke clip");
        smoke_one(VideoSource::File(path), "file");
        smoke_one(VideoSource::Bytes(Arc::from(bytes)), "bytes");
    }
}
