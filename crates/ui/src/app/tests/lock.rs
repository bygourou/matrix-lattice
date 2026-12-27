//! The app lock (17.12): what a locked app shows, says and does.

use core_api::app_lock::{AppLock, LockError, LockLoad, LockPolicy, Passcode};
use core_api::calls::{
    CallIntent, CallsCmd, CallsEvt, LegacyCallState, LegacyCallVm, LegacyEndReason, LocalMediaVm,
};

use super::accounts::two_accounts;
use super::*;
use crate::screens::app_lock::{Cover, Message as LockScreen};
use crate::screens::call::{CallMessage, CallScreen};

/// A store that answers nothing by itself: the tests feed the answers as messages. It counts the
/// notes that the app locks.
#[derive(Default)]
struct NoStore(Arc<Mutex<u32>>);

impl AppLock for NoStore {
    fn load(&self) -> LockLoad {
        LockLoad::Off
    }
    fn unlock(&self, _: &Passcode) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn set(&self, _: &Passcode, _: &Passcode) -> Result<LockPolicy, LockError> {
        Err(LockError::Keyring)
    }
    fn clear(&self, _: &Passcode) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn set_policy(&self, _: LockPolicy) -> Result<(), LockError> {
        Err(LockError::Keyring)
    }
    fn note_locked(&self) {
        *self.0.lock().unwrap() += 1;
    }
    fn mark_locked(&self) -> Result<(), LockError> {
        Ok(())
    }
    fn forget(&self) -> Result<(), LockError> {
        Ok(())
    }
}

const ROOM: &str = "!design:lattice.test";

fn lockable(host: Host) -> Host {
    Host {
        app_lock: Some(Arc::new(NoStore::default())),
        ..host
    }
}

fn tell(app: &mut App, message: LockMessage) {
    let _ = app.update(Message::Lock(message));
}

fn loaded(app: &mut App, policy: LockPolicy, locked: bool) {
    tell(
        app,
        LockMessage::Loaded(LockLoad::Set {
            policy,
            locked,
            wait: Duration::ZERO,
        }),
    );
}

/// An app on the shell with a room, a passcode set, and open.
fn open_app(host: Host, policy: LockPolicy) -> App {
    let mut app = shell_with_room(lockable(host), ROOM);
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    loaded(&mut app, policy, false);
    assert!(!app.lock.covers());
    app
}

/// Whether `commands` restore a session.
fn restores(commands: Vec<Command>) -> bool {
    commands
        .iter()
        .any(|cmd| matches!(cmd, Command::Session(SessionCmd::RestoreSession { .. })))
}

/// Whether `text` is on the screen.
fn shows(app: &App, text: &str) -> bool {
    iced_test::simulator(app.view()).find(text).is_ok()
}

fn local_media(mic_muted: bool) -> LocalMediaVm {
    LocalMediaVm {
        audio_available: true,
        mic_muted,
        camera_on: false,
        screen_sharing: false,
        screen_share_available: true,
    }
}

fn legacy_event(room: &RoomId, state: LegacyCallState) -> Event {
    Event::Calls(CallsEvt::LegacyCall {
        request: None,
        room: room.clone(),
        call: Some(LegacyCallVm {
            call_id: "call-1".to_owned(),
            peer: UserId::from("@carol:example.org"),
            video: false,
            outgoing: false,
            state,
        }),
    })
}

/// Installs a joined group call in `ROOM` with the microphone as `mic_muted`.
fn group_call(app: &mut App, mic_muted: bool) {
    let room = RoomId::from(ROOM);
    let mut screen = CallScreen::new(room.clone());
    let _ = screen.update(CallMessage::Join(CallIntent::Audio));
    let request = match screen.take_outbox().as_slice() {
        [Command::Calls(CallsCmd::Join { request, .. })] => *request,
        other => panic!("expected one join, got {other:?}"),
    };
    screen.on_event(&Event::Calls(CallsEvt::Joined {
        request,
        room: room.clone(),
    }));
    screen.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room.clone(),
        media: local_media(mic_muted),
    }));
    let _ = screen.take_outbox();
    app.call_screens.insert(room, screen);
}

