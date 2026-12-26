use super::*;

#[test]
fn keys_export_intent_opens_save_dialog() {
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

    let _ = app.user_settings_intent(screens::user_settings::Intent::SaveKeysFile);

    assert_eq!(
        asked.lock().unwrap().as_slice(),
        [(
            t!("w11-encryption-export-save-title"),
            "element-keys.txt".to_owned()
        )]
    );
}

#[test]
fn keys_import_intent_opens_pick_dialog() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = asked.clone();
    let host = Host {
        pick_files: Arc::new(move |title| {
            sink.lock().unwrap().push(title);
            let none: crate::host::DialogFuture<Vec<PathBuf>> = Box::pin(async { Vec::new() });
            none
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);

    let _ = app.user_settings_intent(screens::user_settings::Intent::PickKeysFile);

    assert_eq!(
        asked.lock().unwrap().as_slice(),
        [t!("w11-encryption-import-pick-title")]
    );
}

#[test]
fn quick_switcher_shortcut_opens_overlay() {
    let mut app = App::new(None);
    let _ = app.update(Message::OpenQuickSwitcher);
    assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
}

#[test]
fn close_overlay_closes_quick_switcher() {
    let mut app = App::new(None);
    let _ = app.update(Message::OpenQuickSwitcher);
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.quick_switcher.is_open());
}

#[test]
fn header_search_opens_search() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!design:lattice.test".to_owned(),
        event: None,
    }));
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    assert!(app.search.is_open());
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!design:lattice.test")
    );
}

#[test]
fn ctrl_f_opens_only_with_pref() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::SearchShortcut);
    assert!(!app.search.is_open());

    app.display_prefs.ctrl_f_for_search = true;
    let _ = app.update(Message::SearchShortcut);
    assert!(app.search.is_open());

    app.search.close();
    app.overlay = Some(Overlay::UserSettings);
    let _ = app.update(Message::SearchShortcut);
    assert!(!app.search.is_open());
}

#[test]
fn room_switch_closes_search() {
    let mut app = App::with_host(None, Host::default());
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![
        room_summary("!first:lattice.test", Membership::Joined),
        room_summary("!second:lattice.test", Membership::Joined),
    ]));
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!first:lattice.test".to_owned(),
        event: None,
    }));
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    assert!(app.search.is_open());

    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: None,
        room: "!second:lattice.test".to_owned(),
        event: None,
    }));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!second:lattice.test")
    );
    assert!(!app.search.is_open());
}

#[test]
fn escape_closes_search() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    assert!(app.search.is_open());
    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.search.is_open());
}

/// The search reads its filters once the account turned them on, and Escape then closes their
/// suggestions before the search.
#[test]
fn escape_closes_the_filter_suggestions_then_the_search() {
    for on in [false, true] {
        let mut app = shell_with_room(Host::default(), "!design:lattice.test");
        let enabled = [FeatureId::SearchFilters];
        app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: enabled.into_iter().filter(|_| on).collect(),
        }));
        let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
        let _ = app.update(Message::Search(screens::search::Message::Input(
            "has:".to_owned(),
        )));
        let _ = app.update(Message::Escape { captured: true });
        assert_eq!(app.search.is_open(), on);
        let _ = app.update(Message::Escape { captured: false });
        assert!(!app.search.is_open());
    }
}

#[test]
fn escape_closes_create_space_form() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Spaces(screens::spaces::Message::OpenCreateSpace));
    assert!(app.spaces.create_open());
    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.spaces.create_open());
}

