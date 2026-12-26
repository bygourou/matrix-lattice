use super::*;

#[test]
fn enter_shell_starts_sync_and_asks_for_settings_and_crypto() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = app.enter_shell();

    assert_eq!(app.screen, Screen::Shell);
    let commands = sent(&mut endpoint);
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::StartSync)))
    );
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Crypto(CryptoCmd::WatchStatus)))
    );
    let gets = commands
        .iter()
        .filter(|cmd| matches!(cmd, Command::Settings(SettingsCmd::Get { .. })))
        .count();
    assert_eq!(
        gets, 10,
        "one get per saved shell layout setting, per composer emoji preference and per \
         appearance setting"
    );
}

#[test]
fn appearance_keys_are_read_at_construction() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let _app = App::with_host(Some(handle), Host::default());

    let keys: Vec<String> = sent(&mut endpoint)
        .into_iter()
        .filter_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::Get {
                key,
                level: SettingLevel::Device,
                ..
            }) => Some(key),
            _ => None,
        })
        .collect();
    for key in [
        THEME_KEY,
        HIGH_CONTRAST_KEY,
        FONT_SCALE_KEY,
        USE_SYSTEM_FONT_KEY,
        SYSTEM_FONT_KEY,
    ] {
        assert!(keys.iter().any(|sent| sent == key), "no read of {key}");
    }
}

#[test]
fn saved_indexing_setting_is_sent_after_login() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
        Command::Settings(SettingsCmd::Get {
            request,
            key,
            level: SettingLevel::Device,
        }) if key == EVENT_INDEXING => Some(request),
        _ => None,
    });
    let Some(read) = read else {
        panic!("the message search setting was not read after login");
    };

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Value {
        request: read,
        key: EVENT_INDEXING.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    })));

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Search(SearchCmd::SetIndexing { enabled: true })
    )));
}

#[test]
fn indexing_change_is_sent_to_the_core() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: EVENT_INDEXING.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(false)),
    })));

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Search(SearchCmd::SetIndexing { enabled: false })
    )));
}

#[test]
fn absent_indexing_setting_is_sent_as_on() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: EVENT_INDEXING.to_owned(),
        level: SettingLevel::Device,
        value: None,
    })));

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Search(SearchCmd::SetIndexing { enabled: true })
    )));
}

#[test]
fn failed_indexing_read_is_sent_as_on() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
        Command::Settings(SettingsCmd::Get { request, key, .. }) if key == EVENT_INDEXING => {
            Some(request)
        }
        _ => None,
    });
    let Some(read) = read else {
        panic!("the message search setting was not read after login");
    };

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Settings,
        request: Some(read),
        kind: core_api::ErrorKind::Network,
    }));

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Search(SearchCmd::SetIndexing { enabled: true })
    )));
    assert!(app.indexing_read.is_none());
}

#[test]
fn identical_indexing_value_is_not_sent_twice() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let change = |value: bool| {
        core_event(Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(serde_json::json!(value)),
        }))
    };

    let _ = app.update(change(true));
    let _ = app.update(change(true));
    let _ = app.update(change(false));

    let sets: Vec<bool> = sent(&mut endpoint)
        .into_iter()
        .filter_map(|cmd| match cmd {
            Command::Search(SearchCmd::SetIndexing { enabled }) => Some(enabled),
            _ => None,
        })
        .collect();
    assert_eq!(sets, vec![true, false]);
}

#[test]
fn indexing_is_sent_again_after_logout() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);
    let change = core_event(Event::Settings(SettingsEvt::Changed {
        key: EVENT_INDEXING.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    }));
    let _ = app.update(change.clone());
    let _ = sent(&mut endpoint);

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    let _ = app.update(change);

    assert!(sent(&mut endpoint).iter().any(|cmd| matches!(
        cmd,
        Command::Search(SearchCmd::SetIndexing { enabled: true })
    )));
}

