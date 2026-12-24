use super::*;

pub(super) fn media_ref() -> MediaRef {
    MediaRef {
        uri: core_api::MxcUri::from("mxc://lattice.test/notes"),
        source_json: "{}".to_owned(),
    }
}

/// The save requests among the commands: their request and destination.
pub(super) fn save_requests(commands: &[Command]) -> Vec<(RequestId, PathBuf)> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Media(MediaCmd::SaveTo {
                request,
                destination,
                ..
            }) => Some((*request, destination.clone())),
            _ => None,
        })
        .collect()
}

/// A picture of the timeline with the full file of `media_ref()`, named `name`.
pub(super) fn picture(name: &str) -> Picture {
    Picture {
        forward: None,
        source: media_ref(),
        name: name.to_owned(),
        sender: "Alice".to_owned(),
        timestamp_ms: 0,
        declared: Some((640, 480)),
        blurhash: None,
        preview: None,
    }
}

/// A still picture, decoded: one pixel, as the lightbox's decode gives it.
pub(super) fn decoded_still() -> lightbox::Decoded {
    let handle = iced::widget::image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
    lightbox::still(handle, (640, 480)).expect("one frame")
}

#[test]
fn opening_a_picture_fetches_the_full_file_and_shows_a_placeholder_until_decoded() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
    assert_eq!(app.overlay, Some(Overlay::Lightbox));

    let commands = sent(&mut endpoint);
    let fetches: Vec<(RequestId, MediaRef, bool)> = commands
        .iter()
        .filter_map(|command| match command {
            Command::Media(MediaCmd::Fetch {
                request,
                source,
                thumbnail,
            }) => Some((*request, source.clone(), thumbnail.is_none())),
            _ => None,
        })
        .collect();
    assert_eq!(fetches.len(), 1, "{commands:?}");
    let (request, source, full) = fetches[0].clone();
    assert_eq!(source, media_ref());
    assert!(full, "the full file is asked, not a thumbnail");

    let lightbox = app.lightbox.as_ref().expect("the lightbox is open");
    assert_eq!(lightbox.request(), request);
    assert_eq!(lightbox.status(), lightbox::Status::Loading);

    // The bytes arrive: the decode runs in a task, so the picture waits for its answer.
    let _ = app.update(core_event(Event::Media(MediaEvt::FetchedBytes {
        request,
        bytes: vec![1, 2, 3],
    })));
    assert_eq!(
        app.lightbox.as_ref().map(Lightbox::status),
        Some(lightbox::Status::Loading)
    );

    let _ = app.update(Message::Lightbox(lightbox::Message::Decoded {
        request,
        decoded: Some(decoded_still()),
    }));
    assert_eq!(
        app.lightbox.as_ref().map(Lightbox::status),
        Some(lightbox::Status::Ready)
    );
}

#[test]
fn a_failed_fetch_of_the_lightbox_shows_the_failure() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
    let request = app.lightbox.as_ref().expect("open").request();
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(RequestId::next()),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(
        app.lightbox.as_ref().map(Lightbox::status),
        Some(lightbox::Status::Loading),
        "another request's error is not this picture's"
    );
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(request),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(
        app.lightbox.as_ref().map(Lightbox::status),
        Some(lightbox::Status::Failed)
    );
}

#[test]
fn escape_closes_the_lightbox() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
    assert_eq!(app.overlay, Some(Overlay::Lightbox));
    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, None);
    assert!(app.lightbox.is_none());
}

#[test]
fn close_of_the_lightbox_closes_its_overlay() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
    let _ = app.update(Message::Lightbox(lightbox::Message::Close));
    assert_eq!(app.overlay, None);
    assert!(app.lightbox.is_none());
}

