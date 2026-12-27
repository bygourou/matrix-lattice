use core_api::crypto::BackupStatus;
use core_api::rooms::SyncStatus;

use super::*;
use crate::widgets::menu::Item;
use crate::widgets::toast;

fn crypto(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup: BackupStatus::Enabled,
        recovery,
    }
}

fn event_crypto(status: CryptoStatus) -> Event {
    Event::Crypto(CryptoEvt::Status(status))
}

const DEVICE: &str = "DEVICE1";

/// The event of a session restored as `DEVICE`.
fn restored() -> Event {
    Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account: core_api::session::Account {
            user_id: core_api::UserId::from("@me:example.org"),
            device_id: core_api::DeviceId::from(DEVICE),
            homeserver_url: "https://example.org".to_owned(),
        },
    })
}

/// The saved snooze of `DEVICE`, as the core answers the read (`None`: nothing saved).
fn snooze_value(until: Option<u64>) -> Event {
    Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}"),
        level: SettingLevel::Account,
        value: until.map(|until| serde_json::json!(until)),
    })
}

/// A shell of a restored session whose saved snooze was read as `until`.
fn restored_state(until: Option<u64>) -> State {
    let mut state = State::default();
    state.on_event(&restored());
    state.on_event(&snooze_value(until));
    state
}

#[test]
fn default_widths_are_the_first_use_widths() {
    let state = State::default();
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
    assert_eq!(state.right_panel_width, RIGHT_PANEL_DEFAULT);
    assert!(!state.right_panel_open());
}

#[test]
fn init_asks_for_saved_widths_and_watches_crypto() {
    let mut state = State::default();
    state.init();
    let sent = state.take_outbox();
    assert_eq!(sent.len(), 6, "{sent:?}");
    assert!(matches!(
        &sent[0],
        Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
            if key == ROOM_LIST_KEY
    ));
    assert!(matches!(
        &sent[1],
        Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
            if key == RIGHT_PANEL_KEY
    ));
    assert!(matches!(
        &sent[2],
        Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Device, .. })
            if key == RIGHT_PANEL_OPEN_KEY
    ));
    assert!(matches!(sent[3], Command::Crypto(CryptoCmd::WatchStatus)));
    assert!(matches!(
        sent[4],
        Command::Crypto(CryptoCmd::WatchVerification)
    ));
    assert!(matches!(
        sent[5],
        Command::Crypto(CryptoCmd::WatchBackupProgress)
    ));
}

#[test]
fn saved_right_panel_state_is_applied() {
    let mut state = State::default();
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: RIGHT_PANEL_OPEN_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    }));
    assert!(state.right_panel_open());

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: RIGHT_PANEL_OPEN_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(false)),
    }));
    assert!(!state.right_panel_open());
}

#[test]
fn saved_width_is_applied_within_limits() {
    let mut state = State::default();
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: ROOM_LIST_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(9999.0)),
    }));
    assert_eq!(state.room_list_width, ROOM_LIST_MAX);
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: RIGHT_PANEL_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(10.0)),
    }));
    assert_eq!(state.right_panel_width, RIGHT_PANEL_MIN);
}

#[test]
fn absent_saved_width_keeps_the_default() {
    let mut state = State::default();
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: ROOM_LIST_KEY.to_owned(),
        level: SettingLevel::Device,
        value: None,
    }));
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
}

#[test]
fn room_list_drag_follows_the_cursor() {
    let mut state = State::default();
    let _ = state.update(Message::DragStart(Splitter::RoomList));
    let _ = state.update(Message::CursorMoved(300.0));
    assert_eq!(
        state.room_list_width, ROOM_LIST_DEFAULT,
        "the first move only sets the origin"
    );
    let _ = state.update(Message::CursorMoved(330.0));
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT + 30.0);
}

#[test]
fn right_panel_drag_grows_when_moving_left() {
    let mut state = State::default();
    let _ = state.update(Message::DragStart(Splitter::RightPanel));
    let _ = state.update(Message::CursorMoved(500.0));
    let _ = state.update(Message::CursorMoved(450.0));
    assert_eq!(state.right_panel_width, RIGHT_PANEL_DEFAULT + 50.0);
}

