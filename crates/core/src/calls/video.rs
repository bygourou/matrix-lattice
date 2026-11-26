//! Video of a call (8.2b): the local camera as one running capture that feeds the latest-frame
//! channel ([`VideoFrames`]), the remote video tracks decoded into that channel, and, with the
//! `calls` feature, the camera track published in the call.
//!
//! Frames never go through the event broadcast: they only go to the watch channel, which keeps the
//! newest frame of each track. Each writer owns one entry of the channel; a [`Shared`] flag stops
//! the writer before its entry is removed, so a frame still in flight never brings it back.
//!
//! The pure helpers are not feature-gated, so they are tested in every build. Without the `calls`
//! feature the LiveKit glue is not built, and the items only it uses are unused.

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

use std::collections::BTreeMap;
#[cfg(feature = "calls")]
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use tokio::sync::{mpsc, watch};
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

use super::CallsError;
use crate::api::RoomId;
use crate::api::calls::{VideoFrameVm, VideoFrames, VideoKey, VideoSource};
use crate::ports::{CameraCapture, CameraSource, RgbaFrame};

/// How many captured frames may wait for the pump: a full queue drops the new frame in the capture.
const FRAME_QUEUE: usize = 2;
/// The resolution of the published camera track.
#[cfg(feature = "calls")]
const CAMERA_RESOLUTION: VideoResolution = VideoResolution {
    width: 1280,
    height: 720,
};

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

/// Removes every entry of `room`: the call of `room` ended.
pub(crate) fn clear_room(frames: &watch::Sender<VideoFrames>, room: &RoomId) {
    update(frames, |map| remove_room(map, room));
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

/// What a writer shares with its pump or decoder task: whether it still writes, and (with the
/// `calls` feature) the LiveKit source of the camera track its frames are pushed to.
struct Shared {
    /// False once the writer is closed: no frame is written after that.
    open: StdMutex<bool>,
    /// The LiveKit source of the published camera, when there is one.
    #[cfg(feature = "calls")]
    source: StdMutex<Option<NativeVideoSource>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            open: StdMutex::new(true),
            #[cfg(feature = "calls")]
            source: StdMutex::new(None),
        }
    }
}

/// Stops the writer of `shared`: from now on it writes no frame.
fn shut(shared: &Shared) {
    *shared.open.lock().unwrap_or_else(PoisonError::into_inner) = false;
}

/// Writes `frame` as the newest frame of `key`, unless `shared` is closed.
fn write_frame(
    key: &VideoKey,
    frames: &watch::Sender<VideoFrames>,
    shared: &Shared,
    frame: VideoFrameVm,
) {
    let open = shared.open.lock().unwrap_or_else(PoisonError::into_inner);
    if !*open {
        return;
    }
    frames.send_modify(|current| {
        let mut map = (**current).clone();
        map.insert(key.clone(), frame);
        *current = Arc::new(map);
    });
    drop(open);
}

/// Closes the writer of `key` and removes its entry.
fn close_entry(key: &VideoKey, frames: &watch::Sender<VideoFrames>, shared: &Shared) {
    shut(shared);
    update(frames, |map| map.remove(key).is_some());
}

/// One running local camera capture: the preview, or the camera of a call. Its frames are the
/// newest frame of `key`. Dropping it stops the capture and removes that entry.
pub(crate) struct LocalCamera {
    key: VideoKey,
    frames: watch::Sender<VideoFrames>,
    shared: Arc<Shared>,
    /// Keeps the capture running: dropped (so stopped) with the camera.
    _capture: CameraCapture,
    pump: JoinHandle<()>,
}

impl LocalCamera {
    /// Starts capturing `device` (`None` is the default camera) and writes its frames as `key`.
    /// Fails with `CameraUnavailable` when the camera cannot start.
    pub(crate) fn start(
        source: &Arc<dyn CameraSource>,
        device: Option<&str>,
        key: VideoKey,
        frames: watch::Sender<VideoFrames>,
    ) -> Result<LocalCamera, CallsError> {
        let (tx, rx) = mpsc::channel(FRAME_QUEUE);
        let capture = source.start(device, tx).map_err(|err| {
            warn!("cannot start the camera: {err}");
            CallsError::CameraUnavailable
        })?;
        let shared = Arc::new(Shared::new());
        let pump = tokio::spawn(pump(
            rx,
            key.clone(),
            frames.clone(),
            Arc::clone(&shared),
        ));
        Ok(LocalCamera {
            key,
            frames,
            shared,
            _capture: capture,
            pump,
        })
    }