/// Installs a connected 1:1 call in `ROOM` with the microphone as `mic_muted`.
fn legacy_call(app: &mut App, mic_muted: bool) {
    let room = RoomId::from(ROOM);
    let mut screen = CallScreen::new(room.clone());
    screen.on_event(&legacy_event(&room, LegacyCallState::Connected));
    screen.on_event(&Event::Calls(CallsEvt::LocalMedia {
        room: room.clone(),
        media: local_media(mic_muted),
    }));
    let _ = screen.take_outbox();
    app.call_screens.insert(room, screen);
}

/// An open app with a core, its passcode set.
fn open_app_with_core() -> (App, core_api::CoreEndpoint) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), lockable(Host::default()));
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![room_summary(
        ROOM,
        Membership::Joined,
    )]));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    loaded(&mut app, LockPolicy::default(), false);
    let _ = sent(&mut endpoint);
    (app, endpoint)
}

#[tokio::test]
async fn no_session_is_restored_before_the_lock_is_read() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), lockable(Host::default()));
    let _ = app.update(Message::Host(HostEvent::ShowWindow));
    assert!(!restores(sent(&mut endpoint)));
    loaded(&mut app, LockPolicy::default(), true);
    assert_eq!(app.lock.cover(), Some(Cover::Locked));
    assert!(
        restores(sent(&mut endpoint)),
        "the sync starts behind the lock"
    );
}

#[tokio::test]
async fn a_known_lock_that_cannot_be_read_stays_closed() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), lockable(Host::default()));
    tell(
        &mut app,
        LockMessage::Loaded(LockLoad::Unreadable { known: true }),
    );
    assert_eq!(app.lock.cover(), Some(Cover::Keyring));
    assert!(!restores(sent(&mut endpoint)));
    // Read again: it still opens only with the passcode.
    loaded(
        &mut app,
        LockPolicy {
            at_start: false,
            ..LockPolicy::default()
        },
        false,
    );
    assert_eq!(app.lock.cover(), Some(Cover::Locked));
    assert!(restores(sent(&mut endpoint)));
}

#[tokio::test]
async fn an_unreadable_keyring_without_a_known_lock_reads_again_before_a_session_shows() {
    let mut app = shell_with_room(lockable(Host::default()), ROOM);
    tell(
        &mut app,
        LockMessage::Loaded(LockLoad::Unreadable { known: false }),
    );
    assert!(!app.lock.covers(), "the user is not kept out");
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account: account(),
    })));
    assert_eq!(app.lock.cover(), Some(Cover::Checking));
    tell(&mut app, LockMessage::Loaded(LockLoad::Off));
    assert!(!app.lock.covers());
}

#[tokio::test]
async fn a_locked_app_shows_the_lock_screen_only() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
    assert!(app.overlay.is_some());
    let name = room_summary(ROOM, Membership::Joined).name;
    let title = crate::t!("w11-lock-title", app = brand::APP_NAME);
    assert!(shows(&app, &name));
    tell(&mut app, LockMessage::Now);
    assert!(!shows(&app, &name));
    assert!(shows(&app, &title));
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert!(shows(&app, &name));
    assert!(app.overlay.is_some(), "the dialog is still open");
}

#[tokio::test]
async fn a_wrong_passcode_keeps_the_lock() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Now);
    tell(
        &mut app,
        LockMessage::Unlocked(Err(LockError::Wrong {
            wait: Duration::ZERO,
        })),
    );
    assert!(app.lock.covers());
    assert!(shows(&app, &crate::t!("w11-lock-wrong")));
}

#[tokio::test]
async fn without_a_passcode_nothing_locks() {
    let mut app = shell_with_room(lockable(Host::default()), ROOM);
    tell(&mut app, LockMessage::Loaded(LockLoad::Off));
    tell(&mut app, LockMessage::Now);
    let _ = app.update(Message::Host(HostEvent::Lock));
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(!app.lock.covers());
}