/// An arrow key press with `modifiers`, as the window reports it.
pub(super) fn arrow_press(
    key: keyboard::key::Named,
    modifiers: keyboard::Modifiers,
) -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key),
        modified_key: Key::Named(key),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn unread_shortcut_maps_alt_shift_arrows() {
    let both = keyboard::Modifiers::ALT | keyboard::Modifiers::SHIFT;
    let map = |event| {
        unread_shortcut(
            event,
            iced::event::Status::Ignored,
            iced::window::Id::unique(),
        )
    };

    assert!(matches!(
        map(arrow_press(keyboard::key::Named::ArrowDown, both)),
        Some(Message::UnreadRoom(true))
    ));
    assert!(matches!(
        map(arrow_press(keyboard::key::Named::ArrowUp, both)),
        Some(Message::UnreadRoom(false))
    ));
    // Without Shift, or without Alt, the arrows are left to the room list and the composer.
    assert!(
        map(arrow_press(
            keyboard::key::Named::ArrowDown,
            keyboard::Modifiers::ALT
        ))
        .is_none()
    );
    assert!(
        map(arrow_press(
            keyboard::key::Named::ArrowUp,
            keyboard::Modifiers::SHIFT
        ))
        .is_none()
    );
    assert!(map(arrow_press(keyboard::key::Named::Escape, both)).is_none());
    // Also from the focused composer, which captures the arrows.
    assert!(matches!(
        unread_shortcut(
            arrow_press(keyboard::key::Named::ArrowDown, both),
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        ),
        Some(Message::UnreadRoom(true))
    ));
}

#[test]
fn unread_room_message_opens_the_next_unread_room() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let mut unread = room_summary("!unread:lattice.test", Membership::Joined);
    unread.unread_count = 2;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![
        room_summary("!read:lattice.test", Membership::Joined),
        unread,
    ]));

    let _ = app.update(Message::UnreadRoom(true));
    assert_eq!(
        app.room.current().map(RoomId::as_str),
        Some("!unread:lattice.test")
    );
}

#[test]
fn unread_room_message_is_ignored_while_a_dialog_is_open() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    let mut unread = room_summary("!unread:lattice.test", Membership::Joined);
    unread.unread_count = 2;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![unread]));
    let _ = app.update(Message::OpenQuickSwitcher);
    assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));

    let _ = app.update(Message::UnreadRoom(true));
    assert!(app.room.current().is_none());
    assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
}

#[test]
fn notifications_bell_opens_the_page_and_shows_the_panel() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.room.update(screens::room::Message::OpenNotifications);
    let _ = app.flush();

    assert!(
        app.shell.right_panel_open(),
        "the notifications page takes the right panel's place"
    );
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Rooms(core_api::rooms::RoomsCmd::ListNotifications { .. })
    )));
}

#[test]
fn room_list_bell_opens_notifications_page() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    assert!(app.room.current().is_none());

    let _ = app.update(Message::RoomList(
        screens::room_list::Message::OpenNotifications,
    ));

    assert_eq!(
        app.right_panel.page(),
        &screens::right_panel::Page::Notifications
    );
    assert!(
        app.shell.right_panel_open(),
        "the panel opens with no room open"
    );
    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Rooms(core_api::rooms::RoomsCmd::ListNotifications { .. })
    )));

    // An open thread is closed: the page replaces it in the panel.
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.open_thread(EventId::from("$root:lattice.test"));
    assert!(app.thread.key().is_some());
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::OpenNotifications,
    ));
    assert!(app.thread.key().is_none(), "the thread closes");
    assert_eq!(
        app.right_panel.page(),
        &screens::right_panel::Page::Notifications
    );
    assert!(app.shell.right_panel_open());

    // The bell pressed again closes the panel while the page is shown.
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::OpenNotifications,
    ));
    assert!(!app.shell.right_panel_open(), "the bell toggles the panel");
}

#[test]
fn search_index_settings_opens_the_security_section() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), Host::default());
    app.screen = Screen::Shell;
    app.display_prefs.ctrl_f_for_search = true;
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::SearchShortcut);
    assert!(app.search.is_open());

    let _ = app.update(Message::Search(screens::search::Message::OpenIndexSettings));

    assert!(!app.search.is_open(), "the search closes first");
    assert!(app.user_settings.is_open());
    assert!(
        sent(&mut endpoint).iter().any(|cmd| matches!(
            cmd,
            Command::Rooms(core_api::rooms::RoomsCmd::GetIgnoredUsers { .. })
        )),
        "the Security section loads its data"
    );
}

