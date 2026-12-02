use lattice_core::api::{Area, ErrorKind};

use super::*;

/// The reads queued by `load`: each request with its key.
fn loads_of(outbox: &[Command]) -> Vec<(RequestId, String)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Settings(SettingsCmd::Get { request, key, .. }) => {
                Some((*request, key.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The single write of `level` in `outbox`: its request, key and value.
fn only_set_at(outbox: &[Command], level: SettingLevel) -> (RequestId, String, Value) {
    let sets: Vec<_> = outbox
        .iter()
        .filter_map(|command| match command {
            Command::Settings(SettingsCmd::Set {
                request,
                key,
                level: written,
                value,
            }) if *written == level => Some((*request, key.clone(), value.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(sets.len(), 1, "{outbox:?}");
    sets.into_iter().next().expect("one write")
}

/// The single device write in `outbox`: its request, key and value.
fn only_set(outbox: &[Command]) -> (RequestId, String, Value) {
    only_set_at(outbox, SettingLevel::Device)
}

/// The answer to the account read of the message layout: every account setting.
fn all_account(request: RequestId, values: &[(&str, Value)]) -> Event {
    Event::Settings(SettingsEvt::All {
        request,
        level: SettingLevel::Account,
        values: values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
    })
}

/// The account read of the message layout queued by `load`.
fn layout_read_of(outbox: &[Command]) -> RequestId {
    outbox
        .iter()
        .find_map(|command| match command {
            Command::Settings(SettingsCmd::GetAll {
                request,
                level: SettingLevel::Account,
            }) => Some(*request),
            _ => None,
        })
        .expect("a layout read")
}

fn answer(request: RequestId, key: &str, value: Option<Value>) -> Event {
    Event::Settings(SettingsEvt::Value {
        request,
        key: key.to_owned(),
        level: SettingLevel::Device,
        value,
    })
}

#[test]
fn prefs_apply_theme_values() {
    let mut prefs = Prefs::default();

    assert!(prefs.apply(THEME_KEY, Some(&json!("dark"))));
    assert_eq!(prefs.mode, Mode::Dark);
    assert!(!prefs.apply(THEME_KEY, Some(&json!("dark"))));
    assert!(prefs.apply(THEME_KEY, Some(&json!("light"))));
    assert_eq!(prefs.mode, Mode::Light);
    assert!(prefs.apply(THEME_KEY, Some(&json!("system"))));
    assert_eq!(prefs.mode, Mode::System);

    assert!(prefs.apply(HIGH_CONTRAST_KEY, Some(&json!(true))));
    assert!(prefs.high_contrast);
    assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!(1.25))));
    assert_eq!(prefs.font_scale, 1.25);
    assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!(0.9))));
    assert_eq!(prefs.font_scale, 0.9);
}

#[test]
fn prefs_apply_invalid_value_means_default() {
    let mut prefs = Prefs {
        mode: Mode::Dark,
        high_contrast: true,
        font_scale: 1.5,
        compact_layout: false,
        system_font: false,
        system_font_name: String::new(),
    };

    assert!(prefs.apply(THEME_KEY, Some(&json!(3))));
    assert_eq!(prefs.mode, Mode::System);
    assert!(prefs.apply(HIGH_CONTRAST_KEY, Some(&json!("yes"))));
    assert!(!prefs.high_contrast);
    assert!(prefs.apply(FONT_SCALE_KEY, Some(&json!("big"))));
    assert_eq!(prefs.font_scale, 1.0);

    let mut prefs = Prefs {
        mode: Mode::Dark,
        high_contrast: true,
        font_scale: 1.5,
        compact_layout: false,
        system_font: false,
        system_font_name: String::new(),
    };
    assert!(prefs.apply(THEME_KEY, None));
    assert!(prefs.apply(HIGH_CONTRAST_KEY, None));
    assert!(prefs.apply(FONT_SCALE_KEY, None));
    assert_eq!(prefs, Prefs::default());
    assert!(!prefs.apply(THEME_KEY, Some(&json!("nonsense"))));

    // A number that is none of the offered sizes is not a size.
    let mut prefs = Prefs::default();
    assert!(!prefs.apply(FONT_SCALE_KEY, Some(&json!(2.0))));
    assert_eq!(prefs.font_scale, 1.0);
}

#[test]
fn prefs_apply_unknown_key_changes_nothing() {
    let mut prefs = Prefs::default();

    assert!(!prefs.apply("unknown_key", Some(&json!("dark"))));
    assert!(!prefs.apply("unknown_key", None));

    assert_eq!(prefs, Prefs::default());
}

#[test]
fn prefs_tokens_follow_mode_and_system() {
    let system_dark = Prefs::default().tokens(Variant::Dark);
    assert_eq!(system_dark, Tokens::dark());

    let forced_light = Prefs {
        mode: Mode::Light,
        ..Prefs::default()
    };
    assert_eq!(forced_light.tokens(Variant::Dark), Tokens::light());

    let forced_dark_hc = Prefs {
        mode: Mode::Dark,
        high_contrast: true,
        font_scale: 1.0,
        compact_layout: false,
        system_font: false,
        system_font_name: String::new(),
    };
    assert_eq!(forced_dark_hc.tokens(Variant::Light), Tokens::dark_hc());
}

#[test]
fn prefs_tokens_scale_font() {
    let prefs = Prefs {
        font_scale: 1.25,
        ..Prefs::default()
    };

    let tokens = prefs.tokens(Variant::Light);

    assert_eq!(
        tokens.font.size_body_md,
        Tokens::light().font.size_body_md * 1.25
    );
    assert_eq!(tokens.colors, Tokens::light().colors);
}

#[test]
fn load_sends_the_device_gets() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.load(&mut outbox);

    let loads = loads_of(&outbox);
    let keys: Vec<&str> = loads.iter().map(|(_, key)| key.as_str()).collect();
    assert_eq!(
        keys,
        [
            THEME_KEY,
            HIGH_CONTRAST_KEY,
            FONT_SCALE_KEY,
            COMPACT_KEY,
            USE_SYSTEM_FONT_KEY,
            SYSTEM_FONT_KEY,
        ]
    );
    assert!(outbox.iter().all(|command| matches!(
        command,
        Command::Settings(SettingsCmd::Get {
            level: SettingLevel::Device,
            ..
        }) | Command::Settings(SettingsCmd::GetAll {
            level: SettingLevel::Account,
            ..
        })
    )));
    // The message layout is read with the account settings, not with a Get.
    layout_read_of(&outbox);
}