#[test]
fn indexing_change_at_other_levels_is_ignored() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = sent(&mut endpoint);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: EVENT_INDEXING.to_owned(),
        level: SettingLevel::Account,
        value: Some(serde_json::json!(false)),
    })));

    assert!(
        !sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Search(SearchCmd::SetIndexing { .. })))
    );
}

#[test]
fn appearance_change_updates_prefs() {
    let mut app = App::new(None);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: HIGH_CONTRAST_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    })));

    assert!(app.appearance.high_contrast);
}

#[test]
fn system_font_change_reaches_the_text_family_live() {
    let mut app = App::new(None);
    assert_eq!(app.appearance.text_family(), None);

    for (key, value) in [
        (USE_SYSTEM_FONT_KEY, serde_json::json!(true)),
        (SYSTEM_FONT_KEY, serde_json::json!("Atkinson")),
    ] {
        let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
            key: key.to_owned(),
            level: SettingLevel::Device,
            value: Some(value),
        })));
    }
    assert_eq!(app.appearance.text_family(), Some("Atkinson"));

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: USE_SYSTEM_FONT_KEY.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(false)),
    })));
    assert_eq!(app.appearance.text_family(), None);
}

#[test]
fn account_settings_reach_room_prefs() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let read = sent(&mut endpoint).into_iter().find_map(|cmd| match cmd {
        Command::Settings(SettingsCmd::GetAll {
            request,
            level: SettingLevel::Account,
        }) => Some(request),
        _ => None,
    });
    let Some(read) = read else {
        panic!("the account settings were not read after login");
    };

    let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
        .into_iter()
        .collect();
    let _ = app.update(core_event(Event::Settings(SettingsEvt::All {
        request: read,
        level: SettingLevel::Account,
        values,
    })));
    assert!(!app.display_prefs.show_join_leaves);
    // Until the features are read, receipts stay private and typing off (ghost assumed).
    assert_eq!(app.room.prefs(), ghost_adjusted(app.display_prefs, true));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    assert_eq!(app.room.prefs(), app.display_prefs);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: "sendReadReceipts".to_owned(),
        level: SettingLevel::Account,
        value: Some(serde_json::json!(false)),
    })));
    assert!(!app.room.prefs().send_read_receipts);

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    assert_eq!(
        app.room.prefs(),
        ghost_adjusted(DisplayPrefs::default(), true)
    );
}

#[test]
fn ghost_makes_receipts_private_and_stops_typing() {
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::GhostMode],
    })));
    assert!(!app.room.prefs().send_read_receipts);
    assert!(!app.room.prefs().send_typing_notifications);
    // The account prefs are kept: they come back when the feature is off.
    assert!(app.display_prefs.send_read_receipts);
    assert!(app.display_prefs.send_typing_notifications);

    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    assert_eq!(app.room.prefs(), app.display_prefs);
}

#[test]
fn ghost_overrides_receipts_and_typing() {
    let prefs = DisplayPrefs {
        send_read_receipts: true,
        send_typing_notifications: true,
        ..DisplayPrefs::default()
    };
    let adjusted = ghost_adjusted(prefs, true);
    assert!(!adjusted.send_read_receipts);
    assert!(!adjusted.send_typing_notifications);
    assert_eq!(
        adjusted,
        DisplayPrefs {
            send_read_receipts: false,
            send_typing_notifications: false,
            ..prefs
        }
    );
}

#[test]
fn ghost_off_keeps_prefs() {
    let prefs = DisplayPrefs {
        send_read_receipts: true,
        send_typing_notifications: true,
        show_join_leaves: false,
        ..DisplayPrefs::default()
    };
    assert_eq!(ghost_adjusted(prefs, false), prefs);
}

