use super::*;

#[test]
fn core_crypto_status_reaches_the_shell_banners() {
    let mut app = App::new(None);
    let device = account().device_id;
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account: account(),
    })));
    feed_crypto(
        &mut app,
        crypto(DeviceVerification::Unverified, RecoveryStatus::Disabled),
    );
    // Not decided until the saved "Later" of this device is read.
    assert!(app.shell.banners().is_empty());
    let _ = app.update(core_event(Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: format!("{}{device}", screens::shell::VERIFY_SNOOZE_PREFIX),
        level: SettingLevel::Account,
        value: None,
    })));

    assert_eq!(app.shell.banners(), vec![Banner::VerifySession]);
}

#[test]
fn enter_shell_twice_sends_start_sync_once() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = app.enter_shell();
    let _ = sent(&mut endpoint);
    let _ = app.enter_shell();

    let commands = sent(&mut endpoint);
    assert!(
        !commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
    );
}

#[test]
fn settings_intent_opens_user_settings() {
    let mut app = App::new(None);
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
}

#[test]
fn close_overlay_closes_user_settings() {
    let mut app = App::new(None);
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
    assert!(app.user_settings.is_open());

    let _ = app.update(Message::CloseOverlay);

    assert_eq!(app.overlay, None);
    assert!(!app.user_settings.is_open());
}

#[test]
fn user_settings_open_verification_switches_overlay() {
    let mut app = App::new(None);
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));

    let _ = app.user_settings_intent(screens::user_settings::Intent::OpenVerification(
        screens::verification::Entry::VerifyDevice,
    ));

    assert_eq!(app.overlay, Some(Overlay::Verification));
    assert!(!app.user_settings.is_open());
}

#[test]
fn space_settings_intent_opens_room_settings_and_close_clears_it() {
    let mut app = App::new(None);
    let space = RoomId::from("!space:example.org");
    let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
        space.clone(),
    )));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert_eq!(app.room_settings.room(), Some(&space));

    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert_eq!(app.room_settings.room(), None);
}

#[test]
fn space_settings_open_as_space() {
    let mut app = App::new(None);
    let space = RoomId::from("!space:example.org");
    let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
        space.clone(),
    )));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert!(app.room_settings.is_space());

    let _ = app.update(Message::CloseOverlay);
    let room = RoomId::from("!room:example.org");
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room,
        screens::room_list::RoomAction::Settings,
    )));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert!(!app.room_settings.is_space());
}

#[test]
fn room_settings_open_room_intent_closes_the_dialog_and_opens_the_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    app.overlay = Some(Overlay::RoomSettings);
    app.room_settings
        .open(RoomId::from("!design:lattice.test"), None, false);
    let _ = app.room_settings_intent(screens::room_settings::Intent::OpenRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    assert_eq!(app.overlay, None);
    assert_eq!(app.room_settings.room(), None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn space_explorer_open_forgets_the_waiting_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));
    assert!(app.pending_open.is_some());

    let _ = app.spaces_intent(screens::spaces::Intent::OpenRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        "!upgraded:lattice.test",
        Membership::Joined,
    ))));
    let _ = app.flush();

    assert_eq!(app.pending_open, None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test"),
        "the room picked in the explorer stays open"
    );
}

#[test]
fn quick_switcher_open_forgets_the_waiting_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));
    assert!(app.pending_open.is_some());

    let _ = app.quick_switcher_outcome(SwitcherOutcome::OpenRoom(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        "!upgraded:lattice.test",
        Membership::Joined,
    ))));
    let _ = app.flush();

    assert_eq!(app.pending_open, None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test"),
        "the room picked in the switcher stays open"
    );
}

#[test]
fn failed_upgrade_invites_show_a_toast() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let toasts = app.next_toast_id;
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::UpgradeInvitesFailed {
        old: RoomId::from("!design:lattice.test"),
        new: RoomId::from("!upgraded:lattice.test"),
        users: vec![
            UserId::from("@alice:lattice.test"),
            UserId::from("@bob:lattice.test"),
        ],
    })));
    assert_eq!(
        app.next_toast_id,
        toasts + 1,
        "the members that were not invited are reported"
    );
}

#[test]
fn open_of_an_unlisted_room_waits_for_the_room_list_diff() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let upgraded = RoomId::from("!upgraded:lattice.test");
    let _ = app.open_room(&upgraded);
    assert_eq!(app.pending_open, Some(upgraded));

    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        "!upgraded:lattice.test",
        Membership::Joined,
    ))));
    let _ = app.flush();

    assert_eq!(app.pending_open, None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!upgraded:lattice.test")
    );
}