/// An Escape key press, as the window reports it.
pub(super) fn esc_press() -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(keyboard::key::Named::Escape),
        modified_key: Key::Named(keyboard::key::Named::Escape),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

/// A key press of the character `key` with `modifiers`.
pub(super) fn char_press(key: &str, modifiers: keyboard::Modifiers) -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character(key.into()),
        modified_key: Key::Character(key.into()),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn ctrl_q_quits() {
    let map = |event| {
        quit_shortcut(
            event,
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        )
    };
    assert!(matches!(
        map(char_press("q", keyboard::Modifiers::COMMAND)),
        Some(Message::Host(HostEvent::Quit))
    ));
    assert!(matches!(
        map(char_press("Q", keyboard::Modifiers::COMMAND)),
        Some(Message::Host(HostEvent::Quit))
    ));
    assert!(map(char_press("q", keyboard::Modifiers::empty())).is_none());
    assert!(map(char_press("w", keyboard::Modifiers::COMMAND)).is_none());
}

#[test]
fn esc_closes_open_dialog() {
    let mut app = App::new(None);
    let _ = app.update(Message::OpenQuickSwitcher);
    let message = escape_shortcut(
        esc_press(),
        iced::event::Status::Ignored,
        iced::window::Id::unique(),
    )
    .expect("Escape maps to a message");
    let _ = app.update(message);
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.quick_switcher.is_open());
}

#[test]
fn esc_without_dialog_does_nothing() {
    let mut app = App::new(None);
    let window = iced::window::Id::unique();
    let message = escape_shortcut(esc_press(), iced::event::Status::Ignored, window);
    assert!(
        matches!(message, Some(Message::Escape { captured: false })),
        "an uncaptured Escape is mapped with captured false"
    );
    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.quick_switcher.is_open());
}

#[test]
fn esc_captured_by_a_widget_is_passed_on_as_captured() {
    let mut app = App::new(None);
    let _ = app.update(Message::OpenQuickSwitcher);
    let message = escape_shortcut(
        esc_press(),
        iced::event::Status::Captured,
        iced::window::Id::unique(),
    );
    assert!(matches!(message, Some(Message::Escape { captured: true })));
    assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));
}

#[test]
fn captured_escape_closes_overlay() {
    let mut app = App::new(None);
    let _ = app.update(Message::OpenQuickSwitcher);
    let _ = app.update(Message::Escape { captured: true });
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.quick_switcher.is_open());
}

#[test]
fn captured_escape_closes_search() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    assert!(app.search.is_open());
    let _ = app.update(Message::Escape { captured: true });
    assert!(!app.search.is_open());
}

#[test]
fn captured_escape_closes_create_space_form() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Spaces(screens::spaces::Message::OpenCreateSpace));
    assert!(app.spaces.create_open());
    let _ = app.update(Message::Escape { captured: true });
    assert!(!app.spaces.create_open());
}

#[test]
fn escape_closes_one_level_only() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    let _ = app.update(Message::OpenQuickSwitcher);
    assert_eq!(app.overlay, Some(Overlay::QuickSwitcher));

    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, None);
    assert!(app.search.is_open(), "the search stays open");

    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.search.is_open());
}

#[test]
fn escape_with_search_open_keeps_the_composer_reply() {
    use core_api::timeline::TimelineItemKind;
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.flush();
    let _ = app.update(Message::Room(screens::room::Message::OpenSearch));
    assert!(app.search.is_open());
    let TimelineItemKind::Event(event) = message_item("$hello").kind else {
        panic!("an event expected");
    };
    let _ = app.composer.reply_to(&event);
    assert!(app.composer.is_replying());

    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.search.is_open());
    assert!(app.composer.is_replying(), "the reply stays");
}

