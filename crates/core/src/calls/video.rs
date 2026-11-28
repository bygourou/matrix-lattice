//! Video of a call (8.2b): the local camera as one running capture that feeds the latest-frame
//! channel ([`VideoFrames`]), the remote video tracks decoded into that channel, and, with the
//! `calls` feature, the camera track published in the call.
//!
//! Frames never go through the event broadcast: they only go to the watch channel, which keeps the
//! newest frame of each track. Each writer (a local capture or a remote decoder) has a unique id,
//! and the [`VideoChannel`] records which writer owns each entry: only the owner writes or removes
//! it, and the newest claim wins. A [`Shared`] flag stops the writer before its entry is removed,
//! so a frame still in flight never brings it back.
//!
//! The pure helpers are not feature-gated, so they are tested in every build. Without the `calls`
//! feature the LiveKit glue is not built, and the items only it uses are unused.

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

#[cfg(feature = "calls")]
use futures_util::StreamExt;
#[cfg(feature = "calls")]
use livekit::options::TrackPublishOptions;
#[cfg(feature = "calls")]
use livekit::prelude::{
    LocalTrack, LocalTrackPublication, LocalVideoTrack, RemoteVideoTrack, TrackSid, TrackSource,
};
#[cfg(feature = "calls")]
use livekit::webrtc::native::yuv_helper;
#[cfg(feature = "calls")]
use livekit::webrtc::video_frame::{I420Buffer, VideoBuffer, VideoFrame, VideoRotation};
#[cfg(feature = "calls")]
use livekit::webrtc::video_source::native::NativeVideoSource;
#[cfg(feature = "calls")]
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
#[cfg(feature = "calls")]
use livekit::webrtc::video_stream::native::NativeVideoStream;
#[cfg(feature = "calls")]
use livekit::webrtc::video_track::RtcVideoTrack;
#[cfg(feature = "calls")]
use tokio::runtime::Handle;

use super::CallsError;
use crate::api::RoomId;
#[cfg(feature = "calls")]
use crate::api::calls::VideoSource;
use crate::api::calls::{VideoFrameVm, VideoFrames, VideoKey};
use crate::ports::{CameraCapture, CameraSource, RgbaFrame, ScreenCapture, ScreenSource};

/// How many captured frames may wait for the pump: a full queue drops the new frame in the capture.
const FRAME_QUEUE: usize = 2;
/// The resolution of the published camera track.
#[cfg(feature = "calls")]
const CAMERA_RESOLUTION: VideoResolution = VideoResolution {
    width: 1280,
    height: 720,
};

/// The resolution hint of the published screen track. The encoder is set up for it; the frames
/// are converted at their own size, so a window of another size is sent as it is.
#[cfg(feature = "calls")]
const SCREEN_RESOLUTION: VideoResolution = VideoResolution {
    width: 1920,
    height: 1080,
};

/// The id of the next writer. Ids are unique for the whole process, so two channels never mix them.
static NEXT_WRITER: AtomicU64 = AtomicU64::new(1);