#[test]
fn save_in_the_lightbox_runs_the_save_path_with_the_picture_name() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = asked.clone();
    let host = Host {
        save_file: Arc::new(move |title, name| {
            sink.lock().unwrap().push((title, name));
            let none: crate::host::DialogFuture<Option<PathBuf>> = Box::pin(async { None });
            none
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    let _ = app.room_intent(screens::room::Intent::OpenImage(picture("photo.png")));
    let _ = app.update(Message::Lightbox(lightbox::Message::Save));
    assert_eq!(
        asked.lock().unwrap().as_slice(),
        [(t!("w6-app-save-media-title"), "photo.png".to_owned())]
    );
}

#[test]
fn a_thread_picture_opens_the_lightbox() {
    let (mut app, mut endpoint) = app_in_thread();
    let _ = sent(&mut endpoint);
    let _ = app.thread_intent(screens::thread::Intent::OpenImage(picture("photo.png")));
    assert_eq!(app.overlay, Some(Overlay::Lightbox));
    let fetched = sent(&mut endpoint).iter().any(|command| {
        matches!(
            command,
            Command::Media(MediaCmd::Fetch {
                thumbnail: None,
                ..
            })
        )
    });
    assert!(fetched, "the thread's picture asks for its full file");
}

/// A video of the timeline, as the video view gets it.
pub(super) fn clip(name: &str) -> VideoClip {
    VideoClip {
        source: MediaRef {
            uri: core_api::MxcUri::from("mxc://example.org/clip"),
            source_json: "{}".to_owned(),
        },
        name: name.to_owned(),
        sender: "Ada".to_owned(),
        timestamp_ms: 1_700_000_000_000,
    }
}

#[test]
fn opening_a_video_fetches_the_full_file() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    assert_eq!(app.overlay, Some(Overlay::Video));
    let request = app.video.as_ref().expect("open").request();
    let fetched = sent(&mut endpoint).iter().any(|command| {
        matches!(
            command,
            Command::Media(MediaCmd::Fetch {
                request: asked,
                thumbnail: None,
                ..
            }) if *asked == request
        )
    });
    assert!(fetched, "the video asks for its full file");
}

#[test]
fn a_fetch_answer_for_another_request_is_ignored() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let _ = app.update(core_event(Event::Media(MediaEvt::Fetched {
        request: RequestId::next(),
        path: PathBuf::from("/clip.webm"),
    })));
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(RequestId::next()),
        kind: core_api::ErrorKind::NotFound,
    }));
    let video = app.video.as_ref().expect("still open");
    assert!(!video.is_failed());
    assert_eq!(video.status(), None);
}

#[test]
fn fetch_error_shows_failed() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let request = app.video.as_ref().expect("open").request();
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(request),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert!(app.video.as_ref().is_some_and(VideoView::is_failed));
    assert_eq!(app.overlay, Some(Overlay::Video));
}

#[test]
fn close_drops_the_video() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let _ = app.update(Message::Video(VideoViewMessage::Close));
    assert!(app.video.is_none());
    assert_eq!(app.overlay, None);

    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let _ = app.update(Message::Escape { captured: false });
    assert!(app.video.is_none());
    assert_eq!(app.overlay, None);
}

#[test]
fn an_opened_player_error_shows_the_failure() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let request = app.video.as_ref().expect("open").request();
    let _ = app.update(core_event(Event::Media(MediaEvt::Fetched {
        request,
        path: PathBuf::from("/clip.webm"),
    })));
    let video = app.video.as_ref().expect("still open");
    assert!(!video.is_failed(), "the view waits for the player to open");
    let _ = app.update(Message::VideoOpened(
        request,
        Err("video playback is not available in this build".to_owned()),
    ));
    assert!(app.video.as_ref().is_some_and(VideoView::is_failed));
    assert_eq!(app.overlay, Some(Overlay::Video));
}

#[test]
fn an_opened_player_for_a_closed_video_is_dropped() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::OpenVideo(clip("clip.webm")));
    let request = app.video.as_ref().expect("open").request();
    let _ = app.update(Message::Video(VideoViewMessage::Close));
    let _ = app.update(Message::VideoOpened(
        request,
        Err("video playback is not available in this build".to_owned()),
    ));
    assert!(app.video.is_none());
    assert_eq!(app.overlay, None);
}