#[tokio::test]
async fn notifications_say_nothing_while_locked() {
    for hide_notifications in [true, false] {
        let (host, reports) = host_with_notifications();
        let mut app = open_app(
            host,
            LockPolicy {
                hide_notifications,
                ..LockPolicy::default()
            },
        );
        app.room.open(room_summary(ROOM, Membership::Joined));
        let _ = app.update(Message::WindowEvent(
            window::Id::unique(),
            window::Event::Focused,
        ));
        tell(&mut app, LockMessage::Now);
        // The room is open behind the lock, in a focused window: it notifies all the same.
        let _ = app.update(core_event(notification_event(ROOM, true)));
        let reports = reports.lock().unwrap();
        assert_eq!(reports.len(), 1);
        let text = format!("{:?}", reports[0]);
        for secret in ["Design", "Alice", "\"hi\""] {
            assert_eq!(text.contains(secret), !hide_notifications, "{text}");
        }
    }
}

#[tokio::test]
async fn links_and_clicks_wait_for_the_unlock() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Now);
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: ROOM.to_owned(),
        event: None,
    }));
    assert_eq!(app.room.current(), None, "nothing opens behind the lock");
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert_eq!(app.room.current(), Some(&RoomId::from(ROOM)));
}

#[tokio::test]
async fn the_window_locks_when_it_hides_or_is_minimised_as_set() {
    let policy = LockPolicy {
        on_hide: false,
        on_minimise: true,
        ..LockPolicy::default()
    };
    let mut app = open_app(Host::default(), policy);
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(!app.lock.covers());
    tell(&mut app, LockMessage::Minimised(Some(true)));
    assert!(app.lock.covers());

    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Minimised(Some(true)));
    assert!(!app.lock.covers());
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(app.lock.covers());
    let _ = app.update(Message::Host(HostEvent::ToggleWindow));
    assert!(app.lock.covers(), "showing the window does not open it");
}

#[tokio::test]
async fn the_app_locks_after_the_idle_time() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    app.lock.age(Duration::from_secs(4 * 60));
    tell(&mut app, LockMessage::Check);
    assert!(!app.lock.covers());
    app.lock.age(Duration::from_secs(2 * 60));
    // Input that comes first after a sleep does not hide the idle time.
    let _ = app.update(Message::UserActivity);
    tell(&mut app, LockMessage::Check);
    assert!(app.lock.covers());
}

#[tokio::test]
async fn an_incoming_call_is_announced_without_a_name() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Now);
    let _ = app.update(core_event(Event::Calls(CallsEvt::Ringing {
        room: RoomId::from(ROOM),
        notification: EventId::from("$ring:example.org"),
        sender: UserId::from("@carol:example.org"),
        intent: CallIntent::Video,
        ring: true,
        expires_at_ms: u64::MAX,
    })));
    assert!(shows(&app, &crate::t!("w11-lock-call")));
    assert!(!shows(&app, &room_summary(ROOM, Membership::Joined).name));
    tell(&mut app, LockMessage::Screen(LockScreen::Silence));
    assert!(app.lock.covers());
    assert_eq!(app.incoming.len(), 1, "it can be answered after the unlock");
}

