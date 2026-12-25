use super::*;
use crate::host::HostNotification;
use crate::screens::extras::streamer;

/// The unread reports a test host received, in order.
pub(super) type UnreadReports = Arc<Mutex<Vec<(u32, bool)>>>;

/// The custom sounds a test host played, with their volume.
type PlayedSounds = Arc<Mutex<Vec<(Vec<u8>, u8)>>>;

/// A host whose unread reports are collected in the returned list.
pub(super) fn host_with_unread() -> (Host, UnreadReports) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let host = Host {
        on_unread: Arc::new(move |count, highlight| {
            sink.lock().unwrap().push((count, highlight));
        }),
        ..Host::default()
    };
    (host, seen)
}

pub(super) fn room_with_unread(
    id: &str,
    membership: Membership,
    unread: u64,
    highlights: u64,
) -> RoomSummary {
    RoomSummary {
        unread_count: unread,
        highlight_count: highlights,
        ..room_summary(id, membership)
    }
}

#[test]
fn unread_state_counts_joined_rooms_only() {
    let rooms = [
        room_with_unread("!a:x", Membership::Joined, 3, 0),
        room_with_unread("!b:x", Membership::Joined, 2, 1),
        room_with_unread("!c:x", Membership::Invited, 9, 4),
    ];
    assert_eq!(unread_state(&rooms), (5, true));
    assert_eq!(unread_state(&[]), (0, false));
}

#[test]
fn unread_is_reported_only_when_it_changes() {
    let (host, seen) = host_with_unread();
    let mut app = App::with_host(None, host);
    let joined = vec![room_with_unread("!a:x", Membership::Joined, 1, 0)];
    let _ = app.update(room_list_diff(ListDiff::Reset(joined.clone())));
    let _ = app.update(room_list_diff(ListDiff::Reset(joined)));
    assert_eq!(*seen.lock().unwrap(), vec![(1, false)]);

    let highlighted = vec![room_with_unread("!a:x", Membership::Joined, 1, 2)];
    let _ = app.update(room_list_diff(ListDiff::Reset(highlighted)));
    assert_eq!(*seen.lock().unwrap(), vec![(1, false), (1, true)]);
}

#[test]
fn toggle_window_hides_then_shows() {
    let mut app = App::new(None);
    assert!(app.window_visible);
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(!app.window_visible);
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(app.window_visible);
}

#[test]
fn start_hidden_starts_with_the_window_hidden() {
    let mut host = Host::default();
    host.window.start_hidden = true;
    let app = App::with_host(None, host);
    assert!(!app.window_visible);
}

#[test]
fn close_request_hides_the_window_when_closing_to_tray() {
    let host = Host {
        close_to_tray: true,
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    let id = window::Id::unique();
    let _ = app.update(Message::WindowEvent(id, window::Event::CloseRequested));
    assert!(!app.window_visible);
}

#[test]
fn tray_setting_change_updates_close_to_tray() {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&shown);
    let host = Host {
        tray_supported: true,
        set_tray_visible: Arc::new(move |on| {
            sink.lock().unwrap_or_else(PoisonError::into_inner).push(on)
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    assert!(!app.host.close_to_tray);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: MINIMISE_TO_TRAY.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    })));

    assert!(app.host.close_to_tray);
    assert_eq!(
        *shown.lock().unwrap_or_else(PoisonError::into_inner),
        [true]
    );

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: MINIMISE_TO_TRAY.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(false)),
    })));
    assert!(!app.host.close_to_tray);
}

#[test]
fn app_menu_setting_change_reaches_the_host() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    let host = Host {
        app_menu_supported: true,
        set_app_menu_entry: Arc::new(move |on| {
            sink.lock().unwrap_or_else(PoisonError::into_inner).push(on)
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);

    for on in [false, true] {
        let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
            key: APP_MENU_ENTRY.key.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(on)),
        })));
    }

    assert_eq!(
        *calls.lock().unwrap_or_else(PoisonError::into_inner),
        [false, true]
    );
}