#[test]
fn drag_stops_at_the_limits() {
    let mut state = State::default();
    let _ = state.update(Message::DragStart(Splitter::RoomList));
    let _ = state.update(Message::CursorMoved(0.0));
    let _ = state.update(Message::CursorMoved(10_000.0));
    assert_eq!(state.room_list_width, ROOM_LIST_MAX);
    let _ = state.update(Message::CursorMoved(0.0));
    assert_eq!(state.room_list_width, ROOM_LIST_MIN);
}

#[test]
fn drag_end_saves_the_dragged_width_on_this_device() {
    let mut state = State::default();
    let _ = state.update(Message::DragStart(Splitter::RoomList));
    let _ = state.update(Message::CursorMoved(0.0));
    let _ = state.update(Message::CursorMoved(40.0));
    let _ = state.update(Message::DragEnd);
    match state.take_outbox().as_slice() {
        [
            Command::Settings(SettingsCmd::Set {
                key, level, value, ..
            }),
        ] => {
            assert_eq!(key, ROOM_LIST_KEY);
            assert_eq!(*level, SettingLevel::Device);
            assert_eq!(value.as_f64(), Some(f64::from(ROOM_LIST_DEFAULT + 40.0)));
        }
        other => panic!("expected one save, got {other:?}"),
    }
}

#[test]
fn drag_end_without_drag_saves_nothing() {
    let mut state = State::default();
    let _ = state.update(Message::DragEnd);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn cursor_moves_without_drag_change_nothing() {
    let mut state = State::default();
    let _ = state.update(Message::CursorMoved(100.0));
    let _ = state.update(Message::CursorMoved(200.0));
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
}

#[test]
fn toggle_opens_and_closes_the_right_panel() {
    let mut state = State::default();
    let _ = state.update(Message::ToggleRightPanel);
    assert!(state.right_panel_open());
    let _ = state.update(Message::ToggleRightPanel);
    assert!(!state.right_panel_open());
}

#[test]
fn toggle_right_panel_queues_set() {
    let mut state = State::default();
    let _ = state.update(Message::ToggleRightPanel);
    let sent = state.take_outbox();
    assert!(
        matches!(
            sent.as_slice(),
            [Command::Settings(SettingsCmd::Set { key, level: SettingLevel::Device, value, .. })]
                if key == RIGHT_PANEL_OPEN_KEY && *value == serde_json::json!(true)
        ),
        "{sent:?}"
    );

    let _ = state.update(Message::ToggleRightPanel);
    let sent = state.take_outbox();
    assert!(
        matches!(
            sent.as_slice(),
            [Command::Settings(SettingsCmd::Set { key, value, .. })]
                if key == RIGHT_PANEL_OPEN_KEY && *value == serde_json::json!(false)
        ),
        "{sent:?}"
    );
}

#[test]
fn settings_button_asks_for_user_settings() {
    let mut state = State::default();
    let _ = state.update(Message::OpenSettings);
    assert_eq!(state.take_intents(), vec![Intent::OpenUserSettings]);
    assert!(state.take_intents().is_empty());
}

#[test]
fn offline_sync_shows_the_offline_banner() {
    let mut state = State::default();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));
    assert_eq!(state.banners(), vec![Banner::Offline]);
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)));
    assert!(state.banners().is_empty());
}

#[test]
fn stalled_sync_shows_the_offline_banner_until_it_runs_again() {
    let mut state = State::default();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Stalled)));
    assert_eq!(state.banners(), vec![Banner::Offline]);
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Running)));
    assert!(state.banners().is_empty());
}

#[test]
fn connecting_sync_shows_no_offline_banner() {
    let mut state = State::default();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Connecting)));
    assert!(state.banners().is_empty());
}

#[test]
fn unknown_crypto_shows_no_banner() {
    let mut state = State::default();
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Unknown,
        RecoveryStatus::Unknown,
    )));
    assert!(state.banners().is_empty());
}

#[test]
fn banners_none_when_crypto_unknown() {
    let mut state = State::default();
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Unknown,
        RecoveryStatus::Disabled,
    )));
    assert!(state.banners().is_empty());
}

#[test]
fn banners_verify_before_recovery() {
    let mut state = restored_state(None);
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Unverified,
        RecoveryStatus::Disabled,
    )));
    assert_eq!(state.banners(), vec![Banner::VerifySession]);
}