#[tokio::test]
async fn a_call_on_the_lock_screen_shows_its_microphone_without_names() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Now);
    assert!(!shows(&app, &crate::t!("w11-lock-call-active")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-hang-up")));
    group_call(&mut app, false);
    assert!(shows(&app, &crate::t!("w11-lock-call-active")));
    assert!(shows(&app, &crate::t!("w11-lock-call-mute")));
    assert!(shows(&app, &crate::t!("w11-lock-call-hang-up")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-muted")));
    let name = room_summary(ROOM, Membership::Joined).name;
    assert!(!shows(&app, &name));
    assert!(!shows(&app, ROOM));
}

#[tokio::test]
async fn a_muted_call_on_the_lock_screen_shows_only_hang_up() {
    for legacy in [false, true] {
        let mut app = open_app(Host::default(), LockPolicy::default());
        if legacy {
            legacy_call(&mut app, true);
        } else {
            group_call(&mut app, true);
        }
        tell(&mut app, LockMessage::Now);
        assert!(shows(&app, &crate::t!("w11-lock-call-muted")));
        assert!(!shows(&app, &crate::t!("w11-lock-call-active")));
        assert!(shows(&app, &crate::t!("w11-lock-call-hang-up")));
        assert!(!shows(&app, &crate::t!("w11-lock-call-mute")));
        assert!(!shows(&app, "@carol:example.org"));
    }
}

#[tokio::test]
async fn a_call_on_the_lock_screen_follows_changes_while_locked() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    group_call(&mut app, false);
    tell(&mut app, LockMessage::Now);
    assert!(shows(&app, &crate::t!("w11-lock-call-active")));
    let _ = app.update(core_event(Event::Calls(CallsEvt::LocalMedia {
        room: RoomId::from(ROOM),
        media: local_media(true),
    })));
    assert!(shows(&app, &crate::t!("w11-lock-call-muted")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-active")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-mute")));
    let _ = app.update(core_event(Event::Calls(CallsEvt::Left {
        request: None,
        room: RoomId::from(ROOM),
    })));
    assert!(!shows(&app, &crate::t!("w11-lock-call-muted")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-hang-up")));
    assert!(app.lock.covers());
}

#[tokio::test]
async fn a_legacy_call_on_the_lock_screen_ends_when_the_call_ends() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    legacy_call(&mut app, false);
    tell(&mut app, LockMessage::Now);
    assert!(shows(&app, &crate::t!("w11-lock-call-active")));
    let _ = app.update(core_event(legacy_event(
        &RoomId::from(ROOM),
        LegacyCallState::Ended(LegacyEndReason::Hangup),
    )));
    assert!(!shows(&app, &crate::t!("w11-lock-call-active")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-hang-up")));
}

#[tokio::test]
async fn the_lock_screen_mutes_and_hangs_up_a_group_call() {
    let (mut app, mut endpoint) = open_app_with_core();
    group_call(&mut app, false);
    tell(&mut app, LockMessage::Now);
    let _ = sent(&mut endpoint);
    tell(&mut app, LockMessage::Screen(LockScreen::MuteMic));
    let commands = sent(&mut endpoint);
    assert!(
        matches!(
            commands.as_slice(),
            [Command::Calls(CallsCmd::SetMicMuted { muted: true, room, .. })]
                if room.as_str() == ROOM
        ),
        "{commands:?}"
    );
    tell(&mut app, LockMessage::Screen(LockScreen::HangUp));
    let commands = sent(&mut endpoint);
    assert!(
        matches!(
            commands.as_slice(),
            [Command::Calls(CallsCmd::Leave { room, .. })] if room.as_str() == ROOM
        ),
        "{commands:?}"
    );
}

#[tokio::test]
async fn the_lock_screen_mutes_and_hangs_up_a_legacy_call() {
    let (mut app, mut endpoint) = open_app_with_core();
    legacy_call(&mut app, false);
    tell(&mut app, LockMessage::Now);
    let _ = sent(&mut endpoint);
    tell(&mut app, LockMessage::Screen(LockScreen::MuteMic));
    let commands = sent(&mut endpoint);
    assert!(
        matches!(
            commands.as_slice(),
            [Command::Calls(CallsCmd::SetMicMuted { muted: true, room, .. })]
                if room.as_str() == ROOM
        ),
        "{commands:?}"
    );
    tell(&mut app, LockMessage::Screen(LockScreen::HangUp));
    let commands = sent(&mut endpoint);
    assert!(
        matches!(
            commands.as_slice(),
            [Command::Calls(CallsCmd::HangupLegacyCall { room, .. })]
                if room.as_str() == ROOM
        ),
        "{commands:?}"
    );
}

#[tokio::test]
async fn the_lock_screen_never_unmutes_a_call() {
    for legacy in [false, true] {
        let (mut app, mut endpoint) = open_app_with_core();
        if legacy {
            legacy_call(&mut app, true);
        } else {
            group_call(&mut app, true);
        }
        tell(&mut app, LockMessage::Now);
        let _ = sent(&mut endpoint);
        tell(&mut app, LockMessage::Screen(LockScreen::MuteMic));
        assert!(
            sent(&mut endpoint).is_empty(),
            "a muted call sends no command to turn the microphone on"
        );
        assert!(!shows(&app, &crate::t!("w11-lock-call-mute")));
    }
}

#[tokio::test]
async fn a_forgotten_passcode_signs_every_account_out_then_restarts() {
    let restarts = Arc::new(Mutex::new(0));
    let count = Arc::clone(&restarts);
    let host = Host {
        restart: Arc::new(move || *count.lock().unwrap() += 1),
        ..Host::default()
    };
    let (mut app, mut a, mut b, key_a, key_b) = two_accounts(host);
    app.host.app_lock = Some(Arc::new(NoStore::default()));
    loaded(&mut app, LockPolicy::default(), true);
    tell(&mut app, LockMessage::EraseAsked(Err("full".to_owned())));
    assert_eq!(app.lock.cover(), Some(Cover::Locked));

    tell(&mut app, LockMessage::EraseAsked(Ok(())));
    assert_eq!(app.lock.cover(), Some(Cover::Erasing));
    for endpoint in [&mut a, &mut b] {
        assert!(
            sent(endpoint)
                .iter()
                .any(|cmd| matches!(cmd, Command::Session(SessionCmd::Logout { .. })))
        );
    }
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::LoggedOut { request: None }),
    ));
    assert_eq!(*restarts.lock().unwrap(), 0, "the second one is awaited");
    let _ = app.update(Message::CoreStopped(key_b));
    assert_eq!(*restarts.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_server_that_does_not_answer_does_not_stop_the_erase() {
    let restarts = Arc::new(Mutex::new(0));
    let count = Arc::clone(&restarts);
    let host = Host {
        restart: Arc::new(move || *count.lock().unwrap() += 1),
        ..Host::default()
    };
    let (mut app, _a, _b, ..) = two_accounts(host);
    app.host.app_lock = Some(Arc::new(NoStore::default()));
    loaded(&mut app, LockPolicy::default(), true);
    tell(&mut app, LockMessage::EraseAsked(Ok(())));
    tell(&mut app, LockMessage::EraseDeadline);
    assert_eq!(*restarts.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_lock_removed_while_the_app_locks_opens_it() {
    let mut app = open_app(Host::default(), LockPolicy::default());
    tell(&mut app, LockMessage::Now);
    // Another change of the settings does not open it.
    tell(
        &mut app,
        LockMessage::Changed(Ok(Some(LockPolicy::default()))),
    );
    assert!(app.lock.covers());
    tell(&mut app, LockMessage::Changed(Ok(None)));
    assert!(!app.lock.covers(), "no passcode could open it any more");
    tell(&mut app, LockMessage::Now);
    assert!(!app.lock.covers(), "the lock is off");
}

#[tokio::test]
async fn locking_while_a_video_call_connects_leaves_the_camera_off() {
    let (mut app, mut endpoint) = open_app_with_core();
    let room = RoomId::from(ROOM);
    let mut screen = CallScreen::new(room.clone());
    let _ = screen.update(CallMessage::Join(CallIntent::Video));
    let request = match screen.take_outbox().as_slice() {
        [Command::Calls(CallsCmd::Join { request, .. })] => *request,
        other => panic!("expected one join, got {other:?}"),
    };
    app.call_screens.insert(room.clone(), screen);
    tell(&mut app, LockMessage::Now);
    assert!(shows(&app, &crate::t!("w11-lock-call-connecting")));
    assert!(shows(&app, &crate::t!("w11-lock-call-hang-up")));
    assert!(!shows(&app, &crate::t!("w11-lock-call-mute")));
    let _ = sent(&mut endpoint);

    let _ = app.update(core_event(Event::Calls(CallsEvt::Joined {
        request,
        room: room.clone(),
    })));
    let _ = app.update(core_event(Event::Calls(CallsEvt::LocalMedia {
        room,
        media: LocalMediaVm {
            camera_on: true,
            ..local_media(false)
        },
    })));
    let commands = sent(&mut endpoint);
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Calls(CallsCmd::SetCameraOn { on: false, .. }))),
        "{commands:?}"
    );
    assert!(shows(&app, &crate::t!("w11-lock-call-active")));
}

#[tokio::test]
async fn hanging_up_from_the_lock_screen_ends_a_call_that_connects() {
    let (mut app, _endpoint) = open_app_with_core();
    let room = RoomId::from(ROOM);
    let mut screen = CallScreen::new(room.clone());
    let _ = screen.update(CallMessage::Join(CallIntent::Audio));
    let _ = screen.take_outbox();
    app.call_screens.insert(room.clone(), screen);
    tell(&mut app, LockMessage::Now);
    tell(&mut app, LockMessage::Screen(LockScreen::HangUp));
    assert!(!shows(&app, &crate::t!("w11-lock-call-hang-up")));
    assert!(!app.call_screens[&room].connecting());
}

#[tokio::test]
async fn a_sound_that_tells_who_writes_does_not_play_while_locked() {
    use core_api::extras::{
        MessageRemindersEvt, NotificationSound, NotificationSoundSettings, Reminder, ReminderText,
        RoomNotificationSound,
    };

    // Any file that is there will do: nothing plays it.
    let sound = NotificationSound {
        name: "carol.ogg".to_owned(),
        path: concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").into(),
    };
    for hide_notifications in [true, false] {
        let (host, reports) = host_with_notifications();
        let mut app = open_app(
            host,
            LockPolicy {
                hide_notifications,
                ..LockPolicy::default()
            },
        );
        let _ = app.update(core_event(Event::Extras(ExtrasEvt::NotificationSounds {
            request: None,
            settings: NotificationSoundSettings {
                enabled: true,
                volume: 60,
                default: Some(sound.clone()),
                mention: Some(sound.clone()),
                rooms: vec![RoomNotificationSound {
                    room: RoomId::from(ROOM),
                    sound: sound.clone(),
                }],
            },
        })));
        tell(&mut app, LockMessage::Now);
        let before = app.sound_generation;
        let _ = app.update(core_event(notification_event(ROOM, true)));
        let _ = app.update(core_event(
            MessageRemindersEvt::Due {
                reminder: Reminder {
                    room: RoomId::from(ROOM),
                    event: EventId::from("$plan:lattice.test"),
                    room_name: ReminderText("Design".to_owned()),
                    sender_name: ReminderText("Alice".to_owned()),
                    preview: None,
                    gone: false,
                    due_ms: 1,
                    fired_ms: Some(1),
                },
                missed: false,
                silent: false,
                notify_open_room: true,
            }
            .into(),
        ));
        // One sound each: the system one, or the custom one with a silent notification.
        let reports = reports.lock().unwrap();
        let silent: Vec<bool> = reports.iter().map(|report| report.silent).collect();
        assert_eq!(silent, [!hide_notifications; 2]);
        let played = app.sound_generation.wrapping_sub(before);
        assert_eq!(played, if hide_notifications { 0 } else { 2 });
    }
}

#[tokio::test]
async fn no_background_account_is_restored_before_the_lock_is_known() {
    let (handle_a, mut a) = CoreHandle::channel();
    let (handle_b, mut b) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b], lockable(Host::default()));
    // The core of the shown account stops: nothing of it is waited for any more.
    let _ = app.update(Message::CoreStopped(AccountKey::FIRST));
    assert!(!restores(sent(&mut a)) && !restores(sent(&mut b)));
    tell(
        &mut app,
        LockMessage::Loaded(LockLoad::Unreadable { known: true }),
    );
    let _ = app.update(Message::Host(HostEvent::ShowWindow));
    assert!(!restores(sent(&mut b)), "a known lock cannot be read yet");
    loaded(&mut app, LockPolicy::default(), true);
    assert!(restores(sent(&mut b)));
}

