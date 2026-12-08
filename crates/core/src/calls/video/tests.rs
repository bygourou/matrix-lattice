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
fn paused_writer_removes_its_entry_and_writes_no_frame() {
    let channel = channel();
    let k = key("!a:localhost", "@alice:localhost:PHONE");
    let writer = Shared::new();
    channel.claim(&k, &writer);
    assert!(channel.write(&k, &writer, frame()));

    channel.set_paused(&k, &writer, true);

    assert!(channel.frames().borrow().is_empty());
    assert!(!channel.write(&k, &writer, frame()));
    assert!(channel.frames().borrow().is_empty());
}

#[test]
fn resumed_writer_writes_frames_again() {
    let channel = channel();
    let k = key("!a:localhost", "@alice:localhost:PHONE");
    let writer = Shared::new();
    channel.claim(&k, &writer);
    channel.set_paused(&k, &writer, true);

    channel.set_paused(&k, &writer, false);

    assert!(channel.write(&k, &writer, frame()));
    assert!(channel.frames().borrow().contains_key(&k));
}

#[test]
fn paused_old_writer_leaves_the_newer_entry() {
    let channel = channel();
    let k = key("!a:localhost", "@alice:localhost:PHONE");
    let old = Shared::new();
    channel.claim(&k, &old);
    let new = Shared::new();
    channel.claim(&k, &new);
    assert!(channel.write(&k, &new, frame()));

    channel.set_paused(&k, &old, true);

    assert!(channel.frames().borrow().contains_key(&k));
}

#[tokio::test]
async fn camera_paused_clears_the_frame_and_resumed_brings_it_back() {
    let fake = Arc::new(crate::calls::test_support::FakeCamera::default());
    let port: Arc<dyn CameraSource> = fake.clone();
    let channel = channel();
    let mut frames = channel.frames().subscribe();
    let key = key("!a:localhost", "@alice:localhost:PHONE");
    let camera = LocalCamera::start(&port, None, key.clone(), channel.clone(), Arc::default())
        .await
        .expect("the camera starts");
    let wait = std::time::Duration::from_secs(5);
    tokio::time::timeout(wait, frames.wait_for(|map| map.contains_key(&key)))
        .await
        .expect("a frame arrives")
        .expect("the channel is open");

    camera.set_paused(true);
    assert!(!channel.frames().borrow().contains_key(&key));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!channel.frames().borrow().contains_key(&key));

    camera.set_paused(false);
    tokio::time::timeout(wait, frames.wait_for(|map| map.contains_key(&key)))
        .await
        .expect("a frame arrives again")
        .expect("the channel is open");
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

/// Whether the RGBA bytes of a `width` x `height` frame are drawn by the UI at once.
fn drawn_at_once(width: u32, height: u32) -> bool {
    (width as usize) * (height as usize) * 4 < MAX_FRAME_BYTES
}

#[test]
fn fit_frame_keeps_frames_the_ui_draws_at_once() {
    // Element Web's low simulcast layer, a Lattice camera, and the biggest 16:9 that fits.
    for (width, height) in [(320, 180), (640, 360), (960, 540), (3, 3)] {
        assert_eq!(fit_frame(width, height), (width, height));
    }
}

#[test]
fn fit_frame_scales_element_web_camera_under_the_limit() {
    // Element Web's high simulcast layer: 3.5 MiB of RGBA, a tile the UI never drew.
    assert!(!drawn_at_once(1280, 720));
    let (width, height) = fit_frame(1280, 720);
    assert!(drawn_at_once(width, height));
    assert_eq!((width % 2, height % 2), (0, 0));
    let aspect = f64::from(width) / f64::from(height);
    assert!((aspect - 16.0 / 9.0).abs() < 0.01, "aspect {aspect}");
    assert!(width >= 900, "scaled down too far: {width}x{height}");
}

#[test]
fn fit_frame_always_fits() {
    let sizes = [
        (1024, 512),
        (1280, 720),
        (1920, 1080),
        (2560, 1600),
        (3840, 2160),
        (7680, 4320),
        (1, 5_000_000),
        (5_000_000, 1),
        (u32::MAX, u32::MAX),
    ];
    for (width, height) in sizes {
        let (fit_width, fit_height) = fit_frame(width, height);
        assert!(
            fit_width > 0 && fit_height > 0 && drawn_at_once(fit_width, fit_height),
            "{width}x{height} gave {fit_width}x{fit_height}"
        );
    }
}

/// A `width` x `height` RGBA frame: red on the left half, blue on the right half.
fn halves(width: u32, height: u32) -> RgbaFrame {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..height {
        for x in 0..width {
            let pixel = if x < width / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            data.extend_from_slice(&pixel);
        }
    }
    RgbaFrame {
        width,
        height,
        data,
    }
}

#[test]
fn preview_frame_scales_a_full_hd_screen_under_the_limit() {
    // A 1080p screen share: 8 MiB of RGBA, our own tile stayed blank.
    let vm = preview_frame(halves(1920, 1080));
    assert_eq!((vm.width, vm.height), fit_frame(1920, 1080));
    assert!(frame_is_valid(vm.width, vm.height, vm.rgba.len()));
    assert!(vm.rgba.len() < MAX_FRAME_BYTES);
    let aspect = f64::from(vm.width) / f64::from(vm.height);
    assert!((aspect - 16.0 / 9.0).abs() < 0.01, "aspect {aspect}");
    // The picture is the same: red on the left, blue on the right, on every row.
    let row = vm.width as usize * 4;
    for line in vm.rgba.chunks_exact(row) {
        assert_eq!(line.get(..4), Some(&[255, 0, 0, 255][..]));
        assert_eq!(line.get(row - 4..), Some(&[0, 0, 255, 255][..]));
    }
}