/// Whether the RGBA frame of `width` x `height` pixels with `len` bytes is well formed: both sides
/// are set and the bytes are exactly four per pixel.
pub(crate) fn frame_is_valid(width: u32, height: u32, len: usize) -> bool {
    width > 0
        && height > 0
        && (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(len)
}

/// Removes the entries of `room` from `map`. Returns whether something was removed.
pub(crate) fn remove_room(map: &mut BTreeMap<VideoKey, VideoFrameVm>, room: &RoomId) -> bool {
    let before = map.len();
    map.retain(|key, _| &key.room != room);
    map.len() != before
}

/// Removes the entries of the device `identity` in `room` from `map`, and no other.
/// Returns whether something was removed.
pub(crate) fn remove_participant(
    map: &mut BTreeMap<VideoKey, VideoFrameVm>,
    room: &RoomId,
    identity: &str,
) -> bool {
    let before = map.len();
    map.retain(|key, _| !(&key.room == room && key.participant == identity));
    map.len() != before
}

/// Applies `change` to a copy of the channel's map, and publishes the copy only when `change`
/// reports a change. Returns whether it was published.
fn update(
    frames: &watch::Sender<VideoFrames>,
    change: impl FnOnce(&mut BTreeMap<VideoKey, VideoFrameVm>) -> bool,
) -> bool {
    frames.send_if_modified(|current| {
        let mut map = (**current).clone();
        let changed = change(&mut map);
        if changed {
            *current = Arc::new(map);
        }
        changed
    })
}

/// The latest-frame channel of one core, with the owner of each entry. Cheap to clone: every clone
/// writes to the same channel and the same owners.
#[derive(Clone, Debug)]
pub(crate) struct VideoChannel {
    frames: watch::Sender<VideoFrames>,
    /// The writer id that owns each entry. Only the owner writes it or removes it.
    owners: Arc<StdMutex<HashMap<VideoKey, u64>>>,
}

impl VideoChannel {
    /// A channel over `frames`, with no owner yet.
    pub(crate) fn new(frames: watch::Sender<VideoFrames>) -> Self {
        Self {
            frames,
            owners: Arc::default(),
        }
    }

    /// The watch channel the frames are published on.
    #[cfg(test)]
    pub(crate) fn frames(&self) -> &watch::Sender<VideoFrames> {
        &self.frames
    }

    /// The owner map, locked. Always taken before the frames are published (lock order).
    fn owners(&self) -> MutexGuard<'_, HashMap<VideoKey, u64>> {
        self.owners.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives `key` to the writer `shared`: the newest claim wins over an older one.
    fn claim(&self, key: &VideoKey, shared: &Shared) {
        self.owners().insert(key.clone(), shared.id);
    }

    /// Writes `frame` as the newest frame of `key`, unless `shared` is closed or does not own `key`:
    /// a writer only writes the entries it claimed. Returns whether the frame was written.
    fn write(&self, key: &VideoKey, shared: &Shared, frame: VideoFrameVm) -> bool {
        let owners = self.owners();
        let open = shared.open.lock().unwrap_or_else(PoisonError::into_inner);
        if !*open || owners.get(key) != Some(&shared.id) {
            return false;
        }
        self.frames.send_modify(|current| {
            let mut map = (**current).clone();
            map.insert(key.clone(), frame);
            *current = Arc::new(map);
        });
        true
    }

    /// Closes the writer `shared`, then removes the entry of `key` when `shared` still owns it.
    /// An entry that a newer writer has claimed is left alone.
    fn close(&self, key: &VideoKey, shared: &Shared) {
        shut(shared);
        let mut owners = self.owners();
        if owners.get(key) != Some(&shared.id) {
            return;
        }
        owners.remove(key);
        update(&self.frames, |map| map.remove(key).is_some());
    }

    /// Removes every entry of `room`: the call of `room` ended.
    pub(crate) fn clear_room(&self, room: &RoomId) {
        let mut owners = self.owners();
        owners.retain(|key, _| &key.room != room);
        update(&self.frames, |map| remove_room(map, room));
    }

    /// Removes the entries of the device `identity` in `room`.
    fn remove_participant(&self, room: &RoomId, identity: &str) {
        let mut owners = self.owners();
        owners.retain(|key, _| !(&key.room == room && key.participant == identity));
        update(&self.frames, |map| remove_participant(map, room, identity));
    }
}

/// What a writer shares with its pump or decoder task: its id, whether it still writes, and (with
/// the `calls` feature) the LiveKit source of the camera track its frames are pushed to.
struct Shared {
    /// Unique for the process: the owner of an entry is recorded by this id.
    id: u64,
    /// False once the writer is closed: no frame is written after that.
    open: StdMutex<bool>,
    /// Set when the capture ended on its own (its frames channel closed), before the end is signalled.
    ended: AtomicBool,
    /// The LiveKit source of the published camera, when there is one.
    #[cfg(feature = "calls")]
    source: StdMutex<Option<NativeVideoSource>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            id: NEXT_WRITER.fetch_add(1, Ordering::Relaxed),
            open: StdMutex::new(true),
            ended: AtomicBool::new(false),
            #[cfg(feature = "calls")]
            source: StdMutex::new(None),
        }
    }
}

/// Stops the writer of `shared`: from now on it writes no frame.
fn shut(shared: &Shared) {
    *shared.open.lock().unwrap_or_else(PoisonError::into_inner) = false;
}

/// One running local camera capture: the preview, or the camera of a call. Its frames are the
/// newest frame of `key`. Dropping it stops the capture and removes that entry (if it still owns it).
pub(crate) struct LocalCamera {
    key: VideoKey,
    channel: VideoChannel,
    shared: Arc<Shared>,
    /// Notified when this capture ends on its own; the call then stops the camera.
    ended: Arc<Notify>,
    /// Keeps the capture running: dropped (so stopped) with the camera.
    _capture: CameraCapture,
    pump: JoinHandle<()>,
}

impl LocalCamera {
    /// Starts capturing `device` (`None` is the default camera) and writes its frames as `key`. When
    /// the capture ends on its own, `ended` is notified (see [`LocalCamera::has_ended`]). The port's
    /// start may block (the camera opens on its own thread), so it runs on the blocking pool. Fails
    /// with `CameraUnavailable` when the camera cannot start.
    pub(crate) async fn start(
        source: &Arc<dyn CameraSource>,
        device: Option<&str>,
        key: VideoKey,
        channel: VideoChannel,
        ended: Arc<Notify>,
    ) -> Result<LocalCamera, CallsError> {
        let (tx, rx) = mpsc::channel(FRAME_QUEUE);
        let port = Arc::clone(source);
        let device = device.map(str::to_owned);
        let capture =
            match tokio::task::spawn_blocking(move || port.start(device.as_deref(), tx)).await {
                Ok(Ok(capture)) => capture,
                Ok(Err(err)) => {
                    warn!("cannot start the camera: {err}");
                    return Err(CallsError::CameraUnavailable);
                }
                Err(err) => {
                    warn!("the camera start did not finish: {err}");
                    return Err(CallsError::CameraUnavailable);
                }
            };
        let shared = Arc::new(Shared::new());
        channel.claim(&key, &shared);
        let pump = tokio::spawn(pump(
            rx,
            key.clone(),
            channel.clone(),
            Arc::clone(&shared),
            Some(Arc::clone(&ended)),
        ));
        Ok(LocalCamera {
            key,
            channel,
            shared,
            ended,
            _capture: capture,
            pump,
        })
    }