#[tokio::test]
async fn notifications_say_nothing_until_the_lock_is_known() {
    let (host, reports) = host_with_notifications();
    let mut app = shell_with_room(lockable(host), ROOM);
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));
    let _ = app.update(core_event(notification_event(ROOM, true)));
    tell(
        &mut app,
        LockMessage::Loaded(LockLoad::Unreadable { known: false }),
    );
    let _ = app.update(core_event(notification_event(ROOM, true)));
    let reports = reports.lock().unwrap();
    assert_eq!(reports.len(), 2);
    for report in reports.iter() {
        let text = format!("{report:?}");
        assert!(
            !text.contains("Alice") && !text.contains("Design"),
            "{text}"
        );
    }
}

#[tokio::test]
async fn locking_before_the_lock_is_read_is_not_forgotten() {
    let mut app = App::with_host(None, lockable(Host::default()));
    let _ = app.update(Message::Host(HostEvent::Lock));
    let open = LockPolicy {
        at_start: false,
        ..LockPolicy::default()
    };
    loaded(&mut app, open, false);
    assert_eq!(app.lock.cover(), Some(Cover::Locked));
}

#[tokio::test]
async fn an_ended_session_does_not_show_its_account_before_the_lock_is_read() {
    let mut app = shell_with_room(lockable(Host::default()), ROOM);
    tell(
        &mut app,
        LockMessage::Loaded(LockLoad::Unreadable { known: false }),
    );
    let _ = app.update(core_event(Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    })));
    assert_eq!(app.lock.cover(), Some(Cover::Checking));
}