#[test]
fn layout_answer_sets_the_shown_layout() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = layout_read_of(&outbox);

    state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("irc"))]));

    assert_eq!(state.layout, MessageLayout::Irc);
    assert_eq!(state.confirmed_layout, MessageLayout::Irc);
    assert!(state.layout_reads.is_empty());
}

#[test]
fn layout_absent_or_unknown_is_group() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = layout_read_of(&outbox);

    state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("compact"))]));
    assert_eq!(state.layout, MessageLayout::Group);

    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = layout_read_of(&outbox);
    state.on_event(&all_account(read, &[]));
    assert_eq!(state.layout, MessageLayout::Group);
}

#[test]
fn layout_answer_from_other_read_is_ignored() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);

    state.on_event(&all_account(
        RequestId::next(),
        &[(LAYOUT_KEY, json!("bubble"))],
    ));

    assert_eq!(state.layout, MessageLayout::Group);
}

#[test]
fn choose_layout_sends_account_set() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::Layout(MessageLayout::Bubble), &mut outbox);

    assert_eq!(state.layout, MessageLayout::Bubble);
    let (_, key, value) = only_set_at(&outbox, SettingLevel::Account);
    assert_eq!(key, LAYOUT_KEY);
    assert_eq!(value, json!("bubble"));
    assert!(outbox.iter().all(|command| !matches!(
        command,
        Command::Settings(SettingsCmd::Set {
            level: SettingLevel::Device,
            ..
        })
    )));
}

#[test]
fn same_layout_choice_sends_nothing() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::Layout(MessageLayout::Group), &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.pending.is_empty());
}

#[test]
fn layout_set_error_restores_previous() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.update(Message::Layout(MessageLayout::Irc), &mut outbox);
    let (request, _, _) = only_set_at(&outbox, SettingLevel::Account);

    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });

    assert_eq!(state.layout, MessageLayout::Group);
    assert!(state.save_failed);
    assert!(state.pending.is_empty());
}

#[test]
fn layout_refusal_before_read_restores_stored_value() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let read = layout_read_of(&outbox);
    state.update(Message::Layout(MessageLayout::Irc), &mut outbox);
    let (write, _, _) = only_set_at(&outbox, SettingLevel::Account);

    // The stored layout arrives while the choice is still being written.
    state.on_event(&all_account(read, &[(LAYOUT_KEY, json!("bubble"))]));
    assert_eq!(state.layout, MessageLayout::Irc);

    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(write),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(state.layout, MessageLayout::Bubble);
    assert!(state.save_failed);
}

