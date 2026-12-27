use std::time::Duration;

use tokio::sync::broadcast;

use super::*;
use std::path::Path;

use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;

use crate::api::RequestId;
use crate::api::calls::{AudioDeviceVm, AudioSettings, VideoFrames};
use crate::calls::test_support::{FakeCamera, FakeScreen, ROOM};
use crate::ctx::AreaHandler;
use crate::ports::ScreenSource;
use crate::test_util::{await_event, test_config};
use std::sync::OnceLock;
use tokio::sync::watch;

/// A second room, for the previews that move from one room to another.
const OTHER_ROOM: &str = "!other:localhost";
/// The LiveKit identity of the logged-in account of [`camera_ctx`]: alice on DEVICEID.
const ME: &str = "@alice:localhost:DEVICEID";

#[tokio::test]
async fn set_mic_muted_when_not_joined_is_not_joined_error() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(
            CallsCmd::SetMicMuted {
                request,
                room: RoomId::from(ROOM),
                muted: true,
            },
            &ctx,
        )
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { .. })
    })
    .await
    .expect("an error answers the command");
    assert!(
        matches!(
            &event,
            Event::Error {
                request: Some(answered),
                kind: crate::api::ErrorKind::Other(_),
                ..
            } if *answered == request
        ),
        "{event:?}"
    );
}

#[tokio::test]
async fn set_audio_settings_is_stored_and_answered() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
    let mut events = ctx.subscribe_events();
    let handler = CallsHandler::default();
    let request = RequestId::next();
    let settings = AudioSettings {
        input: Some("mic-2".to_owned()),
        output: None,
    };

    handler
        .handle(
            CallsCmd::SetAudioSettings {
                request,
                settings: settings.clone(),
            },
            &ctx,
        )
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::AudioSettingsSet { .. }))
    })
    .await
    .expect("the settings are answered");
    assert!(
        matches!(
            &event,
            Event::Calls(CallsEvt::AudioSettingsSet { request: answered }) if *answered == request
        ),
        "{event:?}"
    );
    assert_eq!(handler.audio_settings(), settings);
}

#[tokio::test]
async fn list_audio_devices_reports_the_stored_choice() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
    let mut events = ctx.subscribe_events();
    let handler = CallsHandler::default();
    let settings = AudioSettings {
        input: Some("mic-2".to_owned()),
        output: Some("spk-2".to_owned()),
    };
    handler
        .handle(
            CallsCmd::SetAudioSettings {
                request: RequestId::next(),
                settings,
            },
            &ctx,
        )
        .await;
    let request = RequestId::next();

    handler
        .handle(CallsCmd::ListAudioDevices { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::AudioDevices { .. }))
    })
    .await
    .expect("the devices are answered");
    assert!(
        matches!(
            &event,
            Event::Calls(CallsEvt::AudioDevices { selected_input, selected_output, selected_camera, .. })
                if selected_input.as_deref() == Some("mic-2")
                    && selected_output.as_deref() == Some("spk-2")
                    && selected_camera.is_none()
        ),
        "{event:?}"
    );
}

#[cfg(not(feature = "calls"))]
#[tokio::test]
async fn list_audio_devices_without_calls_feature_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(CallsCmd::ListAudioDevices { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::AudioDevices { .. }))
    })
    .await
    .expect("the devices are answered");
    assert!(
        matches!(
            &event,
            Event::Calls(CallsEvt::AudioDevices { request: answered, inputs, outputs, cameras, .. })
                if *answered == request && inputs.is_empty() && outputs.is_empty() && cameras.is_empty()
        ),
        "{event:?}"
    );
}

/// A camera source that lists one camera and nothing else.
struct ListedCamera;

impl CameraSource for ListedCamera {
    fn start(
        &self,
        _device: Option<&str>,
        _frames: tokio::sync::mpsc::Sender<crate::ports::RgbaFrame>,
    ) -> Result<crate::ports::CameraCapture, crate::ports::PortError> {
        Err(crate::ports::PortError::Failed(
            "not started in this test".to_owned(),
        ))
    }

    fn devices(&self) -> Vec<(String, String)> {
        vec![("2".to_owned(), "Front camera".to_owned())]
    }
}