#[test]
fn spell_setting_change_configures_the_host() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    let host = Host {
        configure_spell_check: Arc::new(move |on, languages| {
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((on, languages))
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: SPELL_CHECK.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(false)),
    })));
    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: SPELL_CHECK_LANGUAGES.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(["fr_FR", "en_US"])),
    })));

    assert_eq!(
        *calls.lock().unwrap_or_else(PoisonError::into_inner),
        [
            (false, None),
            (false, Some(vec!["fr_FR".to_owned(), "en_US".to_owned()])),
        ]
    );
}

#[test]
fn languages_change_keeps_the_stored_switch() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&calls);
    let host = Host {
        configure_spell_check: Arc::new(move |on, languages| {
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((on, languages))
        }),
        spell_check_init: (false, None),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: SPELL_CHECK_LANGUAGES.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(["fr_FR"])),
    })));

    assert_eq!(
        *calls.lock().unwrap_or_else(PoisonError::into_inner),
        [(false, Some(vec!["fr_FR".to_owned()]))]
    );
}

#[test]
fn spell_check_ready_rechecks_the_composers() {
    let loaded = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&loaded);
    let host = Host {
        spell_check: Arc::new(move |text: &str| {
            if !flag.load(std::sync::atomic::Ordering::SeqCst) {
                return Vec::new();
            }
            text.find("teh").map(|at| at..at + 3).into_iter().collect()
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    app.composer.set_text_unchecked("teh cat");
    app.thread_composer.set_text_unchecked("teh");
    assert!(app.composer.spelled_ranges().is_empty());

    loaded.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = app.update(Message::Host(HostEvent::SpellCheckReady));

    assert_eq!(app.composer.spelled_ranges(), vec![0..3]);
    assert_eq!(app.thread_composer.spelled_ranges(), vec![0..3]);
}

#[test]
fn maximising_keeps_the_normal_size_and_position() {
    let mut app = App::new(None);
    let id = window::Id::unique();
    let _ = app.update(Message::WindowEvent(
        id,
        window::Event::Moved(iced::Point::new(40.0, 30.0)),
    ));
    let _ = app.update(Message::WindowResized(iced::Size::new(900.0, 700.0), false));
    let _ = app.update(Message::WindowResized(
        iced::Size::new(1920.0, 1080.0),
        true,
    ));
    let _ = app.update(Message::WindowEvent(
        id,
        window::Event::Moved(iced::Point::new(0.0, 0.0)),
    ));
    let _ = app.update(Message::WindowResized(iced::Size::new(0.0, 0.0), false));
    let geometry = app.window_geometry;
    assert_eq!((geometry.width, geometry.height), (900, 700));
    assert_eq!((geometry.x, geometry.y), (Some(40), Some(30)));
    assert!(geometry.maximised);
}

#[test]
fn settings_dialog_size_follows_the_window() {
    // 1920x1080: the width is capped at 980, the body is 80% less the chrome.
    let full = settings_dialog_size(Size::new(1920.0, 1080.0));
    assert_eq!(full.width, SETTINGS_WIDTH);
    assert_eq!(full.height, 1080.0 * 0.8 - SETTINGS_CHROME_HEIGHT);

    // 960x600: the width is 90% of the window, the body is floored.
    let small = settings_dialog_size(Size::new(960.0, 600.0));
    assert_eq!(small.width, 864.0);
    assert_eq!(small.height, SETTINGS_MIN_BODY_HEIGHT);

    // A window just wide enough for the cap keeps the cap.
    assert_eq!(
        settings_dialog_size(Size::new(1200.0, 1000.0)).width,
        SETTINGS_WIDTH
    );
}

#[test]
fn quick_switcher_body_follows_the_window_height() {
    // 1920x1080: 80% of the height less the chrome.
    let full = quick_switcher_body_max_height(Size::new(1920.0, 1080.0));
    assert_eq!(full, 1080.0 * 0.8 - QUICK_SWITCHER_CHROME_HEIGHT);

    // 960x600: still below the window's 80%.
    let small = quick_switcher_body_max_height(Size::new(960.0, 600.0));
    assert_eq!(small, 600.0 * 0.8 - QUICK_SWITCHER_CHROME_HEIGHT);
    assert!(small < 600.0 * 0.8);

    // A very short window keeps the body usable, not zero.
    assert_eq!(
        quick_switcher_body_max_height(Size::new(800.0, 200.0)),
        80.0
    );
    assert_eq!(QUICK_SWITCHER_WIDTH, 800.0);
}

#[test]
fn resize_while_maximised_updates_the_window_size() {
    let mut app = App::new(None);
    let _ = app.update(Message::WindowResized(
        iced::Size::new(1920.0, 1080.0),
        true,
    ));
    assert_eq!(app.window_size, iced::Size::new(1920.0, 1080.0));
    let _ = app.update(Message::WindowResized(iced::Size::new(0.0, 0.0), true));
    assert_eq!(app.window_size, iced::Size::new(1920.0, 1080.0));
}

#[test]
fn clipboard_image_encodes_to_png() {
    let image = ClipboardImage {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
    };
    let png = encode_png(image).expect("a PNG of a valid image");
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
}

#[test]
fn clipboard_image_with_the_wrong_size_is_refused() {
    let image = ClipboardImage {
        width: 2,
        height: 2,
        rgba: vec![0; 4],
    };
    assert_eq!(encode_png(image), None);
}

#[tokio::test]
async fn host_events_reach_the_stream_once() {
    let (tx, rx) = mpsc::unbounded_channel();
    let host = Host {
        events: Mutex::new(Some(rx)),
        ..Host::default()
    };
    let app = App::with_host(None, host);
    tx.send(HostEvent::ShowWindow).unwrap();

    let mut stream = Box::pin(host_sub(&HostSource(app.host_events.clone())));
    let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    assert!(
        matches!(next, Some(Message::Host(HostEvent::ShowWindow))),
        "got {next:?}"
    );
    assert!(app.host_events.lock().unwrap().is_none());
}

/// The desktop notifications a test host received, in order.
pub(super) type NotificationReports = Arc<Mutex<Vec<HostNotification>>>;

/// A host whose desktop notifications are collected in the returned list.
pub(super) fn host_with_notifications() -> (Host, NotificationReports) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let host = Host {
        on_notification: Arc::new(move |notification| {
            sink.lock().unwrap().push(notification);
        }),
        ..Host::default()
    };
    (host, seen)
}

/// An app on the shell whose room list holds `room`, with nothing open.
pub(super) fn shell_with_room(host: Host, room: &str) -> App {
    let mut app = App::with_host(None, host);
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        room,
        Membership::Joined,
    )]));
    app
}