fn unverified() -> Event {
    event_crypto(crypto(
        DeviceVerification::Unverified,
        RecoveryStatus::Disabled,
    ))
}

#[test]
fn banner_later_snoozes_it_and_saves_that_for_this_device() {
    let mut state = restored_state(None);
    state.on_event(&unverified());
    let now = now_ms();
    assert_eq!(state.banners_at(now), vec![Banner::VerifySession]);
    state.take_outbox();

    let _ = state.update(Message::DismissBanner(Banner::VerifySession));

    assert!(state.banners_at(now).is_empty());
    // A new status keeps it hidden, and it comes back when the snooze has run out.
    state.on_event(&unverified());
    assert!(state.banners_at(now).is_empty());
    assert_eq!(
        state.banners_at(now + VERIFY_SNOOZE_MS + 1_000),
        vec![Banner::VerifySession]
    );
    let sent = state.take_outbox();
    let [
        Command::Settings(SettingsCmd::Set {
            key, level, value, ..
        }),
    ] = sent.as_slice()
    else {
        panic!("one account setting is saved: {sent:?}");
    };
    assert_eq!(key, &format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}"));
    assert_eq!(*level, SettingLevel::Account);
    assert!(value.as_u64().is_some_and(|until| until > now));
}

#[test]
fn banner_later_survives_a_restart() {
    let mut first = restored_state(None);
    first.on_event(&unverified());
    let _ = first.update(Message::DismissBanner(Banner::VerifySession));
    let Some(Command::Settings(SettingsCmd::Set { value, .. })) = first.take_outbox().pop() else {
        panic!("the snooze is saved");
    };

    // The next run: a new shell reads the saved value.
    let mut second = State::default();
    second.on_event(&restored());
    second.on_event(&unverified());
    second.on_event(&snooze_value(value.as_u64()));
    assert!(second.banners().is_empty());
}

#[test]
fn restored_session_asks_for_its_saved_snooze() {
    let mut state = State::default();
    state.on_event(&restored());
    let sent = state.take_outbox();
    assert!(matches!(
        sent.as_slice(),
        [Command::Settings(SettingsCmd::Get { key, level: SettingLevel::Account, .. })]
            if key == &format!("{VERIFY_SNOOZE_PREFIX}{DEVICE}")
    ));
}

#[test]
fn verify_banner_waits_for_the_saved_snooze() {
    let mut state = State::default();
    state.on_event(&restored());
    state.on_event(&unverified());
    // The saved value is not read yet: not decided, so no banner.
    assert!(state.banners().is_empty());
    state.on_event(&snooze_value(None));
    assert_eq!(state.banners(), vec![Banner::VerifySession]);
}

#[test]
fn verify_banner_shows_when_the_saved_snooze_cannot_be_read() {
    let mut state = State::default();
    state.on_event(&restored());
    let request = match state.take_outbox().pop() {
        Some(Command::Settings(SettingsCmd::Get { request, .. })) => request,
        other => panic!("a read was expected: {other:?}"),
    };
    state.on_event(&unverified());
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: core_api::ErrorKind::Other(String::new()),
    });
    assert_eq!(state.banners(), vec![Banner::VerifySession]);
}

#[test]
fn snooze_of_another_device_does_not_hide_this_one() {
    let mut state = State::default();
    state.on_event(&restored());
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: format!("{VERIFY_SNOOZE_PREFIX}OTHER"),
        level: SettingLevel::Account,
        value: Some(serde_json::json!(u64::MAX)),
    }));
    state.on_event(&unverified());
    assert!(
        state.banners().is_empty(),
        "this device's value is not read yet"
    );
    state.on_event(&snooze_value(None));
    assert_eq!(state.banners(), vec![Banner::VerifySession]);
}

#[test]
fn verify_banner_goes_when_the_device_gets_verified() {
    let mut state = restored_state(None);
    state.on_event(&unverified());
    assert_eq!(state.banners(), vec![Banner::VerifySession]);
    // Verified from another device: the core sends the new status, the banner goes at once.
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Enabled,
    )));
    assert!(state.banners().is_empty());
}