#[test]
fn escape_cancels_the_composer_reply() {
    use core_api::timeline::TimelineItemKind;
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.flush();
    let TimelineItemKind::Event(event) = message_item("$hello").kind else {
        panic!("an event expected");
    };
    let _ = app.composer.reply_to(&event);
    assert!(app.composer.is_replying());

    let _ = app.update(Message::Escape { captured: true });
    assert!(app.composer.is_replying(), "a captured Escape is not ours");

    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.composer.is_replying());
}

#[test]
fn escape_cancels_the_thread_composer_reply_first() {
    use core_api::timeline::TimelineItemKind;
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    app.room
        .open(room_summary("!design:lattice.test", Membership::Joined));
    let _ = app.flush();
    let TimelineItemKind::Event(event) = message_item("$hello").kind else {
        panic!("an event expected");
    };
    let _ = app.composer.reply_to(&event);
    app.thread_composer.set_thread(
        Some(RoomId::from("!design:lattice.test")),
        Some(EventId::from("$root:lattice.test")),
    );
    let _ = app.thread_composer.reply_to(&event);
    assert!(app.thread_composer.is_replying(), "precondition");

    let _ = app.update(Message::Escape { captured: false });
    assert!(
        !app.thread_composer.is_replying(),
        "the thread reply goes first"
    );
    assert!(
        app.composer.is_replying(),
        "the room reply stays for one press"
    );

    let _ = app.update(Message::Escape { captured: false });
    assert!(!app.composer.is_replying());
}

#[test]
fn set_room_avatar_url_intent_sends_the_command() {
    use core_api::MxcUri;
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let room = RoomId::from("!room:lattice.test");
    let url = MxcUri::from("mxc://lattice.test/avatar");
    let intent = || screens::composer::Intent::SetRoomAvatarUrl {
        room: room.clone(),
        url: url.clone(),
    };
    let _ = app.composer_intent(intent());
    let _ = app.thread_composer_intent(intent());

    let commands = sent(&mut endpoint);
    let sent_urls = commands
        .iter()
        .filter(|cmd| {
            matches!(
                cmd,
                Command::Rooms(RoomsCmd::SetRoomAvatarUrl { room: sent_room, url: sent_url, .. })
                    if *sent_room == room && *sent_url == url
            )
        })
        .count();
    assert_eq!(sent_urls, 2, "{commands:?}");
}

#[test]
fn captured_escape_without_anything_open_does_nothing() {
    let mut app = App::new(None);
    let _ = app.update(Message::Escape { captured: true });
    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.quick_switcher.is_open());
    assert!(!app.search.is_open());
    assert!(!app.spaces.create_open());
}