#[test]
fn copy_image_intent_fetches_the_full_file() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.room_intent(screens::room::Intent::CopyImage(media_ref()));
    let commands = sent(&mut endpoint);
    let fetches: Vec<(RequestId, MediaRef, bool)> = commands
        .iter()
        .filter_map(|command| match command {
            Command::Media(MediaCmd::Fetch {
                request,
                source,
                thumbnail,
            }) => Some((*request, source.clone(), thumbnail.is_none())),
            _ => None,
        })
        .collect();
    assert_eq!(fetches.len(), 1, "{commands:?}");
    assert_eq!(fetches[0].1, media_ref());
    assert!(fetches[0].2, "the full file is asked");
    assert_eq!(app.copy_image, Some(fetches[0].0));

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(fetches[0].0),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(app.copy_image, None);
}

#[test]
fn an_image_to_copy_decodes_to_clipboard_rgba() {
    let image = image::RgbaImage::from_pixel(2, 1, image::Rgba([10, 20, 30, 255]));
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a PNG");
    let got = crate::app::media::clipboard_image_of(&png).expect("decoded");
    assert_eq!((got.width, got.height), (2, 1));
    assert_eq!(got.rgba, vec![10, 20, 30, 255, 10, 20, 30, 255]);
    assert!(crate::app::media::clipboard_image_of(b"not an image").is_err());
}

#[test]
fn cancelled_save_dialog_sends_nothing() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::SaveMediaTo(media_ref(), None));
    assert!(save_requests(&sent(&mut endpoint)).is_empty());
}

#[test]
fn chosen_destination_is_saved_and_confirmed_with_a_toast() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let destination = PathBuf::from("notes.pdf");
    let _ = app.update(Message::SaveMediaTo(media_ref(), Some(destination.clone())));
    let requests = save_requests(&sent(&mut endpoint));
    assert_eq!(requests.len(), 1, "one save is asked of the core");
    let (request, asked) = requests[0].clone();
    assert_eq!(asked, destination);

    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Media(MediaEvt::Saved {
        request,
        path: destination,
    })));
    assert_eq!(app.next_toast_id, toasts + 1, "the save is confirmed");
}

#[test]
fn failed_save_is_reported_only_for_its_own_request() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::SaveMediaTo(
        media_ref(),
        Some(PathBuf::from("notes.pdf")),
    ));
    let (request, _) = save_requests(&sent(&mut endpoint))[0].clone();

    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(RequestId::next()),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(
        app.next_toast_id, toasts,
        "another request's error is not shown here"
    );

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Media,
        request: Some(request),
        kind: core_api::ErrorKind::NotFound,
    }));
    assert_eq!(app.next_toast_id, toasts + 1, "the failed save is reported");
}

#[test]
fn recovery_key_save_outcome_is_toasted_and_a_cancel_says_nothing() {
    let mut app = App::new(None);
    let toasts = app.next_toast_id;
    let _ = app.update(Message::RecoveryKeySaved(true));
    assert_eq!(app.next_toast_id, toasts + 1, "the saved key is confirmed");
    let _ = app.update(Message::RecoveryKeySaved(false));
    assert_eq!(app.next_toast_id, toasts + 2, "a failed write is reported");
    let _ = app.update(Message::RecoveryKeyPath(None));
    assert_eq!(
        app.next_toast_id,
        toasts + 2,
        "a cancelled dialog says nothing"
    );
}

/// The calls a fake host object received, in order, by name.
pub(super) type Calls = Arc<Mutex<Vec<&'static str>>>;

pub(super) fn calls_of(calls: &Calls) -> Vec<&'static str> {
    calls.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Waits for the fake to record `call`: a player or a recorder is stopped off the update