#[tokio::test]
async fn locking_is_noted_before_the_window_is_covered() {
    let notes = Arc::new(Mutex::new(0));
    let mut app = open_app(Host::default(), LockPolicy::default());
    app.host.app_lock = Some(Arc::new(NoStore(Arc::clone(&notes))));
    let _ = app.lock_now();
    assert_eq!(*notes.lock().unwrap(), 1, "without waiting for a job");
    let _ = app.lock_now();
    assert_eq!(*notes.lock().unwrap(), 1, "once");
}

#[tokio::test]
async fn a_lock_that_cannot_be_read_ends_on_a_screen_that_tries_again() {
    // What `load_lock` answers when its job panics.
    let job = tokio::task::spawn_blocking(|| -> LockLoad { panic!("the keyring library") });
    let answer = crate::app::lock::lock_answer(
        job,
        LockMessage::Loaded,
        LockMessage::Loaded(LockLoad::Unreadable { known: true }),
    )
    .await;
    let mut app = shell_with_room(lockable(Host::default()), ROOM);
    tell(&mut app, answer);
    assert_eq!(app.lock.cover(), Some(Cover::Keyring));
    assert!(shows(&app, &crate::t!("w11-lock-retry")));
    tell(&mut app, LockMessage::Screen(LockScreen::Retry));
    assert_eq!(app.lock.cover(), Some(Cover::Checking));
}