#[test]
fn explicit_open_of_another_room_forgets_the_waiting_room() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.open_room(&RoomId::from("!upgraded:lattice.test"));

    let _ = app.open_room(&RoomId::from("!design:lattice.test"));
    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        "!upgraded:lattice.test",
        Membership::Joined,
    ))));
    let _ = app.flush();

    assert_eq!(app.pending_open, None);
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn room_list_settings_opens_room_settings() {
    let mut app = App::new(None);
    let room = RoomId::from("!room:example.org");
    let _ = app.update(Message::RoomList(screens::room_list::Message::MenuAction(
        room.clone(),
        screens::room_list::RoomAction::Settings,
    )));
    assert_eq!(app.overlay, Some(Overlay::RoomSettings));
    assert_eq!(app.room_settings.room(), Some(&room));
}

#[test]
fn room_settings_do_not_replace_another_dialog() {
    let mut app = App::new(None);
    app.overlay = Some(Overlay::UserSettings);
    let _ = app.update(Message::Spaces(screens::spaces::Message::Settings(
        RoomId::from("!space:example.org"),
    )));
    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert_eq!(app.room_settings.room(), None);
}

#[test]
fn verify_banner_opens_verification() {
    let mut app = App::new(None);
    feed_crypto(
        &mut app,
        crypto(DeviceVerification::Unverified, RecoveryStatus::Enabled),
    );
    let _ = app.update(Message::Shell(ShellMessage::BannerAction(
        Banner::VerifySession,
    )));
    assert_eq!(app.overlay, Some(Overlay::Verification));
}

#[test]
fn close_overlay_clears_the_overlay() {
    let mut app = App::new(None);
    let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
}

#[test]
fn recovery_banners_open_verification() {
    let mut app = App::new(None);
    feed_crypto(
        &mut app,
        crypto(DeviceVerification::Verified, RecoveryStatus::Disabled),
    );
    let _ = app.update(Message::Shell(ShellMessage::BannerAction(
        Banner::SetUpRecovery,
    )));
    assert_eq!(app.overlay, Some(Overlay::Verification));

    let _ = app.update(Message::CloseOverlay);
    feed_crypto(
        &mut app,
        crypto(DeviceVerification::Verified, RecoveryStatus::Incomplete),
    );
    let _ = app.update(Message::Shell(ShellMessage::BannerAction(
        Banner::EnterRecoveryKey,
    )));
    assert_eq!(app.overlay, Some(Overlay::Verification));
}

pub(super) fn account() -> Account {
    Account {
        user_id: UserId::from("@alice:example.org"),
        device_id: DeviceId::from("LATTICE"),
        homeserver_url: "https://matrix.example.org".to_owned(),
    }
}

/// The request the app sent to restore the session at startup.
pub(super) fn restore_request(endpoint: &mut lattice_core::api::CoreEndpoint) -> RequestId {
    sent(endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Session(SessionCmd::RestoreSession { request }) => Some(request),
            _ => None,
        })
        .expect("startup asks the core to restore the session")
}

#[test]
fn core_event_logged_in_enters_shell() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);

    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    assert_eq!(app.screen, Screen::Shell);
}

#[test]
fn soft_logout_event_shows_auth() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    assert_eq!(app.screen, Screen::Shell);

    let _ = app.update(core_event(Event::Session(SessionEvt::SoftLogout {
        request: None,
        account: account(),
        oidc: false,
    })));
    assert_eq!(app.screen, Screen::Auth);
    assert_eq!(app.overlay, None);
}

/// Opens `hidden` from outside the room list (a pinned room or a quick switcher choice) and
/// answers the live summary request the core receives.
fn answer_hidden_room(
    app: &mut App,
    endpoint: &mut lattice_core::api::CoreEndpoint,
    hidden: &RoomId,
    name: &str,
) {
    let request = sent(endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Rooms(RoomsCmd::GetRoomSummary { request, room }) if &room == hidden => {
                Some(request)
            }
            _ => None,
        })
        .expect("opening a room hidden by the list asks the core for its summary");
    let mut summary = room_summary(hidden.as_str(), Membership::Joined);
    summary.name = name.to_owned();
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomSummary {
        request,
        room: hidden.clone(),
        summary: Some(summary),
    })));
}