/// loop, on a blocking thread, so the test polls for it.
pub(super) fn wait_for_call(calls: &Calls, call: &str) -> bool {
    for _ in 0..200 {
        if calls_of(calls).contains(&call) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// A recorder that reports `progress` and stops with a short clip; it logs its stop and
/// its cancel.
pub(super) struct FakeRecorder(RecordingProgress, Calls);

impl HostRecording for FakeRecorder {
    fn progress(&self) -> RecordingProgress {
        self.0
    }

    fn stop(self: Box<Self>) -> Result<RecordedVoice, String> {
        self.1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("stop");
        Ok(RecordedVoice {
            ogg: vec![1, 2, 3],
            duration_ms: self.0.duration_ms,
            waveform: vec![0.5],
        })
    }

    fn cancel(self: Box<Self>) {
        self.1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("cancel");
    }
}

/// A player that reports `progress`; its controls log their call.
pub(super) struct FakePlayer(PlaybackProgress, Calls);

impl FakePlayer {
    fn log(&self, call: &'static str) {
        self.1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl HostPlayback for FakePlayer {
    fn progress(&self) -> PlaybackProgress {
        self.0
    }

    fn pause(&self) {
        self.log("pause");
    }

    fn resume(&self) {
        self.log("resume");
    }

    fn seek(&self, _position_ms: u64) {
        self.log("seek");
    }

    fn set_speed(&self, _speed: f32) {
        self.log("speed");
    }

    fn stop(self: Box<Self>) {
        self.log("stop");
    }
}

/// A recorder, and the calls it receives.
pub(super) fn recorder_logged(duration_ms: u64, full: bool) -> (Shared<dyn HostRecording>, Calls) {
    let calls = Calls::default();
    let object: Box<dyn HostRecording> = Box::new(FakeRecorder(
        RecordingProgress {
            duration_ms,
            level: 0.4,
            full,
        },
        Arc::clone(&calls),
    ));
    (Shared::new(object), calls)
}

pub(super) fn recorder(duration_ms: u64, full: bool) -> Shared<dyn HostRecording> {
    recorder_logged(duration_ms, full).0
}

/// A player, and the calls it receives.
pub(super) fn player(progress: PlaybackProgress) -> (Shared<dyn HostPlayback>, Calls) {
    let calls = Calls::default();
    let object: Box<dyn HostPlayback> = Box::new(FakePlayer(progress, Arc::clone(&calls)));
    (Shared::new(object), calls)
}

/// The app in the shell with `room` open, and the endpoint of the core it sends to.
pub(super) fn voice_app(room: &str) -> (App, core_api::CoreEndpoint) {
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    app.screen = Screen::Shell;
    app.room.open(room_summary(room, Membership::Joined));
    // The first flush records the room the voice state belongs to.
    let _ = app.flush();
    (app, endpoint)
}

#[test]
fn recording_start_shows_the_bar() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recorder(0, false)),
    ));
    assert!(app.composer.is_recording());
    assert!(app.recording.is_some());
}

#[tokio::test]
async fn recording_cancel_clears_the_bar() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recorder(900, false)),
    ));
    let _ = app.composer_intent(screens::composer::Intent::CancelRecording);
    assert!(!app.composer.is_recording());
    assert!(app.recording.is_none());
}

#[test]
fn recording_send_sends_the_voice_as_the_reply() {
    use core_api::timeline::TimelineItemKind;
    let (mut app, mut endpoint) = voice_app("!design:lattice.test");
    let _ = app.flush();
    let TimelineItemKind::Event(event) = message_item("$alice").kind else {
        panic!("an event expected");
    };
    let _ = app.composer.reply_to(&event);
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recorder(1500, false)),
    ));
    let Some((room, in_reply_to, _recorder)) = app.take_recording() else {
        panic!("a recording expected");
    };
    assert!(!app.composer.is_recording());
    assert_eq!(in_reply_to, Some(EventId::from("$alice")));
    // The reply banner stays: only the voice message is sent.
    assert!(app.composer.is_replying());

    let generation = app.recording_generation;
    let _ = app.update(Message::VoiceRecorded {
        room,
        in_reply_to,
        generation,
        result: Ok(RecordedVoice {
            ogg: vec![1, 2, 3],
            duration_ms: 1500,
            waveform: vec![0.5],
        }),
    });
    let expected = EventId::from("$alice");
    assert!(
        sent(&mut endpoint).iter().any(|command| matches!(
            command,
            Command::Timeline(TimelineCmd::SendVoice {
                in_reply_to: Some(id),
                duration_ms: 1500,
                ..
            }) if *id == expected
        )),
        "a voice message replying to $alice"
    );
}

#[tokio::test]
async fn recording_at_its_limit_is_sent() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recorder(300_000, true)),
    ));
    let _ = app.update(Message::AudioTick);
    assert!(app.recording.is_none(), "the full recording is sent");
    assert!(!app.composer.is_recording());
}