#[tokio::test]
async fn an_erase_is_not_undone_by_a_late_answer() {
    let (mut app, _a, _b, ..) = two_accounts(Host::default());
    app.host.app_lock = Some(Arc::new(NoStore::default()));
    loaded(&mut app, LockPolicy::default(), true);
    tell(&mut app, LockMessage::EraseAsked(Ok(())));
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    loaded(&mut app, LockPolicy::default(), false);
    assert_eq!(app.lock.cover(), Some(Cover::Erasing));
}

/// An open app in `ROOM`, recording a voice message, and the calls its recorder gets.
fn recording_app() -> (App, core_api::CoreEndpoint, Calls) {
    let (mut app, mut endpoint) = open_app_with_core();
    app.room.open(room_summary(ROOM, Membership::Joined));
    let _ = app.flush();
    let (recorder, calls) = recorder_logged(1500, false);
    let _ = app.update(Message::RecordingStarted(RoomId::from(ROOM), Ok(recorder)));
    assert!(app.records());
    let _ = sent(&mut endpoint);
    (app, endpoint, calls)
}

fn recorded(app: &App, result: Result<RecordedVoice, String>) -> LockMessage {
    LockMessage::Recorded {
        room: RoomId::from(ROOM),
        generation: app.recording_generation,
        result,
    }
}

#[tokio::test]
async fn a_voice_recording_ended_by_the_lock_can_be_sent_after_the_unlock() {
    let (mut app, mut endpoint, calls) = recording_app();
    tell(&mut app, LockMessage::Now);
    assert!(!app.records());
    assert!(wait_for_call(&calls, "stop"), "the microphone is off");
    let answer = recorded(
        &app,
        Ok(RecordedVoice {
            ogg: vec![1, 2, 3],
            duration_ms: 1500,
            waveform: vec![0.5],
        }),
    );
    let toasts = app.next_toast_id;
    tell(&mut app, answer);
    assert_eq!(app.next_toast_id, toasts, "told after the unlock");
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert_eq!(app.next_toast_id, toasts + 1);
    assert!(shows(&app, &crate::t!("w11-lock-recording-kept")));
    assert!(app.composer.is_recording());
    // The bar does not say that the microphone is on, now or at the next tick.
    assert!(shows(&app, &crate::t!("w11-voice-recording-stopped")));
    let _ = app.update(Message::AudioTick);
    assert!(shows(&app, &crate::t!("w11-voice-recording-stopped")));

    // It does not keep the app from locking by itself, and outlives a second lock.
    assert!(!app.records());
    app.lock.age(Duration::from_secs(10 * 60));
    tell(&mut app, LockMessage::Check);
    assert!(app.lock.covers());
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert_eq!(app.next_toast_id, toasts + 1, "told once");

    let _ = sent(&mut endpoint);
    let Some((room, in_reply_to, recorder)) = app.take_recording() else {
        panic!("the recording is kept");
    };
    let generation = app.recording_generation;
    let _ = app.update(Message::VoiceRecorded {
        room,
        in_reply_to,
        generation,
        result: recorder.stop(),
    });
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Timeline(TimelineCmd::SendVoice {
            duration_ms: 1500,
            ..
        })
    )));
}

