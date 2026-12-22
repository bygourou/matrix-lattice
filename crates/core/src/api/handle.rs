//! The UI's entry point to the core: commands out, small events and list streams in.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use tokio::sync::{broadcast, mpsc, watch};

use super::calls::VideoFrames;
use super::list::{LIST_CAPACITY, list_channel};
use super::{Command, Event, ListKey, ListStream, ListSubscription};
use super::ports::{CameraSource, ScreenSource};

/// Capacity of the global event broadcast. A slow subscriber lags instead of blocking.
pub const EVENT_CAPACITY: usize = 1024;

/// The UI side of the core. Cheap to clone; every clone talks to the same core.
#[derive(Clone)]
pub struct CoreHandle {
    commands: mpsc::UnboundedSender<Command>,
    events: broadcast::Sender<Event>,
    lists: mpsc::UnboundedSender<ListSubscription>,
    video_frames: watch::Sender<VideoFrames>,
    /// The camera, set once by the app (see [`CoreHandle::set_camera_source`]).
    camera: Arc<OnceLock<Arc<dyn CameraSource>>>,
    /// The screen source, set once by the app (see [`CoreHandle::set_screen_source`]).
    screen: Arc<OnceLock<Arc<dyn ScreenSource>>>,
}

impl fmt::Debug for CoreHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreHandle")
            .field("camera", &self.camera)
            .field("screen", &self.screen)
            .finish_non_exhaustive()
    }
}

/// The core side of the channels, consumed by `Core::start` or by a test stub.
pub struct CoreEndpoint {
    /// Commands sent by the UI.
    pub commands: mpsc::UnboundedReceiver<Command>,
    /// Broadcast for small events.
    pub events: broadcast::Sender<Event>,
    /// List subscriptions requested by the UI.
    pub lists: mpsc::UnboundedReceiver<ListSubscription>,
    /// The latest video frames, sent by the core (see [`CoreHandle::video_frames`]).
    pub video_frames: watch::Sender<VideoFrames>,
    /// The camera set by [`CoreHandle::set_camera_source`]; empty until then.
    pub camera: Arc<OnceLock<Arc<dyn CameraSource>>>,
    /// The screen source set by [`CoreHandle::set_screen_source`]; empty until then.
    pub screen: Arc<OnceLock<Arc<dyn ScreenSource>>>,
}

impl fmt::Debug for CoreEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreEndpoint")
            .field("camera", &self.camera)
            .field("screen", &self.screen)
            .finish_non_exhaustive()
    }
}

/// The core has stopped; nothing sent to it will be handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the core has stopped")]
pub struct CoreClosed;

impl CoreHandle {
    /// A connected handle and endpoint.
    pub fn channel() -> (CoreHandle, CoreEndpoint) {
        let (commands, command_rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (lists, list_rx) = mpsc::unbounded_channel();
        let video_frames = watch::Sender::new(Arc::new(BTreeMap::new()));
        let camera = Arc::new(OnceLock::new());
        let screen = Arc::new(OnceLock::new());
        let handle = CoreHandle {
            commands,
            events: events.clone(),
            lists,
            video_frames: video_frames.clone(),
            camera: Arc::clone(&camera),
            screen: Arc::clone(&screen),
        };
        let endpoint = CoreEndpoint {
            commands: command_rx,
            events,
            lists: list_rx,
            video_frames,
            camera,
            screen,
        };
        (handle, endpoint)
    }

    /// Sets the cameras of the core (app wiring: call once, right after start). Calls made
    /// before it see no camera; a later call is ignored.
    pub fn set_camera_source(&self, camera: Arc<dyn CameraSource>) {
        let _ = self.camera.set(camera);
    }

    /// Sets the screen source of the core (app wiring: call once, right after start). Calls made
    /// before it see no screen source; a later call is ignored.
    pub fn set_screen_source(&self, screen: Arc<dyn ScreenSource>) {
        let _ = self.screen.set(screen);
    }

    /// Sends a command to the core. Never blocks.
    pub fn send(&self, cmd: Command) -> Result<(), CoreClosed> {
        self.commands.send(cmd).map_err(|_| CoreClosed)
    }

    /// A receiver for the global events, from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// The latest frame of every video track of the current calls and previews (the local camera
    /// included), by [`VideoKey`](super::calls::VideoKey). The receiver redraws on change and only
    /// ever sees the newest frame: older frames are dropped, never queued.
    pub fn video_frames(&self) -> watch::Receiver<VideoFrames> {
        self.video_frames.subscribe()
    }

    /// Asks the core for the list `key`. If the core is gone, the stream ends at once.
    pub fn subscribe_list<T: Send + 'static>(&self, key: ListKey) -> ListStream<T> {
        let (sink, stream) = list_channel(LIST_CAPACITY);
        // On failure the subscription (and its sink) is dropped here: the stream yields None.
        let _ = self.lists.send(ListSubscription::new(key, sink));
        stream
    }