#[tokio::test]
async fn list_audio_devices_includes_cameras() {
    let dir = tempfile::tempdir().unwrap();
    let slot = Arc::new(OnceLock::new());
    let port: Arc<dyn CameraSource> = Arc::new(ListedCamera);
    let _ = slot.set(port);
    let ctx = CoreCtx::with_media(
        test_config(dir.path()),
        broadcast::Sender::new(16),
        watch::Sender::new(Arc::default()),
        slot,
        Arc::default(),
    );
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(CallsCmd::ListAudioDevices { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::AudioDevices { .. }))
    })
    .await
    .expect("the devices are answered");
    assert!(
        matches!(
            &event,
            Event::Calls(CallsEvt::AudioDevices { request: answered, cameras, .. })
                if *answered == request
                    && *cameras == vec![AudioDeviceVm {
                        id: "2".to_owned(),
                        name: "Front camera".to_owned(),
                    }]
        ),
        "{event:?}"
    );
}

#[tokio::test]
async fn leave_when_not_joined_answers_left() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = CoreCtx::new(test_config(dir.path()), broadcast::Sender::new(16));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(
            CallsCmd::Leave {
                request,
                room: RoomId::from(ROOM),
            },
            &ctx,
        )
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::Left { .. }))
    })
    .await
    .expect("a leave is answered");
    assert!(
        matches!(
            event,
            Event::Calls(CallsEvt::Left { request: Some(answered), .. }) if answered == request
        ),
        "{event:?}"
    );
}

/// The `Join` of `ROOM` for `request`, without media.
fn join_cmd(request: RequestId) -> CallsCmd {
    CallsCmd::Join {
        request,
        room: RoomId::from(ROOM),
        intent: CallIntent::Audio,
        mic_muted: false,
        camera_on: false,
    }
}

/// The answer of `request` in `events`: its error kind, or `None` if it joined.
async fn join_answer(
    events: &mut broadcast::Receiver<Event>,
    request: RequestId,
) -> Option<crate::api::ErrorKind> {
    // A paused clock runs ahead while the join waits: the limit is far above the join's.
    let event = await_event(events, Duration::from_secs(300), |event| {
        matches!(
            event,
            Event::Error { request: Some(answered), .. }
                | Event::Calls(CallsEvt::Joined { request: answered, .. })
            if *answered == request
        )
    })
    .await
    .expect("the join is answered");
    match event {
        Event::Error { kind, .. } => Some(kind),
        _ => None,
    }
}

#[tokio::test(start_paused = true)]
async fn join_fails_when_the_room_slot_stays_busy() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _server) = camera_ctx(dir.path(), None).await;
    let mut events = ctx.subscribe_events();
    let handler = CallsHandler::default();
    // Another join or leave holds the slot of the room and never lets go.
    let slot = handler.slot(&RoomId::from(ROOM));
    let _busy = slot.lock().await;
    let request = RequestId::next();
    let started = tokio::time::Instant::now();

    handler.handle(join_cmd(request), &ctx).await;

    assert_eq!(
        join_answer(&mut events, request).await,
        Some(crate::api::ErrorKind::Network)
    );
    assert_eq!(started.elapsed(), focus::PRE_JOIN_BUDGET);
}

/// The app is locked while a join runs: the camera it was asked for must not start any more. The
/// join holds the locks, so the command says so before it waits for them.
#[tokio::test(start_paused = true)]
async fn camera_off_while_joining_reaches_the_join() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _server) = camera_ctx(dir.path(), None).await;
    let handler = CallsHandler::default();
    let room = RoomId::from(ROOM);
    let slot = handler.slot(&room);
    let _busy = slot.lock().await;
    let other = handler.note_joining(&RoomId::from("!other:localhost"));
    let wanted = handler.note_joining(&room);

    // Neither ends while the slot is busy: the note is there without waiting for it.
    tokio::select! {
        biased;
        () = handler.handle(join_cmd(RequestId::next()), &ctx) => panic!("the slot is busy"),
        _ = set_camera_on(&handler, &ctx, ROOM, false) => {}
        () = tokio::time::sleep(Duration::from_millis(10)) => {}
    }

    assert!(!wanted.load(std::sync::atomic::Ordering::Acquire));
    assert!(other.load(std::sync::atomic::Ordering::Acquire));

    // The note goes with the join: the next one has its camera.
    handler.handle(join_cmd(RequestId::next()), &ctx).await;
    let next = handler.note_joining(&room);
    assert!(next.load(std::sync::atomic::Ordering::Acquire));
}