/// A core event saying a message of `room` should notify.
pub(super) fn notification_event(room: &str, noisy: bool) -> Event {
    Event::Rooms(RoomsEvt::Notification(NotificationItem {
        room: RoomId::from(room),
        room_name: "Design".to_owned(),
        event: EventId::from("$event:lattice.test"),
        sender_name: "Alice".to_owned(),
        body: "hi".to_owned(),
        is_dm: false,
        is_noisy: noisy,
        is_highlight: false,
    }))
}

#[test]
fn notification_is_skipped_while_the_window_is_focused_on_its_room() {
    let (host, reports) = host_with_notifications();
    let mut app = shell_with_room(host, "!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let id = window::Id::unique();
    let _ = app.update(Message::WindowEvent(id, window::Event::Focused));
    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));
    assert!(reports.lock().unwrap().is_empty());
}

#[test]
fn notification_is_shown_when_unfocused_or_in_another_room() {
    let (host, reports) = host_with_notifications();
    let mut app = shell_with_room(host, "!design:lattice.test");
    // The features are read (none on): until then the names are hidden.
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let id = window::Id::unique();
    // Not focused yet: the open room's message is shown.
    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));
    let _ = app.update(Message::WindowEvent(id, window::Event::Focused));
    // Focused, but the message is in another room.
    let _ = app.update(core_event(notification_event("!other:lattice.test", false)));
    let _ = app.update(Message::WindowEvent(id, window::Event::Unfocused));
    // Unfocused again, back in the open room.
    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));

    let reports = reports.lock().unwrap();
    assert_eq!(reports.len(), 3);
    assert_eq!(reports[0].room_id, "!design:lattice.test");
    assert_eq!(reports[0].room_name, "Design");
    assert_eq!(reports[0].sender_name, "Alice");
    assert_eq!(reports[0].body, "hi");
    assert!(!reports[0].silent);
    assert_eq!(reports[1].room_id, "!other:lattice.test");
    assert!(reports[1].silent, "a non-noisy event is silent");
}