#[test]
fn verified_device_never_shows_the_verify_banner() {
    let mut state = restored_state(None);
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Enabled,
    )));
    assert!(state.banners().is_empty());
}

#[test]
fn verify_banner_needs_cross_signing_set_up() {
    let mut state = restored_state(None);
    for cross_signing in [CrossSigningStatus::Unknown, CrossSigningStatus::NotSetUp] {
        state.on_event(&event_crypto(CryptoStatus {
            cross_signing,
            ..crypto(DeviceVerification::Unverified, RecoveryStatus::Unknown)
        }));
        assert!(
            !state.banners().contains(&Banner::VerifySession),
            "cross-signing {cross_signing:?}"
        );
    }
}

#[test]
fn banner_later_of_recovery_hides_it_until_the_session_resets() {
    let mut state = State::default();
    let disabled = event_crypto(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Disabled,
    ));
    state.on_event(&disabled);
    let _ = state.update(Message::DismissBanner(Banner::SetUpRecovery));
    assert!(state.banners().is_empty());
    state.reset_session();
    state.on_event(&disabled);
    assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);
}

#[test]
fn banners_set_up_recovery_when_disabled_or_not_set_up() {
    let mut state = State::default();
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Disabled,
    )));
    assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);

    let not_set_up = CryptoStatus {
        cross_signing: CrossSigningStatus::NotSetUp,
        ..crypto(DeviceVerification::Verified, RecoveryStatus::Enabled)
    };
    state.on_event(&event_crypto(not_set_up));
    assert_eq!(state.banners(), vec![Banner::SetUpRecovery]);
}

#[test]
fn banners_enter_key_when_incomplete() {
    let mut state = State::default();
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Incomplete,
    )));
    assert_eq!(state.banners(), vec![Banner::EnterRecoveryKey]);
}

#[test]
fn banners_offline_when_sync_offline_or_error() {
    let mut state = State::default();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Error {
        message: "boom".to_owned(),
        retry_in_ms: Some(5_000),
    })));
    assert_eq!(state.banners(), vec![Banner::Offline]);
}

#[test]
fn banners_none_when_sync_idle() {
    let mut state = State::default();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Idle)));
    assert!(state.banners().is_empty());
}

#[test]
fn value_event_wrong_type_keeps_width() {
    let mut state = State::default();
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: ROOM_LIST_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!("wide")),
    }));
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: ROOM_LIST_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!("wide")),
    }));
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT);
}

#[test]
fn reset_session_clears_session_state_and_keeps_widths() {
    let mut state = State::default();
    state.init();
    let _ = state.update(Message::DragStart(Splitter::RoomList));
    let _ = state.update(Message::CursorMoved(0.0));
    let _ = state.update(Message::CursorMoved(50.0));
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Offline)));
    state.on_event(&event_crypto(crypto(
        DeviceVerification::Unverified,
        RecoveryStatus::Disabled,
    )));
    state.push_toast(Toast::<Message>::new(9, toast::Kind::Info, "hello"));
    let _ = state.update(Message::OpenSettings);

    state.reset_session();

    assert!(state.banners().is_empty());
    assert!(state.drag.is_none());
    assert!(state.toasts.is_empty());
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
    assert_eq!(state.room_list_width, ROOM_LIST_DEFAULT + 50.0);
}

#[test]
fn banner_buttons_ask_for_their_dialog() {
    let mut state = State::default();
    let _ = state.update(Message::BannerAction(Banner::VerifySession));
    let _ = state.update(Message::BannerAction(Banner::SetUpRecovery));
    let _ = state.update(Message::BannerAction(Banner::EnterRecoveryKey));
    let _ = state.update(Message::BannerAction(Banner::Offline));
    assert_eq!(
        state.take_intents(),
        vec![
            Intent::OpenVerification,
            Intent::OpenRecoverySetup,
            Intent::OpenRecoveryEnter,
        ]
    );
}

#[test]
fn dismiss_removes_the_toast() {
    let mut state = State::default();
    state.push_toast(Toast::<Message>::new(7, toast::Kind::Info, "hello"));
    assert_eq!(state.toasts.len(), 1);
    let _ = state.update(Message::DismissToast(7));
    assert!(state.toasts.is_empty());
}