#[test]
fn verification_banner_starts_verify_device_flow() {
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
fn members_diff_of_another_room_is_dropped() {
    let mut app = App::new(None);
    let member = Member {
        id: UserId::from("@bob:example.org"),
        display_name: None,
        avatar: None,
        power_level: 0,
        state: core_api::rooms::MemberState::Joined,
    };
    let _ = app.update(Message::MembersDiff(
        RoomId::from("!other:example.org"),
        ListDiff::Reset(vec![member]),
    ));
    assert!(app.right_panel.members().is_empty());
}

#[test]
fn mime_for_known_and_unknown_extensions() {
    assert_eq!(mime_for(Path::new("a/B.JPG")), "image/jpeg");
    assert_eq!(mime_for(Path::new("notes.pdf")), "application/pdf");
    assert_eq!(mime_for(Path::new("blob")), "application/octet-stream");
}

#[test]
fn room_toggle_intent_toggles_right_panel() {
    let mut app = App::new(None);
    assert!(!app.shell.right_panel_open());
    let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
    assert!(app.shell.right_panel_open());
    let _ = app.room_intent(screens::room::Intent::ToggleRightPanel);
    assert!(!app.shell.right_panel_open());
}

#[test]
fn ctrl_period_toggles_the_right_panel() {
    let mut app = App::new(None);
    let message = keymap_shortcut(
        char_press(".", keyboard::Modifiers::COMMAND),
        iced::event::Status::Ignored,
    );
    let _ = app.update(message.expect("Ctrl+. maps to a message"));
    assert!(app.shell.right_panel_open());
}

#[test]
fn ctrl_slash_opens_the_keyboard_settings() {
    let message = keymap_shortcut(
        char_press("/", keyboard::Modifiers::COMMAND),
        iced::event::Status::Ignored,
    );
    assert!(matches!(
        message,
        Some(Message::Shell(screens::shell::Message::OpenSettingsAt(
            screens::user_settings::Section::Keyboard
        )))
    ));
}

#[test]
fn ctrl_shift_u_asks_the_composer_for_files() {
    let message = keymap_shortcut(
        char_press(
            "u",
            keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT,
        ),
        iced::event::Status::Ignored,
    );
    assert!(matches!(
        message,
        Some(Message::Composer(screens::composer::Message::PickFiles))
    ));
}

#[test]
fn ctrl_end_jumps_to_the_latest_message_unless_a_widget_took_it() {
    let end = || arrow_press(keyboard::key::Named::End, keyboard::Modifiers::COMMAND);
    assert!(matches!(
        keymap_shortcut(end(), iced::event::Status::Ignored),
        Some(Message::Room(screens::room::Message::JumpToPresent))
    ));
    assert!(keymap_shortcut(end(), iced::event::Status::Captured).is_none());
}

#[test]
fn incoming_request_toast_is_dismissed_when_the_request_ends() {
    use core_api::crypto::VerificationPhase;

    for phase in [
        VerificationPhase::Done,
        VerificationPhase::Mismatched,
        VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    ] {
        let mut app = App::new(None);
        let _ = app.update(core_event(Event::Crypto(
            CryptoEvt::VerificationRequested {
                flow: incoming_flow(),
                we_started: false,
                self_verification: false,
                other_device: None,
            },
        )));
        assert_eq!(app.shell.toast_count(), 1, "{phase:?}");
        let _ = app.update(core_event(Event::Crypto(CryptoEvt::VerificationState {
            flow: incoming_flow(),
            phase: phase.clone(),
        })));
        assert_eq!(app.shell.toast_count(), 0, "{phase:?}");
    }
}

#[test]
fn accepting_or_declining_an_incoming_request_dismisses_its_toast() {
    for accept in [true, false] {
        let mut app = App::new(None);
        let _ = app.update(core_event(Event::Crypto(
            CryptoEvt::VerificationRequested {
                flow: incoming_flow(),
                we_started: false,
                self_verification: false,
                other_device: None,
            },
        )));
        assert_eq!(app.shell.toast_count(), 1);
        let message = if accept {
            screens::verification::Message::AcceptIncoming(incoming_flow())
        } else {
            screens::verification::Message::DeclineIncoming(incoming_flow())
        };
        let _ = app.update(Message::Verification(message));
        assert_eq!(app.shell.toast_count(), 0, "accept={accept}");
        if accept {
            assert_eq!(app.overlay, Some(Overlay::Verification));
        } else {
            assert_eq!(app.overlay, None);
        }
    }
}

#[test]
fn stale_verify_action_after_the_request_ended_does_nothing() {
    let mut app = App::new(None);
    let _ = app.update(core_event(Event::Crypto(
        CryptoEvt::VerificationRequested {
            flow: incoming_flow(),
            we_started: false,
            self_verification: false,
            other_device: None,
        },
    )));
    let id = app.next_toast_id.wrapping_sub(1);
    let _ = app.update(core_event(Event::Crypto(CryptoEvt::VerificationState {
        flow: incoming_flow(),
        phase: core_api::crypto::VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    })));
    assert_eq!(app.shell.toast_count(), 0);
    let _ = app.update(Message::ToastAction(
        id,
        Box::new(Message::Verification(
            screens::verification::Message::AcceptIncoming(incoming_flow()),
        )),
    ));
    assert_eq!(app.overlay, None);
    assert_eq!(app.shell.toast_count(), 0);
}

#[test]
fn incoming_request_intent_does_not_open_the_dialog() {
    let mut app = App::new(None);
    let _ = app.verification_intent(screens::verification::Intent::IncomingRequest {
        flow: incoming_flow(),
        from: "@bob:example.org".to_owned(),
    });
    assert_eq!(app.overlay, None);
}

/// The flow of the incoming request the tests raise.
pub(super) fn incoming_flow() -> core_api::crypto::VerificationFlow {
    core_api::crypto::VerificationFlow {
        user: core_api::UserId::from("@bob:example.org"),
        flow_id: "$incoming".to_owned(),
    }
}

#[test]
fn accepting_an_incoming_request_opens_its_flow() {
    let mut app = App::new(None);
    let _ = app.update(core_event(Event::Crypto(
        CryptoEvt::VerificationRequested {
            flow: incoming_flow(),
            we_started: false,
            self_verification: false,
            other_device: None,
        },
    )));
    assert_eq!(app.overlay, None, "the request only raises a toast");
    let _ = app.update(Message::Verification(
        screens::verification::Message::AcceptIncoming(incoming_flow()),
    ));
    assert_eq!(app.overlay, Some(Overlay::Verification));
}

#[test]
fn close_overlay_dismisses_the_verification_dialog() {
    let mut app = App::new(None);
    app.open_verification(screens::verification::Entry::VerifyDevice);
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, None);
}