#[test]
fn streamer_flag_follows_the_features_through_flush() {
    let features = |enabled: Vec<FeatureId>| {
        Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled,
        })
    };
    let mut app = App::with_host(None, Host::default());
    // Unknown until the features are read: the names stay hidden.
    let _ = app.flush();
    assert!(
        avatar::streamer_mode(),
        "hidden while the features are unknown"
    );
    app.extras.on_event(&features(Vec::new()));
    let _ = app.flush();
    assert!(!avatar::streamer_mode(), "off once the features say so");
    app.extras
        .on_event(&features(vec![FeatureId::StreamerMode]));
    let _ = app.flush();
    assert!(avatar::streamer_mode(), "on with the feature");
    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    assert!(avatar::streamer_mode(), "unknown again after logout");
    app.extras.on_event(&features(Vec::new()));
    let _ = app.flush();
    assert!(!avatar::streamer_mode());
}

#[test]
fn streamer_mode_masks_the_desktop_notification_only_while_on() {
    let (host, reports) = host_with_notifications();
    let mut app = shell_with_room(host, "!design:lattice.test");
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::StreamerMode],
    }));
    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));

    let reports = reports.lock().unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].room_id, "!design:lattice.test");
    assert_eq!(reports[0].room_name, streamer::MASK);
    assert_eq!(reports[0].sender_name, streamer::MASK);
    assert_ne!(reports[0].body, "hi", "the body is replaced");
    assert_eq!(reports[1].room_name, "Design");
    assert_eq!(reports[1].sender_name, "Alice");
    assert_eq!(reports[1].body, "hi");
}

#[tokio::test]
async fn custom_notification_sound_suppresses_the_system_sound_and_plays_its_file() {
    use core_api::extras::{NotificationSound, NotificationSoundSettings};

    let played: PlayedSounds = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&played);
    let (mut host, reports) = host_with_notifications();
    host.play_sound = Arc::new(move |bytes, volume| {
        sink.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((bytes, volume));
        Err("test playback".to_owned())
    });
    let mut app = shell_with_room(host, "!design:lattice.test");
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let default_path = std::env::temp_dir().join(format!("lattice-ping-{stamp}.ogg"));
    let mention_path = std::env::temp_dir().join(format!("lattice-mention-{stamp}.ogg"));
    std::fs::write(&default_path, b"ping").unwrap();
    std::fs::write(&mention_path, b"mention").unwrap();
    let settings = NotificationSoundSettings {
        enabled: true,
        volume: 60,
        default: Some(NotificationSound {
            name: "ping.ogg".to_owned(),
            path: default_path.clone(),
        }),
        mention: Some(NotificationSound {
            name: "mention.ogg".to_owned(),
            path: mention_path.clone(),
        }),
        rooms: Vec::new(),
    };
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::NotificationSounds {
        request: None,
        settings,
    })));
    assert_eq!(
        app.accounts.slots[&AccountKey::FIRST]
            .notification_sounds
            .volume,
        60
    );

    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));
    {
        let reports = reports.lock().unwrap();
        assert_eq!(reports.len(), 1);
        assert!(
            reports[0].silent,
            "the system sound is suppressed when a custom sound plays"
        );
    }
    for _ in 0..200 {
        if !played.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        *played.lock().unwrap(),
        vec![(b"ping".to_vec(), 60)],
        "the custom sound plays at its volume"
    );

    // A highlight uses the mention sound.
    let mut item = core_api::rooms::NotificationItem {
        room: RoomId::from("!design:lattice.test"),
        room_name: "Design".to_owned(),
        event: EventId::from("$event:lattice.test"),
        sender_name: "Alice".to_owned(),
        body: "hi".to_owned(),
        is_dm: false,
        is_noisy: true,
        is_highlight: true,
    };
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::Notification(
        item.clone(),
    ))));
    for _ in 0..200 {
        if played.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(played.lock().unwrap()[1], (b"mention".to_vec(), 60));

    // A non-noisy event plays no custom sound and stays silent.
    item.is_noisy = false;
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::Notification(item))));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(played.lock().unwrap().len(), 2);
    let reports = reports.lock().unwrap();
    assert!(reports.last().unwrap().silent);
    let _ = std::fs::remove_file(default_path);
    let _ = std::fs::remove_file(mention_path);
}