#[test]
fn layout_changed_elsewhere_is_shown_when_nothing_is_pending() {
    let mut state = State::new();

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: LAYOUT_KEY.to_owned(),
        level: SettingLevel::Account,
        value: Some(json!("irc")),
    }));
    assert_eq!(state.layout, MessageLayout::Irc);

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: LAYOUT_KEY.to_owned(),
        level: SettingLevel::Account,
        value: None,
    }));
    assert_eq!(state.layout, MessageLayout::Group);
}

#[test]
fn layout_value_after_choice_keeps_choice() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.update(Message::Layout(MessageLayout::Bubble), &mut outbox);
    let (write, _, _) = only_set_at(&outbox, SettingLevel::Account);

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: LAYOUT_KEY.to_owned(),
        level: SettingLevel::Account,
        value: Some(json!("irc")),
    }));
    assert_eq!(state.layout, MessageLayout::Bubble);
    assert_eq!(state.confirmed_layout, MessageLayout::Irc);

    state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
    assert_eq!(state.layout, MessageLayout::Bubble);
    assert!(state.pending.is_empty());
}

#[test]
fn compact_applies_the_device_value() {
    let mut prefs = Prefs::default();
    assert!(!prefs.compact_layout);
    assert!(prefs.apply(COMPACT_KEY, Some(&json!(true))));
    assert!(prefs.compact_layout);
    assert!(prefs.apply(COMPACT_KEY, None));
    assert!(!prefs.compact_layout);
    assert!(!prefs.apply(COMPACT_KEY, Some(&json!(false))));
}

#[test]
fn choose_compact_persists_on_this_device() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::Compact(true), &mut outbox);

    assert!(state.prefs.compact_layout);
    let (request, key, value) = only_set(&outbox);
    assert_eq!(key, COMPACT_KEY);
    assert_eq!(value, json!(true));
    assert_eq!(
        state.pending.first().map(|write| write.request),
        Some(request)
    );
    assert!(outbox.iter().all(|command| !matches!(
        command,
        Command::Settings(SettingsCmd::Set {
            level: SettingLevel::Account,
            ..
        })
    )));
}

#[test]
fn compact_answer_from_load_is_shown() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let request = loads_of(&outbox)
        .into_iter()
        .find(|(_, key)| key == COMPACT_KEY)
        .map(|(request, _)| request)
        .expect("a compact read");

    state.on_event(&answer(request, COMPACT_KEY, Some(json!(true))));

    assert!(state.prefs.compact_layout);
    assert!(state.confirmed.compact_layout);
}

#[test]
fn value_answer_sets_prefs() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let loads = loads_of(&outbox);
    let (theme_request, _) = &loads[0];
    let (contrast_request, _) = &loads[1];

    state.on_event(&answer(*theme_request, THEME_KEY, Some(json!("dark"))));
    state.on_event(&answer(
        *contrast_request,
        HIGH_CONTRAST_KEY,
        Some(json!(true)),
    ));

    assert_eq!(state.prefs.mode, Mode::Dark);
    assert!(state.prefs.high_contrast);
    assert_eq!(
        state.loads.len(),
        4,
        "the font size, the compact layout and the system font are still awaited"
    );
}

#[test]
fn choose_theme_sends_set() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::Theme(Mode::Dark), &mut outbox);

    assert_eq!(state.prefs.mode, Mode::Dark);
    let (_, key, value) = only_set(&outbox);
    assert_eq!(key, THEME_KEY);
    assert_eq!(value, json!("dark"));
}

#[test]
fn same_choice_sends_nothing() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::Theme(Mode::System), &mut outbox);
    state.update(Message::HighContrast(false), &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.pending.is_empty());
}

#[test]
fn set_error_restores_previous() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.update(Message::Theme(Mode::Dark), &mut outbox);
    let (request, _, _) = only_set(&outbox);

    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });

    assert_eq!(state.prefs.mode, Mode::System);
    assert!(state.save_failed);
    assert!(state.pending.is_empty());
}

#[test]
fn done_clears_pending() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.update(Message::HighContrast(true), &mut outbox);
    let (request, _, _) = only_set(&outbox);

    state.on_event(&Event::Settings(SettingsEvt::Done { request }));
    assert!(state.pending.is_empty());

    // A late error for the same write has nothing to restore.
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.prefs.high_contrast);
    assert!(!state.save_failed);
}