    /// The key the frames of this camera are written under.
    pub(crate) fn key(&self) -> &VideoKey {
        &self.key
    }

    /// The signal notified when this capture ends on its own. A restart passes it on.
    pub(crate) fn ended(&self) -> Arc<Notify> {
        Arc::clone(&self.ended)
    }

    /// Whether the capture ended on its own (the port closed its frames). Its entry is gone then;
    /// the camera must be stopped.
    pub(crate) fn has_ended(&self) -> bool {
        self.shared.ended.load(Ordering::SeqCst)
    }

    /// Feeds the frames of this camera to `source`, the LiveKit source of the published track.
    #[cfg(feature = "calls")]
    pub(crate) fn attach(&self, source: NativeVideoSource) {
        *self
            .shared
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    /// Stops feeding the LiveKit source, and returns it (to move it to a new capture).
    #[cfg(feature = "calls")]
    pub(crate) fn detach(&self) -> Option<NativeVideoSource> {
        self.shared
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for LocalCamera {
    fn drop(&mut self) {
        // The pump stops first, then the entry goes: the capture stops with `_capture`.
        self.pump.abort();
        self.channel.close(&self.key, &self.shared);
    }
}

/// One running local screen capture: the screen share of a call. Its frames are the newest frame
/// of `key`. Dropping it stops the capture and removes that entry (if it still owns it).
pub(crate) struct LocalScreen {
    key: VideoKey,
    channel: VideoChannel,
    shared: Arc<Shared>,
    /// Notified when this capture ends on its own; the call then stops the share.
    ended: Arc<Notify>,
    /// Keeps the capture running: dropped (so stopped) with the screen.
    _capture: ScreenCapture,
    pump: JoinHandle<()>,
}

impl LocalScreen {
    /// Starts capturing `source` (an ID from the screen port) and writes its frames as `key`. When
    /// the capture ends on its own, `ended` is notified (see [`LocalScreen::has_ended`]). The port's
    /// start may block, so it runs on the blocking pool. Fails with `ScreenUnavailable` when the
    /// source cannot start.
    pub(crate) async fn start(
        source: &Arc<dyn ScreenSource>,
        id: &str,
        key: VideoKey,
        channel: VideoChannel,
        ended: Arc<Notify>,
    ) -> Result<LocalScreen, CallsError> {
        let (tx, rx) = mpsc::channel(FRAME_QUEUE);
        let port = Arc::clone(source);
        let id = id.to_owned();
        let capture = match tokio::task::spawn_blocking(move || port.start(&id, tx)).await {
            Ok(Ok(capture)) => capture,
            Ok(Err(err)) => {
                warn!("cannot start the screen share: {err}");
                return Err(CallsError::ScreenUnavailable);
            }
            Err(err) => {
                warn!("the screen share start did not finish: {err}");
                return Err(CallsError::ScreenUnavailable);
            }
        };
        let shared = Arc::new(Shared::new());
        channel.claim(&key, &shared);
        let pump = tokio::spawn(pump(
            rx,
            key.clone(),
            channel.clone(),
            Arc::clone(&shared),
            Some(Arc::clone(&ended)),
        ));
        Ok(LocalScreen {
            key,
            channel,
            shared,
            ended,
            _capture: capture,
            pump,
        })
    }

    /// Whether the capture ended on its own (the port closed its frames). Its entry is gone then;
    /// the share must be stopped.
    pub(crate) fn has_ended(&self) -> bool {
        self.shared.ended.load(Ordering::SeqCst)
    }

    /// Stops this capture, then starts `id` in its place on the same key. The old capture is
    /// signalled to stop before the new one starts; its thread may linger up to one poll interval.
    /// The LiveKit source (when attached) moves to the new capture. On failure the old capture is
    /// gone and nothing runs: the caller unpublishes the track.
    pub(crate) async fn switch(
        self,
        source: &Arc<dyn ScreenSource>,
        id: &str,
        channel: VideoChannel,
    ) -> Result<LocalScreen, CallsError> {
        let key = self.key.clone();
        let ended = Arc::clone(&self.ended);
        #[cfg(feature = "calls")]
        let live = self.detach();
        drop(self);
        let next = LocalScreen::start(source, id, key, channel, ended).await?;
        #[cfg(feature = "calls")]
        if let Some(live) = live {
            next.attach(live);
        }
        Ok(next)
    }

    /// Feeds the frames of this screen to `source`, the LiveKit source of the published track.
    #[cfg(feature = "calls")]
    pub(crate) fn attach(&self, source: NativeVideoSource) {
        *self
            .shared
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    /// Stops feeding the LiveKit source, and returns it (to move it to a new capture).
    #[cfg(feature = "calls")]
    pub(crate) fn detach(&self) -> Option<NativeVideoSource> {
        self.shared
            .source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for LocalScreen {
    fn drop(&mut self) {
        // The pump stops first, then the entry goes: the capture stops with `_capture`.
        self.pump.abort();
        self.channel.close(&self.key, &self.shared);
    }
}

/// Moves the frames of the capture to the channel, for as long as the capture runs. A frame of
/// the wrong size is dropped. When the capture ends on its own (the camera failed), the entry goes
/// too, so the last frame does not stay on screen. `ended` (a screen) is notified then.
async fn pump(
    mut rx: mpsc::Receiver<RgbaFrame>,
    key: VideoKey,
    channel: VideoChannel,
    shared: Arc<Shared>,
    ended: Option<Arc<Notify>>,
) {
    while let Some(frame) = rx.recv().await {
        if !frame_is_valid(frame.width, frame.height, frame.data.len()) {
            debug!(
                "dropped a camera frame of {}x{} with {} bytes",
                frame.width,
                frame.height,
                frame.data.len()
            );
            continue;
        }
        #[cfg(feature = "calls")]
        {
            let source = shared
                .source
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(source) = source {
                push_to_track(&source, &frame);
            }
        }
        let vm = VideoFrameVm {
            width: frame.width,
            height: frame.height,
            rgba: Arc::from(frame.data),
        };
        channel.write(&key, &shared, vm);
    }
    shared.ended.store(true, Ordering::SeqCst);
    channel.close(&key, &shared);
    if let Some(ended) = ended {
        ended.notify_one();
    }
}

/// Converts an RGBA frame to I420 and captures it on the LiveKit source. Runs per frame on a runtime
/// thread: move it to `spawn_blocking` if profiling shows the cost.
#[cfg(feature = "calls")]
fn push_to_track(source: &NativeVideoSource, frame: &RgbaFrame) {
    let (width, height) = (frame.width, frame.height);
    let mut buffer = I420Buffer::new(width, height);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    yuv_helper::abgr_to_i420(
        &frame.data,
        width * 4,
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        width as i32,
        height as i32,
    );
    let _ = source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
}

/// Starts the camera `port` and publishes it in `live` as the camera track of this device. The
/// camera is returned with its publication; when either step fails, nothing is left running.
#[cfg(feature = "calls")]
pub(crate) async fn publish_camera(
    live: &livekit::Room,
    port: &Arc<dyn CameraSource>,
    key: VideoKey,
    device: Option<&str>,
    channel: VideoChannel,
    ended: Arc<Notify>,
) -> Result<(LocalCamera, LocalTrackPublication), CallsError> {
    let camera = LocalCamera::start(port, device, key, channel, ended).await?;
    let source = NativeVideoSource::new(CAMERA_RESOLUTION, false);
    let track =
        LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
    let options = TrackPublishOptions {
        source: TrackSource::Camera,
        ..Default::default()
    };
    let publication = live
        .local_participant()
        .publish_track(LocalTrack::Video(track), options)
        .await
        .map_err(|err| CallsError::Live(err.to_string()))?;
    camera.attach(source);
    Ok((camera, publication))
}

/// Starts the screen `source` and publishes it in `live` as the screen track of this device. The
/// screen is returned with its publication; when either step fails, nothing is left running.
#[cfg(feature = "calls")]
pub(crate) async fn publish_screen(
    live: &livekit::Room,
    source: &Arc<dyn ScreenSource>,
    key: VideoKey,
    id: &str,
    channel: VideoChannel,
    ended: Arc<Notify>,
) -> Result<(LocalScreen, LocalTrackPublication), CallsError> {
    let screen = LocalScreen::start(source, id, key, channel, ended).await?;
    // Screenshare: the encoder favours sharp text over frame rate (`is_screencast`).
    let track_source = NativeVideoSource::new(SCREEN_RESOLUTION, true);
    let track =
        LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(track_source.clone()));
    let options = TrackPublishOptions {
        source: TrackSource::Screenshare,
        ..Default::default()
    };
    let publication = live
        .local_participant()
        .publish_track(LocalTrack::Video(track), options)
        .await
        .map_err(|err| CallsError::Live(err.to_string()))?;
    screen.attach(track_source);
    Ok((screen, publication))
}

/// Starts the camera `port` for a legacy 1:1 call (its own peer connection, no room): the capture
/// fills a native source, and the camera is returned with the track to add to the peer connection.
/// Dropping the camera stops the capture.
#[cfg(feature = "calls")]
pub(crate) async fn start_legacy_camera(
    port: &Arc<dyn CameraSource>,
    device: Option<&str>,
    key: VideoKey,
    channel: VideoChannel,
    ended: Arc<Notify>,
) -> Result<(LocalCamera, RtcVideoTrack), CallsError> {
    let camera = LocalCamera::start(port, device, key, channel, ended).await?;
    let source = NativeVideoSource::new(CAMERA_RESOLUTION, false);
    let track =
        LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
    camera.attach(source);
    Ok((camera, track.rtc_track()))
}

/// A remote camera of a legacy 1:1 call: its frames are decoded into `key` until this is dropped,
/// and then the entry of `key` goes (see [`LegacyVideo::start`]).
#[cfg(feature = "calls")]
pub(crate) struct LegacyVideo {
    channel: VideoChannel,
    key: VideoKey,
    shared: Arc<Shared>,
    decoder: JoinHandle<()>,
}

#[cfg(feature = "calls")]
impl LegacyVideo {
    /// Decodes `track` into `key` from now on, on the tasks of `runtime`. Callable from any thread:
    /// libwebrtc fires `on_track` on its own thread, where `tokio::spawn` has no runtime to use.
    pub(crate) fn start(
        runtime: &Handle,
        channel: VideoChannel,
        key: VideoKey,
        track: RtcVideoTrack,
    ) -> Self {
        let shared = Arc::new(Shared::new());
        channel.claim(&key, &shared);
        let decoder = runtime.spawn(decode_rtc(
            track,
            key.clone(),
            channel.clone(),
            Arc::clone(&shared),
        ));
        Self {
            channel,
            key,
            shared,
            decoder,
        }
    }
}

#[cfg(feature = "calls")]
impl Drop for LegacyVideo {
    fn drop(&mut self) {
        self.decoder.abort();
        self.channel.close(&self.key, &self.shared);
    }
}

/// The remote video tracks of one call: each is decoded to RGBA by its own task, and its entry
/// goes when the track or its device goes. Dropping it stops the tasks and removes its own entries.
#[cfg(feature = "calls")]
pub(crate) struct RemoteVideos {
    room: RoomId,
    channel: VideoChannel,
    /// The decoder of each subscribed track, by device identity and track SID.
    tracks: HashMap<(String, TrackSid), RemoteTrackEntry>,
}

/// One decoded remote track: its entry, its writer, and its decoder task.
#[cfg(feature = "calls")]
struct RemoteTrackEntry {
    key: VideoKey,
    shared: Arc<Shared>,
    decoder: JoinHandle<()>,
}

#[cfg(feature = "calls")]
impl RemoteVideos {
    /// No track yet, for the call of `room`.
    pub(crate) fn new(room: RoomId, channel: VideoChannel) -> Self {
        Self {
            room,
            channel,
            tracks: HashMap::new(),
        }
    }

    /// Decodes the subscribed `track` of the device `identity`, from now on.
    pub(crate) fn subscribe(
        &mut self,
        identity: &str,
        sid: TrackSid,
        source: VideoSource,
        track: RemoteVideoTrack,
    ) {
        let key = VideoKey {
            room: self.room.clone(),
            participant: identity.to_owned(),
            source,
        };
        let decoder_key = key.clone();
        self.install(identity, sid, key, move |channel, shared| {
            tokio::spawn(decode_remote(track, decoder_key, channel, shared))
        });
    }

    /// Starts the decoder `decode` for the entry `key` of the track `sid` of the device `identity`.
    /// The decoders of the same key (another track of that device and source) are retired first:
    /// one key is written by one decoder only.
    fn install(
        &mut self,
        identity: &str,
        sid: TrackSid,
        key: VideoKey,
        decode: impl FnOnce(VideoChannel, Arc<Shared>) -> JoinHandle<()>,
    ) {
        let stale: Vec<(String, TrackSid)> = self
            .tracks
            .iter()
            .filter(|(_, entry)| entry.key == key)
            .map(|(track, _)| track.clone())
            .collect();
        for track in stale {
            if let Some(entry) = self.tracks.remove(&track) {
                retire(&self.channel, entry);
            }
        }
        let shared = Arc::new(Shared::new());
        self.channel.claim(&key, &shared);
        let decoder = decode(self.channel.clone(), Arc::clone(&shared));
        let entry = RemoteTrackEntry {
            key,
            shared,
            decoder,
        };
        if let Some(previous) = self.tracks.insert((identity.to_owned(), sid), entry) {
            retire(&self.channel, previous);
        }
    }

    /// Stops decoding the track `sid` of the device `identity`, and removes its entry.
    pub(crate) fn unsubscribe(&mut self, identity: &str, sid: TrackSid) {
        if let Some(entry) = self.tracks.remove(&(identity.to_owned(), sid)) {
            retire(&self.channel, entry);
        }
    }

    /// Stops every track of the device `identity`, and removes its entries.
    pub(crate) fn remove_participant(&mut self, identity: &str) {
        self.tracks.retain(|(owner, _), entry| {
            if owner.as_str() != identity {
                return true;
            }
            entry.decoder.abort();
            shut(&entry.shared);
            false
        });
        self.channel.remove_participant(&self.room, identity);
    }
}

/// Stops the decoder of `entry` and removes its entry, when this writer still owns it.
#[cfg(feature = "calls")]
fn retire(channel: &VideoChannel, entry: RemoteTrackEntry) {
    entry.decoder.abort();
    channel.close(&entry.key, &entry.shared);
}

#[cfg(feature = "calls")]
impl Drop for RemoteVideos {
    fn drop(&mut self) {
        // Each track closes its own entry: the entries of the other writers of the room stay.
        for (_, entry) in self.tracks.drain() {
            retire(&self.channel, entry);
        }
    }
}

/// Decodes the frames of a remote track into the entry of `key`, until the track ends or the
/// decoder is aborted. The conversion runs here, not in the room event loop.
#[cfg(feature = "calls")]
async fn decode_remote(
    track: RemoteVideoTrack,
    key: VideoKey,
    channel: VideoChannel,
    shared: Arc<Shared>,
) {
    decode_rtc(track.rtc_track(), key, channel, shared).await;
}

/// Decodes the frames of any remote video track (LiveKit or legacy 1:1), see [`decode_remote`].
#[cfg(feature = "calls")]
async fn decode_rtc(
    track: RtcVideoTrack,
    key: VideoKey,
    channel: VideoChannel,
    shared: Arc<Shared>,
) {
    let mut stream = NativeVideoStream::new(track);
    while let Some(frame) = stream.next().await {
        let i420 = frame.buffer.to_i420();
        channel.write(&key, &shared, i420_to_vm(&i420));
    }
}

/// Converts an I420 frame to RGBA8 with packed rows. Runs per frame on a runtime thread: move it to
/// `spawn_blocking` if profiling shows the cost.
#[cfg(feature = "calls")]
fn i420_to_vm(i420: &I420Buffer) -> VideoFrameVm {
    let (width, height) = (i420.width(), i420.height());
    let (stride_y, stride_u, stride_v) = i420.strides();
    let (y, u, v) = i420.data();
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    yuv_helper::i420_to_abgr(
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        &mut rgba,
        width * 4,
        width as i32,
        height as i32,
    );
    VideoFrameVm {
        width,
        height,
        rgba: Arc::from(rgba),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::calls::VideoSource;

    fn key(room: &str, participant: &str) -> VideoKey {
        VideoKey {
            room: RoomId::from(room),
            participant: participant.to_owned(),
            source: VideoSource::Camera,
        }
    }

    fn frame() -> VideoFrameVm {
        VideoFrameVm {
            width: 2,
            height: 2,
            rgba: Arc::from(vec![0u8; 16]),
        }
    }

    fn channel() -> VideoChannel {
        VideoChannel::new(watch::Sender::new(Arc::default()))
    }

    #[test]
    fn frame_is_valid_checks_length() {
        assert!(frame_is_valid(2, 2, 16));
        assert!(!frame_is_valid(2, 2, 15));
        assert!(!frame_is_valid(2, 2, 17));
        assert!(!frame_is_valid(0, 0, 0));
        assert!(!frame_is_valid(2, 0, 0));
        assert!(!frame_is_valid(u32::MAX, u32::MAX, usize::MAX));
    }

    #[test]
    fn remove_room_drops_only_that_room() {
        let mut map = BTreeMap::new();
        map.insert(key("!a:localhost", "@alice:localhost:PHONE"), frame());
        map.insert(key("!a:localhost", "@bob:localhost:LAPTOP"), frame());
        map.insert(key("!b:localhost", "@alice:localhost:PHONE"), frame());
        let room_a = RoomId::from("!a:localhost");

        assert!(remove_room(&mut map, &room_a));
        assert_eq!(map.len(), 1);
        assert!(map.contains_key(&key("!b:localhost", "@alice:localhost:PHONE")));
        assert!(!remove_room(&mut map, &room_a));
    }

    #[test]
    fn remove_participant_drops_only_that_one() {
        let mut map = BTreeMap::new();
        map.insert(key("!a:localhost", "@alice:localhost:PHONE"), frame());
        map.insert(key("!a:localhost", "@bob:localhost:LAPTOP"), frame());
        map.insert(key("!b:localhost", "@alice:localhost:PHONE"), frame());
        let room_a = RoomId::from("!a:localhost");

        assert!(remove_participant(
            &mut map,
            &room_a,
            "@alice:localhost:PHONE"
        ));
        assert_eq!(map.len(), 2);
        assert!(map.contains_key(&key("!a:localhost", "@bob:localhost:LAPTOP")));
        assert!(map.contains_key(&key("!b:localhost", "@alice:localhost:PHONE")));
        assert!(!remove_participant(
            &mut map,
            &room_a,
            "@alice:localhost:PHONE"
        ));
    }

    #[test]
    fn frame_debug_does_not_print_bytes() {
        let text = format!("{:?}", frame());
        assert!(text.contains("bytes: 16"), "{text}");
        assert!(!text.contains("0, 0"), "{text}");
    }

    #[test]
    fn old_writer_does_not_remove_newer_entry() {
        let channel = channel();
        let k = key("!a:localhost", "@alice:localhost:PHONE");
        let old = Shared::new();
        let new = Shared::new();
        channel.claim(&k, &old);
        assert!(channel.write(&k, &old, frame()));
        channel.claim(&k, &new);
        assert!(channel.write(&k, &new, frame()));

        channel.close(&k, &old);

        assert!(channel.frames().borrow().contains_key(&k));
        channel.close(&k, &new);
        assert!(!channel.frames().borrow().contains_key(&k));
    }

    #[test]
    fn old_writer_frame_is_rejected_after_a_newer_claim() {
        let channel = channel();
        let k = key("!a:localhost", "@alice:localhost:PHONE");
        let old = Shared::new();
        let new = Shared::new();
        channel.claim(&k, &old);
        channel.claim(&k, &new);

        assert!(!channel.write(&k, &old, frame()));
        assert!(channel.frames().borrow().is_empty());
        assert!(channel.write(&k, &new, frame()));
        assert!(channel.frames().borrow().contains_key(&k));
    }

    #[test]
    fn closed_writer_writes_no_frame() {
        let channel = channel();
        let k = key("!a:localhost", "@alice:localhost:PHONE");
        let writer = Shared::new();
        channel.claim(&k, &writer);
        shut(&writer);

        assert!(!channel.write(&k, &writer, frame()));
        assert!(channel.frames().borrow().is_empty());
    }

    #[test]
    fn writer_ignores_a_key_it_does_not_own() {
        let channel = channel();
        let k = key("!a:localhost", "@alice:localhost:PHONE");
        let writer = Shared::new();

        assert!(!channel.write(&k, &writer, frame()));
        assert!(channel.frames().borrow().is_empty());
        channel.claim(&k, &writer);
        assert!(channel.write(&k, &writer, frame()));
    }

    #[test]
    fn clear_room_drops_entries_and_owners_of_that_room() {
        let channel = channel();
        let k = key("!a:localhost", "@alice:localhost:PHONE");
        let writer = Shared::new();
        channel.claim(&k, &writer);
        assert!(channel.write(&k, &writer, frame()));

        channel.clear_room(&RoomId::from("!a:localhost"));

        assert!(channel.frames().borrow().is_empty());
        assert!(channel.owners().is_empty());
    }

    /// A remote track id for the tests.
    #[cfg(feature = "calls")]
    fn track_sid(name: &str) -> TrackSid {
        name.to_owned().try_into().expect("a track SID")
    }

    /// Two tracks of one device and source: the second one retires the first decoder, so the key
    /// has one writer only. Removing the second one leaves no entry and no writer that can write.
    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn remote_resubscribe_retires_old_decoder() {
        let channel = channel();
        let identity = "@alice:localhost:PHONE";
        let k = key("!a:localhost", identity);
        let mut remote = RemoteVideos::new(RoomId::from("!a:localhost"), channel.clone());
        let pending = |_: VideoChannel, _: Arc<Shared>| tokio::spawn(std::future::pending::<()>());

        let first = track_sid("TR_first");
        remote.install(identity, first.clone(), k.clone(), pending);
        let old = Arc::clone(&remote.tracks[&(identity.to_owned(), first)].shared);

        let second = track_sid("TR_second");
        remote.install(identity, second.clone(), k.clone(), pending);
        let new = Arc::clone(&remote.tracks[&(identity.to_owned(), second.clone())].shared);

        assert!(!*old.open.lock().unwrap(), "the old decoder is retired");
        assert!(
            !channel.write(&k, &old, frame()),
            "the old decoder writes nothing"
        );
        assert!(channel.write(&k, &new, frame()));
        assert!(channel.frames().borrow().contains_key(&k));

        remote.unsubscribe(identity, second);
        assert!(channel.frames().borrow().is_empty());
        assert!(channel.owners().is_empty());
        assert!(!channel.write(&k, &old, frame()));
        assert!(!channel.write(&k, &new, frame()));
    }

    #[cfg(feature = "calls")]
    #[test]
    fn i420_to_vm_converts_known_colors() {
        // Limited range: luma 16 is black and 235 is white; chroma 128 is neutral.
        let mut buffer = I420Buffer::new(2, 2);
        let (y, u, v) = buffer.data_mut();
        y.fill(16);
        u.fill(128);
        v.fill(128);
        let black = i420_to_vm(&buffer);
        assert!(
            black
                .rgba
                .chunks(4)
                .all(|px| px[0] <= 4 && px[1] <= 4 && px[2] <= 4)
        );

        let mut buffer = I420Buffer::new(2, 2);
        let (y, u, v) = buffer.data_mut();
        y.fill(235);
        u.fill(128);
        v.fill(128);
        let white = i420_to_vm(&buffer);
        assert!(
            white
                .rgba
                .chunks(4)
                .all(|px| px[0] >= 251 && px[1] >= 251 && px[2] >= 251)
        );
    }

    #[cfg(feature = "calls")]
    #[test]
    fn i420_to_vm_odd_size() {
        let buffer = I420Buffer::new(3, 3);
        let vm = i420_to_vm(&buffer);
        assert_eq!((vm.width, vm.height), (3, 3));
        assert_eq!(vm.rgba.len(), 3 * 3 * 4);
        assert!(frame_is_valid(vm.width, vm.height, vm.rgba.len()));
    }

    /// The source needs a Tokio runtime, so the test runs in one.
    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn push_to_track_accepts_matching_size() {
        let source = NativeVideoSource::new(
            VideoResolution {
                width: 2,
                height: 2,
            },
            false,
        );
        let frame = RgbaFrame {
            width: 2,
            height: 2,
            data: vec![200; 16],
        };
        push_to_track(&source, &frame);
    }

    /// libwebrtc fires `on_track` on a thread with no runtime entered: the decoder must start from
    /// there, on the handle of the runtime (`tokio::spawn` would panic on that thread).
    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn legacy_video_starts_from_a_thread_outside_the_runtime() {
        let handle = Handle::current();
        let source = NativeVideoSource::new(
            VideoResolution {
                width: 2,
                height: 2,
            },
            false,
        );
        let track = LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source))
            .rtc_track();
        let key = VideoKey {
            room: RoomId::from("!a:localhost"),
            participant: "@bob:localhost:PHONE".to_owned(),
            source: VideoSource::Camera,
        };
        let channel = channel();
        let started =
            std::thread::spawn(move || LegacyVideo::start(&handle, channel, key, track)).join();
        assert!(started.is_ok(), "the decoder did not start off the runtime");
    }

    fn screen_key() -> VideoKey {
        VideoKey {
            room: RoomId::from("!a:localhost"),
            participant: "@alice:localhost:PHONE".to_owned(),
            source: VideoSource::Screenshare,
        }
    }

    #[tokio::test]
    async fn screen_frames_are_written_under_the_screenshare_key() {
        let fake = Arc::new(crate::calls::test_support::FakeScreen::default());
        let port: Arc<dyn ScreenSource> = fake.clone();
        let channel = channel();
        let mut frames = channel.frames().subscribe();
        let key = screen_key();

        let _screen = LocalScreen::start(
            &port,
            "screen:1",
            key.clone(),
            channel.clone(),
            Arc::default(),
        )
        .await
        .expect("the screen starts");

        let seen = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");
        assert_eq!(seen.get(&key).map(|f| (f.width, f.height)), Some((2, 2)));
        assert_eq!(fake.started(), vec!["screen:1".to_owned()]);
    }

    #[tokio::test]
    async fn screen_switch_stops_first_capture_before_second_starts() {
        let fake = Arc::new(crate::calls::test_support::FakeScreen::default());
        let port: Arc<dyn ScreenSource> = fake.clone();
        let channel = channel();

        let first = LocalScreen::start(
            &port,
            "screen:1",
            screen_key(),
            channel.clone(),
            Arc::default(),
        )
        .await
        .expect("the first screen starts");
        let second = first
            .switch(&port, "window:7", channel.clone())
            .await
            .expect("the switch starts the window");

        assert_eq!(
            fake.started(),
            vec!["screen:1".to_owned(), "window:7".to_owned()]
        );
        assert_eq!(
            fake.live_at_start(),
            vec![0, 0],
            "the first capture is gone at the second start"
        );
        assert_eq!(fake.live(), 1);
        drop(second);
        assert_eq!(fake.live(), 0);
    }

    #[tokio::test]
    async fn screen_failing_start_is_screen_unavailable() {
        let port: Arc<dyn ScreenSource> =
            Arc::new(crate::calls::test_support::FakeScreen::failing());

        let result =
            LocalScreen::start(&port, "screen:1", screen_key(), channel(), Arc::default()).await;

        assert!(matches!(result, Err(CallsError::ScreenUnavailable)));
    }

    #[tokio::test]
    async fn screen_drop_stops_capture_and_clears_frame() {
        let fake = Arc::new(crate::calls::test_support::FakeScreen::default());
        let port: Arc<dyn ScreenSource> = fake.clone();
        let channel = channel();
        let mut frames = channel.frames().subscribe();
        let key = screen_key();
        let screen = LocalScreen::start(
            &port,
            "screen:1",
            key.clone(),
            channel.clone(),
            Arc::default(),
        )
        .await
        .expect("the screen starts");
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");

        drop(screen);

        assert_eq!(fake.live(), 0);
        assert!(!channel.frames().borrow().contains_key(&key));
    }

    #[tokio::test]
    async fn screen_that_ends_on_its_own_is_signalled() {
        let fake = Arc::new(crate::calls::test_support::FakeScreen::default());
        let port: Arc<dyn ScreenSource> = fake.clone();
        let channel = channel();
        let mut frames = channel.frames().subscribe();
        let key = screen_key();
        let ended = Arc::new(Notify::new());
        let screen = LocalScreen::start(
            &port,
            "screen:1",
            key.clone(),
            channel.clone(),
            ended.clone(),
        )
        .await
        .expect("the screen starts");
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");
        assert!(!screen.has_ended());

        fake.end_captures();

        tokio::time::timeout(std::time::Duration::from_secs(5), ended.notified())
            .await
            .expect("the end is signalled");
        assert!(screen.has_ended());
        assert!(!channel.frames().borrow().contains_key(&key));
    }

    #[tokio::test]
    async fn camera_that_ends_on_its_own_is_signalled() {
        let fake = Arc::new(crate::calls::test_support::FakeCamera::default());
        let port: Arc<dyn CameraSource> = fake.clone();
        let channel = channel();
        let mut frames = channel.frames().subscribe();
        let key = VideoKey {
            room: RoomId::from("!a:localhost"),
            participant: "@alice:localhost:PHONE".to_owned(),
            source: VideoSource::Camera,
        };
        let ended = Arc::new(Notify::new());
        let camera = LocalCamera::start(&port, None, key.clone(), channel.clone(), ended.clone())
            .await
            .expect("the camera starts");
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            frames.wait_for(|map| map.contains_key(&key)),
        )
        .await
        .expect("a frame arrives")
        .expect("the channel is open");
        assert!(!camera.has_ended());

        fake.end_captures();

        tokio::time::timeout(std::time::Duration::from_secs(5), ended.notified())
            .await
            .expect("the end is signalled");
        assert!(camera.has_ended());
        assert!(!channel.frames().borrow().contains_key(&key));
    }
}