/// The homeserver never answers the transport discovery: the join ends with an error, and the
/// slot of the room is free again for a retry.
#[cfg(feature = "calls")]
#[tokio::test]
async fn join_fails_when_the_homeserver_never_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, server) = camera_ctx(dir.path(), None).await;
    let client = ctx.client().unwrap();
    crate::calls::test_support::joined_room_of(&server, client, Vec::new()).await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex("rtc/transports"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_delay(Duration::from_secs(600)))
        .mount(server.server())
        .await;
    let mut events = ctx.subscribe_events();
    let handler = CallsHandler::default();
    let request = RequestId::next();
    // The sync above needed the real clock; from here the wait is virtual.
    tokio::time::pause();

    handler.handle(join_cmd(request), &ctx).await;

    assert_eq!(
        join_answer(&mut events, request).await,
        Some(crate::api::ErrorKind::Network)
    );
    assert!(handler.slot(&RoomId::from(ROOM)).try_lock().is_ok());
}

/// A context whose camera is `camera`, and a client logged in as alice on DEVICEID.
async fn camera_ctx(dir: &Path, camera: Option<Arc<FakeCamera>>) -> (CoreCtx, MatrixMockServer) {
    let slot = Arc::new(OnceLock::new());
    if let Some(camera) = camera {
        let port: Arc<dyn CameraSource> = camera;
        let _ = slot.set(port);
    }
    let ctx = CoreCtx::with_media(
        test_config(dir),
        broadcast::Sender::new(64),
        watch::Sender::new(Arc::default()),
        slot,
        Arc::default(),
    );
    let server = MatrixMockServer::new().await;
    let user: OwnedUserId = "@alice:localhost".parse().unwrap();
    let device: OwnedDeviceId = "DEVICEID".into();
    let client = server
        .client_builder()
        .logged_in_with_token("1234".to_owned(), user, device)
        .build()
        .await;
    ctx.set_client(Some(client));
    (ctx, server)
}

/// The key of alice's camera in `room`.
fn camera_key(room: &str) -> VideoKey {
    VideoKey {
        room: RoomId::from(room),
        participant: ME.to_owned(),
        source: VideoSource::Camera,
    }
}

/// Sends `SetCameraOn` for `room` through `handler`, and returns its request.
async fn set_camera_on(handler: &CallsHandler, ctx: &CoreCtx, room: &str, on: bool) -> RequestId {
    let request = RequestId::next();
    handler
        .handle(
            CallsCmd::SetCameraOn {
                request,
                room: RoomId::from(room),
                on,
            },
            ctx,
        )
        .await;
    request
}

/// Awaits the `CameraPreview` answer to `request`, and returns whether the preview runs.
async fn preview_answer(events: &mut broadcast::Receiver<Event>, request: RequestId) -> bool {
    let event = await_event(events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::CameraPreview { .. }))
    })
    .await
    .expect("the preview is answered");
    match event {
        Event::Calls(CallsEvt::CameraPreview {
            request: answered,
            on,
            ..
        }) if answered == request => on,
        other => panic!("{other:?}"),
    }
}

/// Starts the preview of `room`, and waits until its first frame is in the channel.
async fn preview_running(
    handler: &CallsHandler,
    ctx: &CoreCtx,
    events: &mut broadcast::Receiver<Event>,
    room: &str,
) {
    let request = set_camera_on(handler, ctx, room, true).await;
    assert!(preview_answer(events, request).await);
    let key = camera_key(room);
    let mut frames = ctx.video_frames().subscribe();
    tokio::time::timeout(
        Duration::from_secs(5),
        frames.wait_for(|map| map.contains_key(&key)),
    )
    .await
    .expect("a frame arrives")
    .expect("the channel is open");
}