#[test]
fn missing_custom_sound_keeps_the_system_sound_and_refreshes_settings() {
    use core_api::extras::{NotificationSound, NotificationSoundSettings};

    let (handle, mut endpoint) = CoreHandle::channel();
    let (host, reports) = host_with_notifications();
    let mut app = App::with_host(Some(handle), host);
    app.screen = Screen::Shell;
    let _ = sent(&mut endpoint);
    let missing = std::env::temp_dir().join("lattice-missing-sound-file.ogg");
    let _ = std::fs::remove_file(&missing);
    let settings = NotificationSoundSettings {
        enabled: true,
        volume: 60,
        default: Some(NotificationSound {
            name: "missing.ogg".to_owned(),
            path: missing,
        }),
        mention: None,
        rooms: Vec::new(),
    };
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::NotificationSounds {
        request: None,
        settings,
    })));
    let _ = sent(&mut endpoint);

    let _ = app.update(core_event(notification_event("!design:lattice.test", true)));

    let reports = reports.lock().unwrap();
    assert_eq!(reports.len(), 1);
    assert!(
        !reports[0].silent,
        "the system sound plays when the custom file is missing"
    );
    assert!(app.pending_sounds.is_empty());
    assert!(
        sent(&mut endpoint).iter().any(|command| matches!(
            command,
            Command::Extras(core_api::ExtrasCmd::GetNotificationSounds { .. })
        )),
        "the sound settings are read again"
    );
}

#[test]
fn failed_custom_sound_playback_refreshes_the_account_settings() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    app.screen = Screen::Shell;
    let _ = sent(&mut endpoint);
    let generation = app.sound_generation;
    let _ = app.sound_played(
        generation,
        false,
        Some(AccountKey::FIRST),
        Err("cannot decode".to_owned()),
    );
    assert!(
        sent(&mut endpoint).iter().any(|command| matches!(
            command,
            Command::Extras(core_api::ExtrasCmd::GetNotificationSounds { .. })
        )),
        "the settings are refreshed so later notifications fall back"
    );
}

#[tokio::test]
async fn a_burst_of_notification_sounds_plays_only_the_newest() {
    use core_api::extras::{NotificationSound, NotificationSoundSettings};

    let played: PlayedSounds = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&played);
    let (mut host, _reports) = host_with_notifications();
    host.play_sound = Arc::new(move |bytes, volume| {
        sink.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((bytes, volume));
        Err("test playback".to_owned())
    });
    let mut app = App::with_host(None, host);
    app.screen = Screen::Shell;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let first_path = std::env::temp_dir().join(format!("lattice-first-{stamp}.ogg"));
    let second_path = std::env::temp_dir().join(format!("lattice-second-{stamp}.ogg"));
    std::fs::write(&first_path, b"first").unwrap();
    std::fs::write(&second_path, b"second").unwrap();
    let settings = NotificationSoundSettings {
        enabled: true,
        volume: 60,
        default: Some(NotificationSound {
            name: "first.ogg".to_owned(),
            path: first_path.clone(),
        }),
        mention: Some(NotificationSound {
            name: "second.ogg".to_owned(),
            path: second_path.clone(),
        }),
        rooms: Vec::new(),
    };
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::NotificationSounds {
        request: None,
        settings,
    })));
    let normal = core_api::rooms::NotificationItem {
        room: RoomId::from("!design:lattice.test"),
        room_name: "Design".to_owned(),
        event: EventId::from("$one:lattice.test"),
        sender_name: "Alice".to_owned(),
        body: "one".to_owned(),
        is_dm: false,
        is_noisy: true,
        is_highlight: false,
    };
    let mut highlight = normal.clone();
    highlight.event = EventId::from("$two:lattice.test");
    highlight.is_highlight = true;
    app.send_notification(AccountKey::FIRST, &normal);
    app.send_notification(AccountKey::FIRST, &highlight);
    assert_eq!(app.pending_sounds.len(), 2);

    let _ = app.flush();
    for _ in 0..200 {
        if !played.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        *played.lock().unwrap(),
        vec![(b"second".to_vec(), 60)],
        "only the newest queued sound is decoded and played"
    );
    let _ = std::fs::remove_file(first_path);
    let _ = std::fs::remove_file(second_path);
}