#[tokio::test]
async fn a_voice_recording_lost_by_the_lock_is_told_after_the_unlock() {
    let (mut app, _endpoint, _calls) = recording_app();
    tell(&mut app, LockMessage::Now);
    // The unlock may come before the recorder answers.
    let toasts = app.next_toast_id;
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert_eq!(app.next_toast_id, toasts);
    let answer = recorded(&app, Err("no space".to_owned()));
    tell(&mut app, answer);
    assert_eq!(app.next_toast_id, toasts + 1);
    assert!(!app.composer.is_recording());
}

#[tokio::test]
async fn a_new_recording_is_not_taken_for_the_one_the_lock_ended() {
    let (mut app, _endpoint, _calls) = recording_app();
    tell(&mut app, LockMessage::Now);
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    let (recorder, _new) = recorder_logged(10, false);
    let _ = app.update(Message::RecordingStarted(RoomId::from(ROOM), Ok(recorder)));
    let answer = recorded(
        &app,
        Ok(RecordedVoice {
            ogg: vec![1],
            duration_ms: 1500,
            waveform: Vec::new(),
        }),
    );
    tell(&mut app, answer);
    assert!(app.records(), "the new one goes on");
    assert!(shows(&app, &crate::t!("w11-lock-recording-lost")));
}

#[tokio::test]
async fn a_voice_message_sent_just_before_the_lock_is_sent() {
    let (mut app, mut endpoint, _calls) = recording_app();
    let generation = app.recording_generation;
    let _ = app.send_recording();
    tell(&mut app, LockMessage::Now);
    let _ = app.update(Message::VoiceRecorded {
        room: RoomId::from(ROOM),
        in_reply_to: None,
        generation,
        result: Ok(RecordedVoice {
            ogg: vec![1],
            duration_ms: 900,
            waveform: Vec::new(),
        }),
    });
    assert!(
        sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::SendVoice { .. })))
    );
}

#[tokio::test]
async fn a_right_passcode_finishes_an_erase_that_started() {
    let restarts = Arc::new(Mutex::new(0));
    let host = Host {
        restart: {
            let restarts = Arc::clone(&restarts);
            Arc::new(move || *restarts.lock().unwrap() += 1)
        },
        ..Host::default()
    };
    let (mut app, _a, _b, key_a, key_b) = two_accounts(host);
    app.host.app_lock = Some(Arc::new(NoStore::default()));
    loaded(&mut app, LockPolicy::default(), true);
    tell(&mut app, LockMessage::Unlocked(Err(LockError::Erasing)));
    assert_eq!(app.lock.cover(), Some(Cover::Erasing));
    for key in [key_a, key_b] {
        let _ = app.update(Message::CoreStopped(key));
    }
    assert_eq!(*restarts.lock().unwrap(), 1);
}

#[tokio::test]
async fn an_account_signed_out_by_the_server_says_so_after_the_unlock() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), lockable(Host::default()));
    loaded(&mut app, LockPolicy::default(), true);
    let request = sent(&mut endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Session(SessionCmd::RestoreSession { request }) => Some(request),
            _ => None,
        })
        .unwrap();
    for event in [
        SessionEvt::LoginRequired { request },
        SessionEvt::LoggedOut { request: None },
    ] {
        let _ = app.update(core_event(Event::Session(event)));
    }
    tell(&mut app, LockMessage::Unlocked(Ok(())));
    assert!(app.lock.cover().is_none());
    assert_eq!(app.screen, Screen::Auth);
    assert!(shows(&app, &crate::t!("w11-auth-signed-out")));
}