#[test]
fn ghost_prefs_reach_every_view() {
    let mut app = App::new(None);
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::GhostMode],
    })));
    assert!(!app.room.prefs().send_read_receipts);
    assert!(!app.thread.send_read_receipts());
    assert!(!app.composer.prefs().send_typing_notifications);
    assert!(!app.thread_composer.prefs().send_typing_notifications);
    assert!(app.room_list.private_receipts());
    assert!(app.spaces.private_receipts());
    assert!(app.display_prefs.send_read_receipts);

    // With the account setting off, the room list's and the spaces' mark as read are private
    // too.
    app.display_prefs.send_read_receipts = false;
    app.push_display_prefs();
    assert!(app.room_list.private_receipts());
    assert!(app.spaces.private_receipts());
    app.display_prefs.send_read_receipts = true;
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    assert!(!app.room_list.private_receipts());
    assert!(!app.spaces.private_receipts());
    assert!(app.room.prefs().send_read_receipts);
    assert!(app.thread.send_read_receipts());
    assert!(app.composer.prefs().send_typing_notifications);
    assert!(app.thread_composer.prefs().send_typing_notifications);
}

#[test]
fn ghost_is_assumed_until_the_features_are_read() {
    let mut app = App::new(None);
    // Before the features are answered: receipts private, no typing, as if GhostMode were on.
    app.push_display_prefs();
    assert!(!app.room.prefs().send_read_receipts);
    assert!(!app.room.prefs().send_typing_notifications);
    assert!(!app.thread_composer.prefs().send_typing_notifications);
    assert!(app.room_list.private_receipts());
    assert!(app.spaces.private_receipts());
    // The account prefs are kept.
    assert!(app.display_prefs.send_read_receipts);

    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    assert!(app.room.prefs().send_read_receipts);
    assert!(app.room.prefs().send_typing_notifications);
    assert!(!app.room_list.private_receipts());
    assert!(!app.spaces.private_receipts());
}

#[test]
fn device_link_previews_reach_room_prefs() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let reads: Vec<(RequestId, SettingLevel)> = sent(&mut endpoint)
        .into_iter()
        .filter_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::GetAll { request, level }) => Some((request, level)),
            _ => None,
        })
        .collect();
    let Some(device_read) = reads
        .iter()
        .find(|(_, level)| *level == SettingLevel::Device)
        .map(|(request, _)| *request)
    else {
        panic!("the device settings were not read after login: {reads:?}");
    };
    let account_read = reads
        .iter()
        .find(|(_, level)| *level == SettingLevel::Account)
        .map(|(request, _)| *request)
        .expect("the account settings were not read after login");

    let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
        .into_iter()
        .collect();
    let _ = app.update(core_event(Event::Settings(SettingsEvt::All {
        request: account_read,
        level: SettingLevel::Account,
        values,
    })));
    let device_values: BTreeMap<String, serde_json::Value> =
        [("urlPreviewsEnabled".to_owned(), serde_json::json!(false))]
            .into_iter()
            .collect();
    let _ = app.update(core_event(Event::Settings(SettingsEvt::All {
        request: device_read,
        level: SettingLevel::Device,
        values: device_values,
    })));
    assert!(!app.display_prefs.url_previews);
    assert!(!app.display_prefs.url_previews_e2ee, "absent: the default");
    assert!(!app.room.prefs().url_previews);
    assert!(!app.room.prefs().show_join_leaves, "the account value");

    // An account change keeps the device fields.
    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: "showJoinLeaves".to_owned(),
        level: SettingLevel::Account,
        value: Some(serde_json::json!(true)),
    })));
    assert!(!app.room.prefs().url_previews);
    assert!(app.room.prefs().show_join_leaves);

    // A device change reaches the room.
    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: "urlPreviewsEnabled".to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    })));
    assert!(app.room.prefs().url_previews);
    assert!(app.room.prefs().show_join_leaves);
}