#[tokio::test]
async fn set_camera_on_without_port_is_camera_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, _server) = camera_ctx(dir.path(), None).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();

    let request = set_camera_on(&handler, &ctx, ROOM, true).await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { .. })
    })
    .await
    .expect("an error answers the command");
    assert!(
        matches!(
            &event,
            Event::Error {
                request: Some(answered),
                kind: crate::api::ErrorKind::Other(_),
                ..
            } if *answered == request
        ),
        "{event:?}"
    );
    assert!(ctx.video_frames().borrow().is_empty());
}

#[tokio::test]
async fn set_camera_on_failing_camera_is_camera_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::failing());
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();

    let request = set_camera_on(&handler, &ctx, ROOM, true).await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { .. })
    })
    .await
    .expect("an error answers the command");
    assert!(
        matches!(
            &event,
            Event::Error {
                request: Some(answered),
                kind: crate::api::ErrorKind::Other(_),
                ..
            } if *answered == request
        ),
        "{event:?}"
    );
    assert!(ctx.video_frames().borrow().is_empty());
}

#[tokio::test]
async fn set_camera_on_not_joined_starts_preview_and_frames_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    let mut frames = ctx.video_frames().subscribe();

    let request = set_camera_on(&handler, &ctx, ROOM, true).await;
    assert!(preview_answer(&mut events, request).await);

    let key = camera_key(ROOM);
    let seen = tokio::time::timeout(
        Duration::from_secs(5),
        frames.wait_for(|map| map.contains_key(&key)),
    )
    .await
    .expect("a frame arrives")
    .expect("the channel is open");
    let frame = seen.get(&key).expect("the preview frame");
    assert_eq!((frame.width, frame.height), (2, 2));
    assert_eq!(camera.devices(), vec![None]);
}

#[tokio::test]
async fn set_camera_off_stops_preview_and_clears_frame() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    let request = set_camera_on(&handler, &ctx, ROOM, false).await;

    assert!(!preview_answer(&mut events, request).await);
    assert!(!ctx.video_frames().borrow().contains_key(&camera_key(ROOM)));
}

#[tokio::test]
async fn preview_in_other_room_replaces_previous() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

    let map: VideoFrames = ctx.video_frames().borrow().clone();
    assert!(
        !map.contains_key(&camera_key(ROOM)),
        "the old preview is gone"
    );
    assert!(map.contains_key(&camera_key(OTHER_ROOM)));
}

#[tokio::test]
async fn preview_swap_stops_old_before_start() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

    assert_eq!(
        camera.live_at_start(),
        vec![0, 0],
        "the old capture is stopped before the new one starts"
    );
}

#[tokio::test]
async fn preview_device_swap_keeps_new_entry() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    let request = RequestId::next();
    handler
        .handle(
            CallsCmd::SetCameraDevice {
                request,
                device: Some("cam-2".to_owned()),
            },
            &ctx,
        )
        .await;
    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::CameraDeviceSet { .. }))
    })
    .await
    .expect("the device is answered");
    assert!(matches!(
        event,
        Event::Calls(CallsEvt::CameraDeviceSet { request: answered }) if answered == request
    ));

    // The old capture was dropped before the new one started: the entry of the new capture
    // stays, frame after frame, and nothing of the old one removes it.
    let key = camera_key(ROOM);
    let mut frames = ctx.video_frames().subscribe();
    tokio::time::timeout(
        Duration::from_secs(5),
        frames.wait_for(|map| map.contains_key(&key)),
    )
    .await
    .expect("a frame of the new capture arrives")
    .expect("the channel is open");
    // The next frame is a change too: the entry is still there after it.
    tokio::time::timeout(Duration::from_secs(5), frames.changed())
        .await
        .expect("another frame arrives")
        .expect("the channel is open");
    assert!(ctx.video_frames().borrow().contains_key(&key));
    assert_eq!(camera.live_at_start().len(), 2);
}