/// A `width` x `height` RGBA checker of black and white pixels, opaque.
fn checker(width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let level = if (x + y) % 2 == 0 { 0 } else { 255 };
            data.extend_from_slice(&[level, level, level, 255]);
        }
    }
    data
}

#[test]
fn scale_rgba_averages_a_checker_downscaled() {
    // Each target pixel covers one 2x2 block: two black and two white pixels average to grey.
    assert_eq!(scale_rgba(&checker(2, 2), 2, 2, 1, 1), [128, 128, 128, 255]);
    let scaled = scale_rgba(&checker(8, 4), 8, 4, 4, 2);
    assert_eq!(scaled.len(), 4 * 2 * 4);
    assert!(
        scaled
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [128, 128, 128, 255])
    );
}

#[test]
fn scale_rgba_blends_a_one_pixel_line_instead_of_dropping_it() {
    // A white column one pixel wide on black, scaled 3 -> 2: it shows in both target pixels.
    let mut data = vec![0u8; 3 * 4];
    data[4..8].copy_from_slice(&[255, 255, 255, 255]);
    let scaled = scale_rgba(&data, 3, 1, 2, 1);
    assert_eq!(scaled.len(), 8);
    assert!(
        scaled
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[0] > 0 && px[0] < 255)
    );
}

#[test]
fn scale_rgba_never_panics_on_odd_input() {
    assert!(scale_rgba(&[], 0, 0, 1, 1).is_empty());
    assert!(scale_rgba(&checker(2, 2), 2, 2, 0, 0).is_empty());
    // Data shorter than the frame: a shorter result.
    assert!(scale_rgba(&checker(2, 1), 2, 2, 1, 1).len() <= 4);
    // Scaling up repeats pixels.
    assert_eq!(
        scale_rgba(&[9, 8, 7, 6], 1, 1, 2, 2),
        [9, 8, 7, 6].repeat(4)
    );
}

#[test]
fn preview_frame_keeps_a_small_frame() {
    for (width, height) in [(2, 2), (640, 360), (960, 540)] {
        let frame = halves(width, height);
        let data = frame.data.clone();
        let vm = preview_frame(frame);
        assert_eq!((vm.width, vm.height), (width, height));
        assert_eq!(&*vm.rgba, &data[..]);
    }
}

#[tokio::test]
async fn pump_shows_a_full_hd_capture_under_the_limit() {
    let channel = channel();
    let mut frames = channel.frames().subscribe();
    let key = key("!a:localhost", "@alice:localhost:PHONE");
    let shared = Arc::new(Shared::new());
    channel.claim(&key, &shared);
    let (tx, rx) = mpsc::channel(FRAME_QUEUE);
    let task = tokio::spawn(pump(rx, key.clone(), channel, Arc::clone(&shared), None));
    assert!(tx.send(halves(1920, 1080)).await.is_ok());
    let shown = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        frames.wait_for(|map| map.contains_key(&key)),
    )
    .await;
    let size = match shown {
        Ok(Ok(map)) => map.get(&key).map(|vm| (vm.width, vm.height, vm.rgba.len())),
        _ => None,
    };
    task.abort();
    let (width, height) = fit_frame(1920, 1080);
    assert_eq!(size, Some((width, height, (width * height * 4) as usize)));
}

#[cfg(feature = "calls")]
#[test]
fn tile_frame_scales_an_element_web_camera_frame() {
    let vm = tile_frame(I420Buffer::new(1280, 720));
    assert_eq!((vm.width, vm.height), fit_frame(1280, 720));
    assert!(frame_is_valid(vm.width, vm.height, vm.rgba.len()));
    assert!(vm.rgba.len() < MAX_FRAME_BYTES);
}

#[cfg(feature = "calls")]
#[test]
fn tile_frame_keeps_a_small_frame() {
    let vm = tile_frame(I420Buffer::new(640, 360));
    assert_eq!((vm.width, vm.height), (640, 360));
    assert_eq!(vm.rgba.len(), 640 * 360 * 4);
}

#[cfg(feature = "calls")]
#[test]
fn track_stats_are_due_every_interval() {
    let start = std::time::Instant::now();
    let mut stats = TrackStats::new(start);
    assert!(!stats.record((320, 180), true, start));
    assert!(!stats.record((1280, 720), false, start + STATS_EVERY / 2));
    assert!(stats.record((1280, 720), true, start + STATS_EVERY));
    assert_eq!(
        (stats.frames, stats.written, stats.size),
        (3, 2, (1280, 720))
    );
    assert!(!stats.record((1280, 720), true, start + STATS_EVERY + STATS_EVERY / 2));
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
    let track =
        LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source)).rtc_track();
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
    let port: Arc<dyn ScreenSource> = Arc::new(crate::calls::test_support::FakeScreen::failing());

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