#[tokio::test]
async fn recording_stops_when_the_room_changes() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recorder(0, false)),
    ));
    app.room
        .open(room_summary("!other:lattice.test", Membership::Joined));
    let _ = app.flush();
    assert!(app.recording.is_none());
    assert!(!app.composer.is_recording());
}

#[tokio::test]
async fn voice_toggle_fetches_then_plays() {
    use core_api::MxcUri;
    let (mut app, mut endpoint) = voice_app("!design:lattice.test");
    let key = EventKey::Remote(EventId::from("$voice"));
    let source = MediaRef::plain(MxcUri::from("mxc://lattice.test/voice"));
    let _ = app.room_intent(screens::room::Intent::Voice {
        key: key.clone(),
        source,
        action: VoiceAction::Toggle,
    });
    let request = sent(&mut endpoint)
        .iter()
        .find_map(|command| match command {
            Command::Media(MediaCmd::Fetch { request, .. }) => Some(*request),
            _ => None,
        });
    let Some(request) = request else {
        panic!("a download expected");
    };
    assert!(app.voice_fetch.is_some());

    // The audio answers the download; the playback starts once the player is open.
    let _ = app.update(core_event(Event::Media(MediaEvt::FetchedBytes {
        request,
        bytes: vec![1, 2, 3],
    })));
    assert!(app.voice_fetch.is_none());
    let generation = app.voice_generation;
    let (playing, calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 4000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
    assert!(app.playback.is_some());

    // A second toggle pauses the playing message, without a new download.
    let _ = app.room_intent(screens::room::Intent::Voice {
        key: EventKey::Remote(EventId::from("$voice")),
        source: MediaRef::plain(MxcUri::from("mxc://lattice.test/voice")),
        action: VoiceAction::Toggle,
    });
    assert!(app.playback.is_some());
    assert_eq!(calls_of(&calls), vec!["pause"]);
    assert!(
        !sent(&mut endpoint)
            .iter()
            .any(|command| matches!(command, Command::Media(MediaCmd::Fetch { .. }))),
        "no second download"
    );
}

#[tokio::test]
async fn voice_playback_finished_clears_progress() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let key = EventKey::Remote(EventId::from("$voice"));
    let generation = app.voice_generation;
    let (playing, _calls) = player(PlaybackProgress {
        position_ms: 4000,
        duration_ms: 4000,
        playing: false,
        finished: true,
    });
    let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
    assert!(app.playback.is_some());
    let _ = app.update(Message::AudioTick);
    assert!(app.playback.is_none());
}

#[tokio::test]
async fn stale_voice_playing_is_stopped() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let key = EventKey::Remote(EventId::from("$voice"));
    let stale = app.voice_generation;
    // A stop moves the voice generation on: the player asked before it is stale.
    app.stop_voice();
    let (playing, calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 4000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::VoicePlaying(key, stale, Ok(playing)));
    assert!(wait_for_call(&calls, "stop"), "the stale player is stopped");
    assert!(app.playback.is_none());
}

#[tokio::test]
async fn recording_started_after_room_change_cancels() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.flush();
    let _ = app.start_recording();
    assert!(app.recording_pending);
    app.room
        .open(room_summary("!other:lattice.test", Membership::Joined));
    let _ = app.flush();
    assert!(
        !app.recording_pending,
        "the room change ends the pending start"
    );

    let (late, calls) = recorder_logged(0, false);
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(late),
    ));
    assert!(
        wait_for_call(&calls, "cancel"),
        "the late recorder is cancelled"
    );
    assert!(app.recording.is_none());
    assert!(!app.composer.is_recording());
}

#[tokio::test]
async fn fetch_error_clears_voice_fetch() {
    use core_api::{Area, ErrorKind, MxcUri};
    let (mut app, mut endpoint) = voice_app("!design:lattice.test");
    let _ = app.room_intent(screens::room::Intent::Voice {
        key: EventKey::Remote(EventId::from("$voice")),
        source: MediaRef::plain(MxcUri::from("mxc://lattice.test/voice")),
        action: VoiceAction::Toggle,
    });
    let request = sent(&mut endpoint)
        .iter()
        .find_map(|command| match command {
            Command::Media(MediaCmd::Fetch { request, .. }) => Some(*request),
            _ => None,
        });
    let Some(request) = request else {
        panic!("a download expected");
    };
    assert!(app.voice_fetch.is_some());

    let _ = app.update(core_event(Event::Error {
        area: Area::Media,
        request: Some(request),
        kind: ErrorKind::NotFound,
    }));
    assert!(app.voice_fetch.is_none());
    assert!(app.playback.is_none());
}