#[tokio::test]
async fn device_swap_failure_turns_preview_off() {
    let dir = tempfile::tempdir().unwrap();
    // The first start (the preview) works; the restart on the new device fails.
    let camera = Arc::new(FakeCamera::failing_after(1));
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    let request = RequestId::next();
    handler
        .handle(
            CallsCmd::SetCameraDevice {
                request,
                device: Some("cam-2".to_owned()),
            },
            &ctx,
        )
        .await;

    let preview = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::CameraPreview { .. }))
    })
    .await
    .expect("the preview is answered");
    assert!(
        matches!(
            &preview,
            Event::Calls(CallsEvt::CameraPreview { request: answered, room, on: false })
                if *answered == request && room.as_str() == ROOM
        ),
        "{preview:?}"
    );
    let error = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { .. })
    })
    .await
    .expect("the failed device is answered with an error");
    assert!(
        matches!(
            &error,
            Event::Error {
                request: Some(answered),
                kind: crate::api::ErrorKind::Other(_),
                ..
            } if *answered == request
        ),
        "{error:?}"
    );
    assert!(!ctx.video_frames().borrow().contains_key(&camera_key(ROOM)));
    assert!(handler.preview.lock().await.is_none(), "no preview runs");
}

/// The step a join with the camera runs first: the preview of any room is released, its frames
/// removed. (A whole join needs a LiveKit service.)
#[tokio::test]
async fn release_preview_stops_other_room_preview() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;

    let mut preview = handler.preview.lock().await;
    release_preview(&mut preview);
    drop(preview);

    assert!(handler.preview.lock().await.is_none());
    assert!(
        !ctx.video_frames()
            .borrow()
            .contains_key(&camera_key(OTHER_ROOM))
    );
}

#[tokio::test]
async fn set_camera_device_is_stored_and_restarts_preview() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::default());
    let (ctx, _server) = camera_ctx(dir.path(), Some(Arc::clone(&camera))).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    preview_running(&handler, &ctx, &mut events, ROOM).await;

    let request = RequestId::next();
    handler
        .handle(
            CallsCmd::SetCameraDevice {
                request,
                device: Some("cam-2".to_owned()),
            },
            &ctx,
        )
        .await;
    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::CameraDeviceSet { .. }))
    })
    .await
    .expect("the device is answered");
    assert!(
        matches!(
            event,
            Event::Calls(CallsEvt::CameraDeviceSet { request: answered }) if answered == request
        ),
        "{event:?}"
    );
    assert_eq!(
        camera.devices(),
        vec![None, Some("cam-2".to_owned())],
        "the running preview restarted on the new device"
    );

    preview_running(&handler, &ctx, &mut events, OTHER_ROOM).await;
    assert_eq!(
        camera.devices().last(),
        Some(&Some("cam-2".to_owned())),
        "a later start uses the stored device"
    );
}

/// A camera start blocks its thread for 200 ms. The test runs on one runtime thread, so a task
/// spawned just before the command only runs if the start leaves that thread free: the start
/// runs off the runtime, and the preview still starts.
#[tokio::test]
async fn camera_start_runs_off_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Arc::new(FakeCamera::slow(Duration::from_millis(200)));
    let (ctx, _server) = camera_ctx(dir.path(), Some(camera)).await;
    let handler = CallsHandler::default();
    let mut events = ctx.subscribe_events();
    let (sent, mut ran) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = sent.send(());
    });

    let request = set_camera_on(&handler, &ctx, ROOM, true).await;

    assert!(
        ran.try_recv().is_ok(),
        "the spawned task ran while the camera started"
    );
    assert!(preview_answer(&mut events, request).await);
}

/// A context whose screen source is `screen`, with no camera.
fn screen_ctx(dir: &Path, screen: Option<Arc<FakeScreen>>) -> CoreCtx {
    let slot = Arc::new(OnceLock::new());
    if let Some(screen) = screen {
        let port: Arc<dyn ScreenSource> = screen;
        let _ = slot.set(port);
    }
    CoreCtx::with_media(
        test_config(dir),
        broadcast::Sender::new(64),
        watch::Sender::new(Arc::default()),
        Arc::default(),
        slot,
    )
}