/// An app that has asked for the account display settings after login. Returns the app,
/// its core endpoint and the request of that read.
pub(super) fn app_reading_prefs() -> (App, core_api::CoreEndpoint, RequestId) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let read = sent(&mut endpoint)
        .into_iter()
        .find_map(|cmd| match cmd {
            Command::Settings(SettingsCmd::GetAll {
                request,
                level: SettingLevel::Account,
            }) => Some(request),
            _ => None,
        })
        .expect("the account settings were not read after login");
    (app, endpoint, read)
}

#[test]
fn stale_get_all_answer_is_ignored() {
    let (mut app, _endpoint, _read) = app_reading_prefs();
    let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
        .into_iter()
        .collect();
    let _ = app.update(core_event(Event::Settings(SettingsEvt::All {
        request: RequestId::next(),
        level: SettingLevel::Account,
        values,
    })));

    assert_eq!(app.display_prefs, DisplayPrefs::default());
    assert_eq!(
        app.room.prefs(),
        ghost_adjusted(DisplayPrefs::default(), true)
    );
    assert!(app.display_read.is_some());
}

#[test]
fn failed_get_all_keeps_defaults() {
    let (mut app, _endpoint, read) = app_reading_prefs();
    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Settings,
        request: Some(read),
        kind: core_api::ErrorKind::Forbidden,
    }));

    assert_eq!(app.display_prefs, DisplayPrefs::default());
    assert_eq!(
        app.room.prefs(),
        ghost_adjusted(DisplayPrefs::default(), true)
    );
    assert!(app.display_read.is_none());
}

#[test]
fn unknown_changed_key_changes_nothing() {
    let (mut app, _endpoint, read) = app_reading_prefs();
    let values = [("showJoinLeaves".to_owned(), serde_json::json!(false))]
        .into_iter()
        .collect();
    let _ = app.update(core_event(Event::Settings(SettingsEvt::All {
        request: read,
        level: SettingLevel::Account,
        values,
    })));
    let before = app.display_prefs;
    assert!(!before.show_join_leaves);

    let _ = app.update(core_event(Event::Settings(SettingsEvt::Changed {
        key: "notAPreference".to_owned(),
        level: SettingLevel::Account,
        value: Some(serde_json::json!(true)),
    })));

    assert_eq!(app.display_prefs, before);
    assert_eq!(app.room.prefs(), ghost_adjusted(before, true));
}

#[test]
fn refused_set_keeps_app_prefs() {
    let mut app = App::new(None);
    app.appearance = Prefs {
        mode: Mode::Dark,
        high_contrast: true,
        font_scale: 1.25,
        compact_layout: false,
        system_font: false,
        system_font_name: String::new(),
    };

    let _ = app.update(core_event(Event::Error {
        area: core_api::Area::Settings,
        request: Some(RequestId::next()),
        kind: core_api::ErrorKind::Forbidden,
    }));

    assert_eq!(
        app.appearance,
        Prefs {
            mode: Mode::Dark,
            high_contrast: true,
            font_scale: 1.25,
            compact_layout: false,
            system_font: false,
            system_font_name: String::new(),
        }
    );
}

#[test]
fn system_theme_updates_variant() {
    let mut app = App::new(None);
    app.system_variant = Variant::Light;

    let _ = app.update(Message::SystemTheme(Variant::Dark));

    assert_eq!(app.system_variant, Variant::Dark);
}

#[test]
fn enabled_theme_is_stacked_on_the_tokens() {
    let mut app = App::new(None);
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: vec![FeatureId::Themes],
    }));
    app.extras.on_event(&Event::Extras(ExtrasEvt::Themes {
        request: None,
        themes: vec![StoredTheme {
            id: "user-a".to_owned(),
            name: "Mine".to_owned(),
            enabled: true,
            bundled: false,
            json: ThemeText(
                r##"{"id":"user-a","name":"Mine","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"}]}"##
                    .to_owned(),
            ),
            background: None,
        }],
    }));
    app.apply_theme();
    let base = app.appearance.tokens(app.system_variant);
    let expected = crate::theme::custom::parse_color("#111").expect("a colour");
    assert_eq!(app.theme_tokens().colors.bg_canvas_default, expected);
    assert_ne!(app.theme_tokens(), base);
}