#[test]
fn refusal_before_load_restores_stored_value() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let (theme_request, _) = loads_of(&outbox)[0].clone();
    state.update(Message::Theme(Mode::Dark), &mut outbox);
    let (write, _, _) = only_set(&outbox);

    // The stored theme arrives while the choice is still being written.
    state.on_event(&answer(theme_request, THEME_KEY, Some(json!("light"))));
    assert_eq!(state.prefs.mode, Mode::Dark);

    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(write),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(state.prefs.mode, Mode::Light);
    assert!(state.save_failed);
}

#[test]
fn value_after_choice_keeps_choice() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let (theme_request, _) = loads_of(&outbox)[0].clone();
    state.update(Message::Theme(Mode::Dark), &mut outbox);
    let (write, _, _) = only_set(&outbox);

    state.on_event(&answer(theme_request, THEME_KEY, Some(json!("light"))));

    assert_eq!(
        state.prefs.mode,
        Mode::Dark,
        "the pending choice stays shown"
    );
    assert_eq!(state.confirmed.mode, Mode::Light);

    state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
    assert_eq!(state.prefs.mode, Mode::Dark);
    assert!(state.pending.is_empty());
}

#[test]
fn prefs_apply_system_font_values() {
    let mut prefs = Prefs::default();
    assert!(!prefs.system_font);
    assert_eq!(prefs.system_font_name, "");

    assert!(prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true))));
    assert!(prefs.system_font);
    assert!(!prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true))));
    assert!(prefs.apply(SYSTEM_FONT_KEY, Some(&json!("Atkinson Hyperlegible"))));
    assert_eq!(prefs.system_font_name, "Atkinson Hyperlegible");
    // A value of the wrong type is the default.
    assert!(prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!("yes"))));
    assert!(!prefs.system_font);
    assert!(prefs.apply(SYSTEM_FONT_KEY, None));
    assert_eq!(prefs.system_font_name, "");
}

#[test]
fn system_font_answers_show_the_stored_font() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let request_of = |key: &str| {
        loads_of(&outbox)
            .into_iter()
            .find(|(_, read)| read == key)
            .map(|(request, _)| request)
            .expect("a read of the key")
    };
    let font = request_of(SYSTEM_FONT_KEY);
    let switch = request_of(USE_SYSTEM_FONT_KEY);

    state.on_event(&answer(switch, USE_SYSTEM_FONT_KEY, Some(json!(true))));
    state.on_event(&answer(
        font,
        SYSTEM_FONT_KEY,
        Some(json!("Atkinson Hyperlegible")),
    ));

    assert!(state.prefs.system_font);
    assert_eq!(state.prefs.system_font_name, "Atkinson Hyperlegible");
}

#[test]
fn text_family_needs_the_switch_and_a_name() {
    let mut prefs = Prefs::default();
    assert_eq!(prefs.text_family(), None);
    prefs.apply(SYSTEM_FONT_KEY, Some(&json!("  Atkinson ")));
    assert_eq!(prefs.text_family(), None, "the switch is off");
    prefs.apply(USE_SYSTEM_FONT_KEY, Some(&json!(true)));
    assert_eq!(prefs.text_family(), Some("Atkinson"));
    prefs.apply(SYSTEM_FONT_KEY, Some(&json!(" ")));
    assert_eq!(
        prefs.text_family(),
        None,
        "a blank name is the bundled font"
    );
}

#[test]
fn choose_system_font_persists_on_this_device() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::SystemFont(true), &mut outbox);
    let (write, key, value) = only_set(&outbox);

    assert_eq!(key, USE_SYSTEM_FONT_KEY);
    assert_eq!(value, json!(true));
    assert!(state.prefs.system_font);
    state.on_event(&Event::Settings(SettingsEvt::Done { request: write }));
    assert!(state.pending.is_empty());
}

#[test]
fn typing_the_system_font_name_persists_it() {
    let mut state = State::new();
    let mut outbox = Vec::new();

    state.update(Message::SystemFontName("Atkinson".to_owned()), &mut outbox);
    let (_, key, value) = only_set(&outbox);

    assert_eq!(key, SYSTEM_FONT_KEY);
    assert_eq!(value, json!("Atkinson"));
    assert_eq!(state.prefs.system_font_name, "Atkinson");
    // The same text again changes nothing, so nothing is written.
    outbox.clear();
    state.update(Message::SystemFontName("Atkinson".to_owned()), &mut outbox);
    assert!(outbox.is_empty());
}