/// Awaits the error answer to `request`, and returns its kind.
async fn error_answer(
    events: &mut broadcast::Receiver<Event>,
    request: RequestId,
) -> crate::api::ErrorKind {
    let event = await_event(events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { request: Some(answered), .. } if *answered == request)
    })
    .await
    .expect("the command is answered with an error");
    match event {
        Event::Error { kind, .. } => kind,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn list_screen_sources_with_port_lists_them() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = screen_ctx(dir.path(), Some(Arc::new(FakeScreen::default())));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(CallsCmd::ListScreenSources { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::ScreenSources { .. }))
    })
    .await
    .expect("the screens are answered");
    match event {
        Event::Calls(CallsEvt::ScreenSources {
            request: answered,
            sources,
        }) if answered == request => {
            let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
            assert_eq!(ids, vec!["screen:1", "window:7"]);
        }
        other => panic!("{other:?}"),
    }
}

/// A screen port whose listing panics: the blocking task fails.
struct FailingScreen;

impl ScreenSource for FailingScreen {
    fn sources(&self) -> Vec<crate::api::calls::ScreenSourceInfo> {
        panic!("the listing fails")
    }

    fn start(
        &self,
        _source: &str,
        _frames: tokio::sync::mpsc::Sender<crate::ports::RgbaFrame>,
    ) -> Result<crate::ports::ScreenCapture, crate::ports::PortError> {
        panic!("no capture in this test")
    }
}

#[tokio::test]
async fn list_screen_sources_that_fails_is_an_error_of_the_request() {
    let dir = tempfile::tempdir().unwrap();
    let slot = Arc::new(OnceLock::new());
    let port: Arc<dyn ScreenSource> = Arc::new(FailingScreen);
    let _ = slot.set(port);
    let ctx = CoreCtx::with_media(
        test_config(dir.path()),
        broadcast::Sender::new(64),
        watch::Sender::new(Arc::default()),
        Arc::default(),
        slot,
    );
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(CallsCmd::ListScreenSources { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Error { request: Some(answered), .. } if *answered == request)
    })
    .await
    .expect("the listing is answered with an error");
    assert!(matches!(
        event,
        Event::Error {
            area: Area::Calls,
            kind: crate::api::ErrorKind::Other(_),
            ..
        }
    ));
}

#[tokio::test]
async fn list_screen_sources_without_port_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = screen_ctx(dir.path(), None);
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(CallsCmd::ListScreenSources { request }, &ctx)
        .await;

    let event = await_event(&mut events, Duration::from_secs(5), |event| {
        matches!(event, Event::Calls(CallsEvt::ScreenSources { .. }))
    })
    .await
    .expect("the screens are answered");
    match event {
        Event::Calls(CallsEvt::ScreenSources {
            request: answered,
            sources,
        }) if answered == request => assert!(sources.is_empty()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn set_screen_share_without_port_is_screen_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = screen_ctx(dir.path(), None);
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(
            CallsCmd::SetScreenShare {
                request,
                room: RoomId::from(ROOM),
                source: Some("screen:1".to_owned()),
            },
            &ctx,
        )
        .await;

    assert_eq!(
        error_answer(&mut events, request).await,
        CallsError::ScreenUnavailable.kind()
    );
}

#[tokio::test]
async fn set_screen_share_not_joined_is_not_joined() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = screen_ctx(dir.path(), Some(Arc::new(FakeScreen::default())));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(
            CallsCmd::SetScreenShare {
                request,
                room: RoomId::from(ROOM),
                source: Some("screen:1".to_owned()),
            },
            &ctx,
        )
        .await;

    assert_eq!(
        error_answer(&mut events, request).await,
        CallsError::NotJoined.kind()
    );
}

#[tokio::test]
async fn stop_screen_share_not_joined_is_not_joined() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeScreen::default());
    let ctx = screen_ctx(dir.path(), Some(Arc::clone(&fake)));
    let mut events = ctx.subscribe_events();
    let request = RequestId::next();

    CallsHandler::default()
        .handle(
            CallsCmd::SetScreenShare {
                request,
                room: RoomId::from(ROOM),
                source: None,
            },
            &ctx,
        )
        .await;

    assert_eq!(
        error_answer(&mut events, request).await,
        CallsError::NotJoined.kind()
    );
    assert!(fake.started().is_empty(), "no capture starts on a stop");
}