#[test]
fn theme_tokens_forced_dark_high_contrast_ignores_system() {
    let mut app = App::new(None);
    app.system_variant = Variant::Light;
    app.appearance = Prefs {
        mode: Mode::Dark,
        high_contrast: true,
        font_scale: 1.0,
        compact_layout: false,
        system_font: false,
        system_font_name: String::new(),
    };

    assert_eq!(
        app.theme_tokens(),
        theme::Tokens::for_mode(Mode::Dark, Variant::Light, true)
    );
}

#[test]
fn theme_tokens_system_follows_variant() {
    let mut app = App::new(None);
    app.appearance = Prefs::default();

    app.system_variant = Variant::Dark;
    assert_eq!(app.theme_tokens(), theme::Tokens::dark());
    app.system_variant = Variant::Light;
    assert_eq!(app.theme_tokens(), theme::Tokens::light());
}

#[test]
fn restart_now_tells_the_host_and_quits() {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let host = Host {
        restart: Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }),
        ..Host::default()
    };
    let mut app = App::with_host(None, host);
    app.user_settings.open(None);

    let _ = app.update(Message::UserSettings(
        screens::user_settings::Message::Desktop(desktop::Message::RestartNow),
    ));

    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// An app in the shell with the theme editor open on a changed draft.
fn customising(app: &mut App) {
    use crate::screens::extras::themes::{Message as Themes, editor};
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    app.overlay = Some(Overlay::UserSettings);
    let send = |app: &mut App, message| {
        let _ = app.update(Message::Extras(screens::extras::Message::Themes(message)));
    };
    send(app, Themes::Customise);
    assert_eq!(app.overlay, Some(Overlay::ThemeEditor));
    let accent = crate::theme::custom::recipe::ACCENT_PRESETS[1].1;
    send(app, Themes::Editor(editor::Message::Preset(accent)));
    assert_ne!(
        app.theme_tokens(),
        app.appearance.tokens(app.system_variant)
    );
}

#[test]
fn escape_asks_before_the_theme_draft_is_lost() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    customising(&mut app);
    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, Some(Overlay::ThemeEditor));
    let _ = app.update(Message::Escape { captured: false });
    assert_eq!(app.overlay, None);
    assert_eq!(
        app.theme_tokens(),
        app.appearance.tokens(app.system_variant)
    );
}

#[test]
fn a_theme_draft_does_not_outlive_its_panel() {
    let mut app = App::new(None);
    app.screen = Screen::Shell;
    customising(&mut app);
    // Another dialog took its place.
    app.overlay = Some(Overlay::Verification);
    let _ = app.update(Message::PresenceTick);
    assert!(!app.extras.is_theme_editing());
    assert_eq!(app.overlay, Some(Overlay::Verification));
    assert_eq!(
        app.theme_tokens(),
        app.appearance.tokens(app.system_variant)
    );
}

#[test]
fn switching_account_closes_the_theme_editor() {
    let (mut app, _a, _b, _, bob) = super::accounts::two_accounts(Host::default());
    customising(&mut app);
    let _ = app.switch_account(bob);
    let _ = app.update(Message::PresenceTick);
    assert!(!app.extras.is_theme_editing());
    assert_eq!(app.overlay, None);
    assert_eq!(
        app.theme_tokens(),
        app.appearance.tokens(app.system_variant)
    );
}

#[test]
fn a_theme_file_is_named_after_the_theme() {
    use crate::app::files::theme_file_name;
    assert_eq!(theme_file_name("My ../Tokyo Night!"), "my-tokyo-night.json");
    assert_eq!(theme_file_name("Été"), "été.json");
    assert_eq!(theme_file_name("///"), "theme.json");
}