    /// Resolves once the core has stopped, or once a drain starts: the command channel
    /// closes at that point, so the UI should stop sending. The event broadcast never closes
    /// (this handle keeps a sender), so the UI watches this instead.
    pub async fn closed(&self) {
        self.commands.closed().await;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::api::calls::{VideoFrameVm, VideoKey, VideoSource};
    use crate::api::{ListDiff, RequestId, RoomId, SessionCmd, SessionEvt, SinkState};
    use crate::api::ports::{CameraCapture, PortError, RgbaFrame};

    #[tokio::test]
    async fn command_round_trips_through_stub_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let events = endpoint.events.clone();
        tokio::spawn(async move {
            while let Some(cmd) = endpoint.commands.recv().await {
                if let Command::Session(SessionCmd::Ping { request }) = cmd {
                    let _ = events.send(Event::Session(SessionEvt::Pong { request }));
                }
            }
        });

        let mut rx = handle.subscribe();
        let request = RequestId::next();
        handle
            .send(Command::Session(SessionCmd::Ping { request }))
            .unwrap();

        let evt = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(evt, Event::Session(SessionEvt::Pong { request }));
    }

    #[tokio::test]
    async fn list_subscription_reaches_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut stream = handle.subscribe_list::<u32>(ListKey::RoomList);

        let sub = tokio::time::timeout(Duration::from_secs(1), endpoint.lists.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub.key, ListKey::RoomList);
        let mut sink = match sub.into_sink::<u32>() {
            Ok(sink) => sink,
            Err(_) => panic!("the subscription must carry a u32 sink"),
        };

        assert_eq!(sink.reset(vec![1]).await, SinkState::Sent);
        assert_eq!(sink.send(ListDiff::PushBack(2)), SinkState::Sent);

        let timeout = Duration::from_secs(1);
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::Reset(vec![1]))
        );
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::PushBack(2))
        );
    }

    #[tokio::test]
    async fn send_fails_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);

        let request = RequestId::next();
        assert_eq!(
            handle.send(Command::Session(SessionCmd::Ping { request })),
            Err(CoreClosed)
        );
    }

    #[tokio::test]
    async fn subscribe_list_ends_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);

        let mut stream = handle.subscribe_list::<u32>(ListKey::RoomList);
        let next = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .unwrap();
        assert_eq!(next, None);
    }

    #[tokio::test]
    async fn video_frames_handle_sees_core_frames() {
        let (handle, endpoint) = CoreHandle::channel();
        let key = VideoKey {
            room: RoomId::from("!room:localhost"),
            participant: "@alice:localhost:PHONE".to_owned(),
            source: VideoSource::Camera,
        };
        let frame = VideoFrameVm {
            width: 2,
            height: 2,
            rgba: Arc::from(vec![7u8; 16]),
        };
        let frames = handle.video_frames();
        assert!(frames.borrow().is_empty());

        let mut next = BTreeMap::new();
        next.insert(key.clone(), frame.clone());
        endpoint.video_frames.send_replace(Arc::new(next));

        assert!(frames.has_changed().unwrap());
        assert_eq!(frames.borrow().get(&key), Some(&frame));
    }

    /// A camera that refuses every start: only its identity matters here.
    struct NoCamera;

    impl CameraSource for NoCamera {
        fn start(
            &self,
            _device: Option<&str>,
            _frames: mpsc::Sender<RgbaFrame>,
        ) -> Result<CameraCapture, PortError> {
            Err(PortError::Unavailable("no camera in this test".to_owned()))
        }
    }

    /// A screen source that lists nothing and refuses every start: only its identity matters here.
    struct NoScreen;

    impl ScreenSource for NoScreen {
        fn sources(&self) -> Vec<crate::api::calls::ScreenSourceInfo> {
            Vec::new()
        }

        fn start(
            &self,
            _source: &str,
            _frames: mpsc::Sender<RgbaFrame>,
        ) -> Result<CameraCapture, PortError> {
            Err(PortError::Unavailable("no screen in this test".to_owned()))
        }
    }

    #[test]
    fn set_screen_source_reaches_endpoint() {
        let (handle, endpoint) = CoreHandle::channel();
        assert!(endpoint.screen.get().is_none());
        let screen: Arc<dyn ScreenSource> = Arc::new(NoScreen);

        handle.set_screen_source(Arc::clone(&screen));

        let seen = endpoint.screen.get().expect("the screen source is set");
        assert!(Arc::ptr_eq(seen, &screen));
    }

    #[test]
    fn set_camera_source_reaches_endpoint() {
        let (handle, endpoint) = CoreHandle::channel();
        assert!(endpoint.camera.get().is_none());
        let camera: Arc<dyn CameraSource> = Arc::new(NoCamera);

        handle.set_camera_source(Arc::clone(&camera));

        let seen = endpoint.camera.get().expect("the camera is set");
        assert!(Arc::ptr_eq(seen, &camera));
    }

    #[tokio::test]
    async fn closed_resolves_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);
        tokio::time::timeout(Duration::from_secs(1), handle.closed())
            .await
            .unwrap();
    }
}