    /// The key the frames of this camera are written under.
    pub(crate) fn key(&self) -> &VideoKey {
        &self.key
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
        close_entry(&self.key, &self.frames, &self.shared);
    }
}

/// Moves the frames of the capture to the channel, for as long as the capture runs. A frame of
/// the wrong size is dropped. When the capture ends on its own (the camera failed), the entry goes
/// too, so the last frame does not stay on screen.
async fn pump(
    mut rx: mpsc::Receiver<RgbaFrame>,
    key: VideoKey,
    frames: watch::Sender<VideoFrames>,
    shared: Arc<Shared>,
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
        write_frame(&key, &frames, &shared, vm);
    }
    close_entry(&key, &frames, &shared);
}

/// Converts an RGBA frame to I420 and captures it on the LiveKit source.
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
    frames: watch::Sender<VideoFrames>,
) -> Result<(LocalCamera, LocalTrackPublication), CallsError> {
    let camera = LocalCamera::start(port, device, key, frames)?;
    let source = NativeVideoSource::new(CAMERA_RESOLUTION, false);
    let track = LocalVideoTrack::create_video_track(
        "camera",
        RtcVideoSource::Native(source.clone()),
    );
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

/// The remote video tracks of one call: each is decoded to RGBA by its own task, and its entry
/// goes when the track or its device goes. Dropping it stops the tasks and removes the room.
#[cfg(feature = "calls")]
pub(crate) struct RemoteVideos {
    room: RoomId,
    frames: watch::Sender<VideoFrames>,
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
    pub(crate) fn new(room: RoomId, frames: watch::Sender<VideoFrames>) -> Self {
        Self {
            room,
            frames,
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
        let shared = Arc::new(Shared::new());
        let decoder = tokio::spawn(decode_remote(
            track,
            key.clone(),
            self.frames.clone(),
            Arc::clone(&shared),
        ));
        let entry = RemoteTrackEntry {
            key,
            shared,
            decoder,
        };
        if let Some(previous) = self.tracks.insert((identity.to_owned(), sid), entry) {
            previous.decoder.abort();
            close_entry(&previous.key, &self.frames, &previous.shared);
        }
    }

    /// Stops decoding the track `sid` of the device `identity`, and removes its entry.
    pub(crate) fn unsubscribe(&mut self, identity: &str, sid: TrackSid) {
        if let Some(entry) = self.tracks.remove(&(identity.to_owned(), sid)) {
            entry.decoder.abort();
            close_entry(&entry.key, &self.frames, &entry.shared);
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
        update(&self.frames, |map| {
            remove_participant(map, &self.room, identity)
        });
    }
}

#[cfg(feature = "calls")]
impl Drop for RemoteVideos {
    fn drop(&mut self) {
        for entry in self.tracks.values() {
            entry.decoder.abort();
            shut(&entry.shared);
        }
        update(&self.frames, |map| remove_room(map, &self.room));
    }
}

/// Decodes the frames of a remote track into the entry of `key`, until the track ends or the
/// decoder is aborted. The conversion runs here, not in the room event loop.
#[cfg(feature = "calls")]
async fn decode_remote(
    track: RemoteVideoTrack,
    key: VideoKey,
    frames: watch::Sender<VideoFrames>,
    shared: Arc<Shared>,
) {
    let mut stream = NativeVideoStream::new(track.rtc_track(), None);
    while let Some(frame) = stream.next().await {
        let i420 = frame.buffer.to_i420();
        write_frame(&key, &frames, &shared, i420_to_vm(&i420));
    }
}

/// Converts an I420 frame to RGBA8 with packed rows.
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
}