#[test]
fn quick_switcher_shared_open_of_pinned_room_hidden_by_the_list() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);
    let pinned = RoomId::from("!pinned:lattice.test");

    let _ = app.update(Message::Extras(screens::extras::Message::OpenPinnedRoom(
        pinned.clone(),
    )));

    assert!(app.room.current().is_none());
    answer_hidden_room(&mut app, &mut endpoint, &pinned, "Pinned");
    assert_eq!(app.room.current(), Some(&pinned));
}

#[test]
fn quick_switcher_dm_hidden_by_the_list_opens_and_is_remembered() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = app.update(Message::OpenQuickSwitcher);
    let _ = sent(&mut endpoint);
    let dm = RoomId::from("!dm-gael:lattice.test");

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::QuickSwitcher(
        screens::dialogs::quick_switcher::Message::Activate(
            screens::dialogs::quick_switcher::Choice::Room(dm.clone()),
        ),
    )));

    assert!(
        app.room.current().is_none(),
        "the list does not hold the DM"
    );
    answer_hidden_room(&mut app, &mut endpoint, &dm, "Gaël");
    assert_eq!(app.room.current(), Some(&dm));
    assert!(app.recent_searches.iter().any(|room| room.id == dm));
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Settings(SettingsCmd::Set { key, level: SettingLevel::Device, .. })
            if key == RECENT_SEARCHES_KEY
    )));
}

#[test]
fn quick_switcher_search_for_opens_the_directory_and_start_chat_screens() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);
    let _ = app.quick_switcher_outcome(SwitcherOutcome::SearchDirectory("gael".to_owned()));
    let _ = app.flush();
    assert_eq!(app.overlay, Some(Overlay::ExploreRooms));
    assert!(app.dialogs.explore_rooms.is_open());
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Rooms(RoomsCmd::SearchDirectory { term, .. }) if term == "gael"
    )));

    let (mut app, _endpoint) = shell_with_core();
    let _ = app.quick_switcher_outcome(SwitcherOutcome::SearchPeople("gael".to_owned()));
    assert_eq!(app.overlay, Some(Overlay::StartDm));
    assert!(app.dialogs.start_dm.is_open());
}

#[test]
fn quick_switcher_public_spaces_opens_the_directory_filtered_to_spaces() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);
    let _ = app.quick_switcher_outcome(SwitcherOutcome::SearchSpaces("gael".to_owned()));
    let _ = app.flush();
    assert_eq!(app.overlay, Some(Overlay::ExploreRooms));
    assert!(app.dialogs.explore_rooms.is_open());
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Rooms(RoomsCmd::SearchDirectory { term, room_type, .. })
            if term == "gael" && room_type.as_deref() == Some("m.space")
    )));
}

#[test]
fn quick_switcher_clearing_recent_searches_persists_empty() {
    let (mut app, mut endpoint) = shell_with_core();
    app.recent_searches
        .push(room_summary("!design:lattice.test", Membership::Joined));
    app.recent_searches_loaded = true;
    let _ = app.update(Message::OpenQuickSwitcher);
    let _ = sent(&mut endpoint);

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::QuickSwitcher(
        screens::dialogs::quick_switcher::Message::ClearRecentSearches,
    )));

    assert!(app.recent_searches.is_empty());
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Settings(SettingsCmd::Set { key, value, level: SettingLevel::Device, .. })
            if key == RECENT_SEARCHES_KEY && value == &serde_json::json!([])
    )));
}

#[test]
fn breadcrumbs_are_read_after_login_and_resolved_when_rooms_load() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let read = sent(&mut endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::GetBreadcrumbs { request }) => Some(request),
            _ => None,
        })
        .expect("the breadcrumbs are read after login");

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Breadcrumbs {
        request: read,
        rooms: vec![
            RoomId::from("!team:lattice.test"),
            RoomId::from("!design:lattice.test"),
        ],
    })));
    assert!(
        app.recently_viewed.is_empty(),
        "the room list has not loaded yet"
    );

    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary("!design:lattice.test", Membership::Joined),
        room_summary("!team:lattice.test", Membership::Joined),
    ])));

    let ids: Vec<&str> = app
        .recently_viewed
        .iter()
        .map(|room| room.id.as_str())
        .collect();
    assert_eq!(ids, vec!["!team:lattice.test", "!design:lattice.test"]);
}

#[test]
fn opening_a_room_records_it_as_recently_viewed() {
    let (mut app, mut endpoint) = shell_with_core();
    let _ = sent(&mut endpoint);

    let _ = app.open_room(&RoomId::from("!design:lattice.test"));
    let _ = app.flush();

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Settings(SettingsCmd::RecordRecentlyViewed { room })
            if room.as_str() == "!design:lattice.test"
    )));
}