#[test]
fn close_overlay_keeps_the_verification_dialog_while_the_key_is_shown() {
    let mut app = App::new(None);
    app.open_verification(screens::verification::Entry::SetUpRecovery);
    let _ = app.update(Message::CloseOverlay);
    assert_eq!(app.overlay, Some(Overlay::Verification));
}

#[tokio::test]
async fn early_events_are_not_lost() {
    let (handle, endpoint) = CoreHandle::channel();
    let app = App::new(Some(handle.clone()));
    // Sent after the app subscribed, before any stream exists.
    let request = RequestId::next();
    let _ = endpoint
        .events
        .send(Event::Session(SessionEvt::Pong { request }));

    let early = app
        .accounts
        .active_slot()
        .map(|slot| slot.early_events.clone())
        .unwrap_or_default();
    let mut stream = Box::pin(core_events(AccountKey::FIRST, handle, early));
    let next = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    assert!(matches!(next, Some(Message::Core(..))), "got {next:?}");
}

fn tab_press(modifiers: keyboard::Modifiers) -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(keyboard::key::Named::Tab),
        modified_key: keyboard::Key::Named(keyboard::key::Named::Tab),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn base_shortcuts_stop_while_an_overlay_owns_the_keys() {
    let mut app = App::new(None);
    assert!(app.base_shortcuts_active());
    app.overlay = Some(Overlay::UserSettings);
    assert!(!app.base_shortcuts_active());
    app.overlay = None;
    assert!(app.base_shortcuts_active());
}

#[test]
fn tab_moves_focus_unless_a_widget_captured_it() {
    let window = iced::window::Id::unique();
    assert!(matches!(
        focus_shortcut(
            tab_press(keyboard::Modifiers::empty()),
            iced::event::Status::Ignored,
            window
        ),
        Some(Message::FocusCycle { backward: false })
    ));
    assert!(matches!(
        focus_shortcut(
            tab_press(keyboard::Modifiers::SHIFT),
            iced::event::Status::Ignored,
            window
        ),
        Some(Message::FocusCycle { backward: true })
    ));
    assert!(
        focus_shortcut(
            tab_press(keyboard::Modifiers::empty()),
            iced::event::Status::Captured,
            window
        )
        .is_none()
    );
}