/// The shell messages of the enabled entries of a user menu.
fn chosen(items: &[MenuItem]) -> Vec<Message> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Action {
                on_select: Some(message),
                ..
            } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

/// The room pane's width in a window `window` wide, with the widths of `fit`.
fn room_width(window: f32, fit: Fit) -> f32 {
    let right = fit.right_panel.map_or(0.0, |w| w + view::SPLITTER_WIDTH);
    window - view::SPACE_BAR_WIDTH - view::SPLITTER_WIDTH - fit.room_list - right
}

#[test]
fn wide_window_keeps_the_chosen_widths() {
    let f = fit(1600.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
    assert_eq!(
        f,
        Fit {
            room_list: ROOM_LIST_DEFAULT,
            right_panel: Some(RIGHT_PANEL_DEFAULT),
        }
    );
    let f = fit(f32::INFINITY, ROOM_LIST_MAX, RIGHT_PANEL_MAX, true);
    assert_eq!(f.room_list, ROOM_LIST_MAX);
    assert_eq!(f.right_panel, Some(RIGHT_PANEL_MAX));
}

#[test]
fn narrow_window_drops_the_right_panel_and_keeps_the_room_minimum() {
    // 700 px: the room list alone leaves the room its minimum.
    let f = fit(700.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
    assert_eq!(f.right_panel, None);
    assert_eq!(room_width(700.0, f), ROOM_PANE_MIN);
    let f = fit(700.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, false);
    assert_eq!(room_width(700.0, f), ROOM_PANE_MIN);
}

#[test]
fn medium_window_shrinks_the_side_panes_before_the_room() {
    let f = fit(1000.0, ROOM_LIST_DEFAULT, RIGHT_PANEL_DEFAULT, true);
    assert_eq!(f.room_list, 300.0);
    assert_eq!(f.right_panel, Some(RIGHT_PANEL_MIN));
    assert_eq!(room_width(1000.0, f), ROOM_PANE_MIN);
}

#[test]
fn right_panel_is_shown_only_where_it_fits() {
    let mut state = State::default();
    state.set_window_width(1600.0);
    assert!(!state.right_panel_shown());
    let _ = state.update(Message::ToggleRightPanel);
    assert!(state.right_panel_shown());
    state.set_window_width(700.0);
    assert!(!state.right_panel_shown());
    assert!(state.right_panel_open());
    state.set_window_width(1600.0);
    assert!(state.right_panel_shown());
}

#[test]
fn user_menu_toggles() {
    let mut state = State::default();
    let _ = state.update(Message::UserMenu(true));
    assert!(state.user_menu_open);
    let _ = state.update(Message::UserMenu(false));
    assert!(!state.user_menu_open);
}

#[test]
fn all_settings_item_opens_user_settings() {
    let items = view::user_menu_items(
        "@me:example.org",
        Some("Me"),
        &AccountsMenu::default(),
        Vec::new(),
    );
    let message = chosen(&items)
        .into_iter()
        .find(|m| matches!(m, Message::OpenSettings))
        .expect("the All settings item");
    let mut state = State::default();
    let _ = state.update(message);
    assert_eq!(state.take_intents(), vec![Intent::OpenUserSettings]);
}

#[test]
fn user_menu_feedback_opens_dialog() {
    let items = view::user_menu_items(
        "@me:example.org",
        None,
        &AccountsMenu::default(),
        Vec::new(),
    );
    let message = chosen(&items)
        .into_iter()
        .find(|m| matches!(m, Message::OpenFeedback))
        .expect("the Feedback item of the user menu");
    let mut state = State::default();
    let _ = state.update(message);
    assert_eq!(state.take_intents(), vec![Intent::OpenFeedback]);
}

#[test]
fn notifications_item_opens_that_section() {
    let items = view::user_menu_items(
        "@me:example.org",
        None,
        &AccountsMenu::default(),
        Vec::new(),
    );
    let sections = [SettingsSection::Notifications, SettingsSection::Security];
    for section in sections {
        let message = chosen(&items)
            .into_iter()
            .find(|m| matches!(m, Message::OpenSettingsAt(s) if *s == section))
            .expect("a settings item of the user menu");
        let mut state = State::default();
        let _ = state.update(message);
        assert_eq!(
            state.take_intents(),
            vec![Intent::OpenUserSettingsAt(section)]
        );
    }
}

#[test]
fn user_menu_sign_out_opens_dialog() {
    let items = view::user_menu_items(
        "@me:example.org",
        None,
        &AccountsMenu::default(),
        Vec::new(),
    );
    let message = chosen(&items)
        .into_iter()
        .find(|m| matches!(m, Message::OpenSignOut))
        .expect("the Sign out item of the user menu");
    let mut state = State::default();
    let _ = state.update(message);
    assert_eq!(state.take_intents(), vec![Intent::OpenSignOut]);
}

#[test]
fn sign_out_is_the_last_item_after_a_separator() {
    let items = view::user_menu_items(
        "@me:example.org",
        None,
        &AccountsMenu::default(),
        Vec::new(),
    );
    let n = items.len();
    assert!(matches!(items[n - 2], Item::Separator));
    assert!(matches!(
        &items[n - 1],
        Item::Action {
            on_select: Some(_),
            destructive: true,
            ..
        }
    ));
}

#[test]
fn extension_items_precede_the_sign_out_separator() {
    let extra = Item::Action {
        label: "Extra".to_owned(),
        icon: None,
        on_select: None,
        destructive: false,
    };
    let items = view::user_menu_items(
        "@me:example.org",
        None,
        &AccountsMenu::default(),
        vec![extra],
    );
    let n = items.len();
    assert!(matches!(
        &items[n - 3],
        Item::Action { label, .. } if label == "Extra"
    ));
    assert!(matches!(items[n - 2], Item::Separator));
    assert!(matches!(
        items[n - 1],
        Item::Action {
            destructive: true,
            ..
        }
    ));
}

/// The bounds of the room pane, with `tabs` above it.
fn room_pane(tabs: Option<Element<'static, Message>>) -> iced::Rectangle {
    use iced::widget::{Space, container, text};
    use iced::{Length, Size};
    let state = State::default();
    let empty = || Element::from(Space::new());
    // The end of the pane: its place gives the size of the pane.
    let room = container(text("room"))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_right(Length::Fill)
        .align_bottom(Length::Fill);
    let panes = Panes {
        user_menu: empty(),
        space_bar_slots: Vec::new(),
        room_list: empty(),
        tabs,
        room: room.into(),
        right_panel: None,
    };
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        Size::new(1200.0, 800.0),
        state.view(panes),
    );
    sim.find("room").expect("the room is drawn").bounds()
}

#[test]
fn the_room_fills_its_pane_with_and_without_tabs() {
    use crate::screens::tab_strip::{self, Tab};
    let off = room_pane(None);
    assert!(
        off.x + off.width > 1199.0 && off.y + off.height > 799.0,
        "{off:?}"
    );
    let empty = tab_strip::view(Vec::new(), None);
    assert_eq!(room_pane(Some(empty.map(|_| unreachable!()))), off);
    let room: &'static core_api::RoomId =
        Box::leak(Box::new(core_api::RoomId::from("!a:example.org")));
    let tab = Tab {
        room,
        name: Some("Alpha"),
        avatar: None,
        unread: 0,
        highlights: 0,
        marked_unread: false,
    };
    let one = tab_strip::view(vec![tab], Some(0));
    assert_eq!(
        room_pane(Some(one.map(|_| unreachable!()))),
        off,
        "the strip takes its height from the top"
    );
}

#[test]
fn the_offline_bar_leaves_the_panes_where_they_are_in_the_widget_tree() {
    let slots = |state: &State| {
        let empty = || iced::widget::space().into();
        let shell: iced::Element<'_, Message> = state.view(Panes {
            user_menu: empty(),
            space_bar_slots: Vec::new(),
            room_list: empty(),
            tabs: None,
            room: empty(),
            right_panel: None,
        });
        shell.as_widget().children().len()
    };
    let mut state = State::default();
    let online = slots(&state);
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(SyncStatus::Error {
        message: "boom".to_owned(),
        retry_in_ms: None,
    })));
    assert_eq!(state.banners(), vec![Banner::Offline]);
    assert_eq!(slots(&state), online);
}