#[tokio::test]
async fn logout_stops_voice() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let (recording, recorder_calls) = recorder_logged(900, false);
    let _ = app.update(Message::RecordingStarted(
        RoomId::from("!design:lattice.test"),
        Ok(recording),
    ));
    let key = EventKey::Remote(EventId::from("$voice"));
    let generation = app.voice_generation;
    let (playing, player_calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 4000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
    assert!(app.recording.is_some() && app.playback.is_some());

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    assert!(app.recording.is_none());
    assert!(app.playback.is_none());
    assert!(wait_for_call(&recorder_calls, "cancel"));
    assert!(wait_for_call(&player_calls, "stop"));
}

#[tokio::test]
async fn room_change_stops_playback() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let _ = app.flush();
    let key = EventKey::Remote(EventId::from("$voice"));
    let generation = app.voice_generation;
    let (playing, calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 4000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::VoicePlaying(key, generation, Ok(playing)));
    assert!(app.playback.is_some());

    app.room
        .open(room_summary("!other:lattice.test", Membership::Joined));
    let _ = app.flush();
    assert!(app.playback.is_none());
    assert!(
        wait_for_call(&calls, "stop"),
        "the playback stops with the room"
    );
}

#[tokio::test]
async fn cycling_the_playback_speed_applies_to_the_player() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::PlaybackSpeed],
    }));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Choices {
        request: None,
        choices: vec![
            (
                core_api::extras::ModChoice::PlaybackSpeedDefault,
                "1".to_owned(),
            ),
            (
                core_api::extras::ModChoice::PlaybackSpeedRemember,
                "off".to_owned(),
            ),
            (
                core_api::extras::ModChoice::PlaybackSpeedLast,
                "1".to_owned(),
            ),
        ],
    }));
    let _ = app.flush();
    assert_eq!(app.playback_speed, Some(1.0));

    let key = EventKey::Remote(EventId::from("$voice"));
    let generation = app.voice_generation;
    let (playing, calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 4000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::VoicePlaying(key.clone(), generation, Ok(playing)));
    assert_eq!(calls_of(&calls), vec!["speed"]);

    let _ = app.room_intent(screens::room::Intent::Voice {
        key: key.clone(),
        source: MediaRef::plain(core_api::MxcUri::from("mxc://lattice.test/voice")),
        action: VoiceAction::CycleSpeed,
    });
    assert_eq!(app.playback_speed, Some(1.5));
    assert_eq!(calls_of(&calls), vec!["speed", "speed"]);
    assert!(app.playback.is_some());
}

#[tokio::test]
async fn stale_sound_results_are_stopped_and_stops_bump_the_generation() {
    let (mut app, _endpoint) = voice_app("!design:lattice.test");
    let before = app.sound_generation;
    let _task = app.play_sound_file(
        PathBuf::from("/nonexistent-lattice-sound.ogg"),
        100,
        false,
        None,
    );
    let requested = app.sound_generation;
    assert_eq!(requested, before.wrapping_add(1));
    app.stop_sound_playback();
    assert_eq!(app.sound_generation, requested.wrapping_add(1));

    let (stale, calls) = player(PlaybackProgress {
        position_ms: 0,
        duration_ms: 1000,
        playing: true,
        finished: false,
    });
    let _ = app.update(Message::SoundPlayed {
        generation: requested,
        report_error: false,
        account: None,
        result: Ok(stale),
    });
    assert!(
        wait_for_call(&calls, "stop"),
        "the stale sound player is stopped"
    );
    assert!(app.sound_playback.is_none());

    let stopped = app.sound_generation;
    app.stop_voice();
    assert_eq!(app.sound_generation, stopped.wrapping_add(1));
}
