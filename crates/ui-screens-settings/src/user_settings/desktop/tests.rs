use core_api::{Area, ErrorKind};

use super::*;

/// The reads queued in `outbox`, as (request, key, level).
fn gets(outbox: &[Command]) -> Vec<(RequestId, String, SettingLevel)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level,
            }) => Some((*request, key.clone(), level.clone())),
            _ => None,
        })
        .collect()
}

/// The single write in `outbox`: its request, key, level and value.
fn only_set(outbox: &[Command]) -> (RequestId, String, SettingLevel, Value) {
    let sets: Vec<_> = outbox
        .iter()
        .filter_map(|command| match command {
            Command::Settings(SettingsCmd::Set {
                request,
                key,
                level,
                value,
            }) => Some((*request, key.clone(), level.clone(), value.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(sets.len(), 1, "{outbox:?}");
    sets.into_iter().next().expect("one write")
}

fn host(
    autostart: Result<AutostartState, String>,
    tray: bool,
    available: &[&str],
    active: &[&str],
) -> DesktopHost {
    DesktopHost {
        autostart,
        tray,
        app_menu: true,
        hardware_acceleration: true,
        languages: SpellLanguages {
            available: available.iter().map(|tag| (*tag).to_owned()).collect(),
            active: active.iter().map(|tag| (*tag).to_owned()).collect(),
        },
    }
}

/// A state with every read answered: the bool switches at their defaults except spell check,
/// the languages array as `languages` (`None` for unset), and the host's answer given.
fn loaded(spell_check: bool, languages: Option<Value>, host: DesktopHost) -> State {
    let mut state = State::new();
    let mut outbox = Vec::new();
    let mut intents = Vec::new();
    state.load(&mut outbox, &mut intents);
    for (request, key, level) in gets(&outbox) {
        let value = if key == SPELL_CHECK_LANGUAGES {
            languages.clone()
        } else if key == SPELL_CHECK.key {
            Some(json!(spell_check))
        } else {
            let setting = [START_MINIMISED, MINIMISE_TO_TRAY, HARDWARE_ACCELERATION]
                .into_iter()
                .find(|setting| setting.key == key);
            setting.map(|setting| json!(setting.default))
        };
        state.on_event(&Event::Settings(SettingsEvt::Value {
            request,
            key,
            level,
            value,
        }));
    }
    state.update(Message::HostLoaded(host), &mut Vec::new(), &mut Vec::new());
    state
}

/// The write answers of the core: the outcome of a write.
fn done(request: RequestId) -> Event {
    Event::Settings(SettingsEvt::Done { request })
}

fn refused(request: RequestId) -> Event {
    Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    }
}

#[test]
fn load_queues_reads_and_asks_the_host() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    let mut intents = Vec::new();

    state.load(&mut outbox, &mut intents);

    let reads: Vec<(String, SettingLevel)> = gets(&outbox)
        .into_iter()
        .map(|(_, key, level)| (key, level))
        .collect();
    assert_eq!(
        reads,
        [
            (START_MINIMISED.key.to_owned(), SettingLevel::Device),
            (MINIMISE_TO_TRAY.key.to_owned(), SettingLevel::Device),
            (HARDWARE_ACCELERATION.key.to_owned(), SettingLevel::Device),
            (SPELL_CHECK.key.to_owned(), SettingLevel::Device),
            (APP_MENU_ENTRY.key.to_owned(), SettingLevel::Device),
            (SPELL_CHECK_LANGUAGES.to_owned(), SettingLevel::Device),
            (PROXY_URL.to_owned(), SettingLevel::Device),
        ]
    );
    assert_eq!(intents, [Intent::LoadDesktop]);
}

#[test]
fn toggle_writes_the_device_setting() {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    let mut outbox = Vec::new();

    state.update(
        Message::Toggle(START_MINIMISED, true),
        &mut outbox,
        &mut Vec::new(),
    );

    let (_, key, level, value) = only_set(&outbox);
    assert_eq!(key, START_MINIMISED.key);
    assert_eq!(level, SettingLevel::Device);
    assert_eq!(value, json!(true));
    assert!(state.shown_of(START_MINIMISED), "optimistic");
}

#[test]
fn refused_write_shows_the_stored_value() {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    let mut outbox = Vec::new();
    state.update(
        Message::Toggle(SPELL_CHECK, false),
        &mut outbox,
        &mut Vec::new(),
    );
    let (request, _, _, _) = only_set(&outbox);

    state.on_event(&refused(request));

    assert!(state.shown_of(SPELL_CHECK), "back to the stored value");
    assert!(state.items[3].write.is_none());
    assert!(state.save_failed);
}

#[test]
fn autostart_hidden_when_unsupported() {
    let unsupported = loaded(
        true,
        None,
        host(Ok(AutostartState::Unsupported), true, &[], &[]),
    );
    let disabled = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );

    assert!(!unsupported.autostart_shown());
    assert!(disabled.autostart_shown());
}

#[test]
fn autostart_failed_write_reverts() {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    let mut intents = Vec::new();

    state.update(Message::SetAutostart(true), &mut Vec::new(), &mut intents);
    assert_eq!(intents, [Intent::SetAutostart(true)]);
    assert!(state.autostart_on, "optimistic");
    assert!(state.autostart_writing);

    state.update(
        Message::AutostartWritten(true, Err("denied".to_owned())),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert!(!state.autostart_on, "back to the value before the write");
    assert!(!state.autostart_writing);
    assert!(state.autostart_failed);
}

#[test]
fn autostart_load_answer_ignored_after_a_write() {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    // The tab is entered again; the user switches before the host answers that load.
    state.load(&mut Vec::new(), &mut Vec::new());
    state.update(
        Message::HostLoaded(host(Ok(AutostartState::Disabled), true, &[], &[])),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    state.update(
        Message::SetAutostart(true),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    state.update(
        Message::AutostartWritten(true, Ok(())),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    state.update(
        Message::HostLoaded(host(Ok(AutostartState::Disabled), true, &[], &[])),
        &mut Vec::new(),
        &mut Vec::new(),
    );

    assert!(state.autostart_on, "the stale load does not undo the write");
    assert_eq!(state.autostart, Some(AutostartState::Enabled));
}

#[test]
fn read_answered_after_a_change_is_ignored() {
    let mut state = State::new();
    let mut outbox = Vec::new();
    state.load(&mut outbox, &mut Vec::new());
    let (read, _, _) = gets(&outbox)
        .into_iter()
        .find(|(_, key, _)| key == START_MINIMISED.key)
        .expect("a read of start minimised");

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: START_MINIMISED.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(true)),
    }));
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: read,
        key: START_MINIMISED.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(false)),
    }));

    assert!(state.shown_of(START_MINIMISED));
}

#[test]
fn tray_switch_hidden_without_tray() {
    let without = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), false, &[], &[]),
    );
    let with = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );

    assert!(!without.tray_shown());
    assert!(with.tray_shown());
}

#[test]
fn app_menu_switch_follows_the_host() {
    let mut host_answer = host(Ok(AutostartState::Disabled), true, &[], &[]);
    host_answer.app_menu = false;
    let without = loaded(true, None, host_answer.clone());
    host_answer.app_menu = true;
    let with = loaded(true, None, host_answer);

    assert!(!without.app_menu);
    assert!(with.app_menu);
    assert!(with.shown_of(APP_MENU_ENTRY), "on by default");
}

#[test]
fn languages_default_to_active_when_unset() {
    let state = loaded(
        true,
        None,
        host(
            Ok(AutostartState::Disabled),
            true,
            &["en_GB", "en_US", "fr_FR"],
            &["en_US"],
        ),
    );
    assert_eq!(state.shown_languages(), ["en_US"]);

    // A value that is not an array of strings counts as unset.
    let state = loaded(
        true,
        Some(json!("fr_FR")),
        host(
            Ok(AutostartState::Disabled),
            true,
            &["en_GB", "en_US", "fr_FR"],
            &["en_US"],
        ),
    );
    assert_eq!(state.shown_languages(), ["en_US"]);
}

#[test]
fn language_toggle_writes_a_sorted_array() {
    let mut state = loaded(
        true,
        Some(json!(["fr_FR", "en_US"])),
        host(
            Ok(AutostartState::Disabled),
            true,
            &["en_GB", "en_US", "fr_FR"],
            &["en_US"],
        ),
    );
    let mut outbox = Vec::new();

    state.update(
        Message::ToggleLanguage("en_GB".to_owned(), true),
        &mut outbox,
        &mut Vec::new(),
    );

    let (_, key, level, value) = only_set(&outbox);
    assert_eq!(key, SPELL_CHECK_LANGUAGES);
    assert_eq!(level, SettingLevel::Device);
    assert_eq!(value, json!(["en_GB", "en_US", "fr_FR"]));
    assert_eq!(
        state.shown_languages(),
        ["en_GB", "en_US", "fr_FR"],
        "optimistic"
    );
}

#[test]
fn languages_hidden_when_spell_check_off() {
    let off = loaded(
        false,
        None,
        host(Ok(AutostartState::Disabled), true, &["en_US"], &["en_US"]),
    );
    let on = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &["en_US"], &["en_US"]),
    );

    assert!(!off.languages_shown());
    assert!(on.languages_shown());
}

#[test]
fn stored_languages_keeps_only_arrays_of_strings() {
    assert_eq!(
        stored_languages(Some(&json!(["en_US", "fr_FR"]))),
        Some(vec!["en_US".to_owned(), "fr_FR".to_owned()])
    );
    assert_eq!(stored_languages(Some(&json!(["en_US", 3]))), None);
    assert_eq!(stored_languages(Some(&json!(true))), None);
    assert_eq!(stored_languages(None), None);
}

#[test]
fn done_clears_the_write_and_keeps_the_switch_on() {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    let mut outbox = Vec::new();
    state.update(
        Message::Toggle(START_MINIMISED, true),
        &mut outbox,
        &mut Vec::new(),
    );
    let (request, _, _, _) = only_set(&outbox);

    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: START_MINIMISED.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(json!(true)),
    }));
    state.on_event(&done(request));

    assert!(state.items[0].write.is_none());
    assert!(
        state.shown_of(START_MINIMISED),
        "the stored value is the new one"
    );
    assert!(
        state.shown_of(MINIMISE_TO_TRAY),
        "the other switch keeps its value"
    );
}

/// A state with the proxy read and the rest loaded, the stored proxy as `proxy` (`None` for
/// unset).
fn with_proxy(proxy: Option<Value>) -> State {
    let mut state = loaded(
        true,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    state.on_event(&Event::Settings(SettingsEvt::Changed {
        key: PROXY_URL.to_owned(),
        level: SettingLevel::Device,
        value: proxy,
    }));
    state
}

/// The proxy field typed, then saved.
fn save_typed(state: &mut State, text: &str) -> Vec<Command> {
    let mut outbox = Vec::new();
    state.update(
        Message::ProxyEdit(text.to_owned()),
        &mut outbox,
        &mut Vec::new(),
    );
    state.update(Message::ProxySave, &mut outbox, &mut Vec::new());
    outbox
}

#[test]
fn proxy_read_fills_the_field() {
    let state = with_proxy(Some(json!("http://proxy.example.org:8080")));

    assert_eq!(state.proxy.draft, "http://proxy.example.org:8080");
    assert_eq!(
        state.proxy.stored.as_deref(),
        Some("http://proxy.example.org:8080")
    );
    assert!(state.proxy.known);
}

#[test]
fn proxy_save_writes_the_trimmed_url_at_device_level() {
    let mut state = with_proxy(None);

    let outbox = save_typed(&mut state, "  http://proxy.example.org:8080 ");

    let (request, key, level, value) = only_set(&outbox);
    assert_eq!(key, PROXY_URL);
    assert_eq!(level, SettingLevel::Device);
    assert_eq!(value, json!("http://proxy.example.org:8080"));
    assert_eq!(state.proxy.write.as_ref().map(|(id, _)| *id), Some(request));
}

#[test]
fn proxy_save_refuses_a_text_that_is_not_a_usable_proxy() {
    let mut state = with_proxy(None);

    let outbox = save_typed(&mut state, "ftp://127.0.0.1:1080");

    assert!(outbox.is_empty(), "{outbox:?}");
    assert_eq!(
        state.proxy.invalid,
        Some(ProxyError::Scheme("ftp".to_owned()))
    );
    let outbox = save_typed(&mut state, "not a url");
    assert!(outbox.is_empty(), "{outbox:?}");
    assert_eq!(state.proxy.invalid, Some(ProxyError::Invalid));
}

#[test]
fn proxy_save_of_an_empty_field_removes_the_setting() {
    let mut state = with_proxy(Some(json!("http://proxy.example.org:8080")));

    let outbox = save_typed(&mut state, "   ");

    assert!(
        outbox.iter().any(|command| matches!(
            command,
            Command::Settings(SettingsCmd::Unset { key, level, .. })
                if key == PROXY_URL && *level == SettingLevel::Device
        )),
        "{outbox:?}"
    );
}

#[test]
fn proxy_save_of_an_unchanged_value_queues_nothing() {
    let mut state = with_proxy(Some(json!("http://proxy.example.org:8080")));

    let outbox = save_typed(&mut state, "http://proxy.example.org:8080");

    assert!(outbox.is_empty(), "{outbox:?}");
}

#[test]
fn proxy_save_waits_for_the_stored_value_to_be_read() {
    let mut state = State::new();
    state.load(&mut Vec::new(), &mut Vec::new());
    state.proxy.draft = "http://proxy.example.org:8080".to_owned();

    let mut outbox = Vec::new();
    state.update(Message::ProxySave, &mut outbox, &mut Vec::new());

    assert!(outbox.is_empty(), "{outbox:?}");
}

#[test]
fn hardware_acceleration_asks_for_a_restart_only_when_it_differs_from_the_running_renderer() {
    let mut state = loaded(
        false,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    assert!(
        !state.renderer_restart_needed(),
        "the stored value is the running one"
    );

    let mut outbox = Vec::new();
    state.update(
        Message::Toggle(HARDWARE_ACCELERATION, false),
        &mut outbox,
        &mut Vec::new(),
    );
    assert!(state.renderer_restart_needed(), "the renderer would change");

    state.update(
        Message::Toggle(HARDWARE_ACCELERATION, true),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    // Back to the running value (the first write is still in flight: the switch is refused).
    assert!(state.renderer_restart_needed());
}

#[test]
fn other_switches_never_ask_for_a_restart() {
    let mut state = loaded(
        false,
        None,
        host(Ok(AutostartState::Disabled), true, &[], &[]),
    );
    for setting in [START_MINIMISED, MINIMISE_TO_TRAY, SPELL_CHECK] {
        state.update(
            Message::Toggle(setting, !setting.default),
            &mut Vec::new(),
            &mut Vec::new(),
        );
    }
    assert!(!state.renderer_restart_needed());
}

#[test]
fn nothing_is_asked_before_the_host_tells_the_running_renderer() {
    let state = State::new();
    assert!(!state.renderer_restart_needed());
}

#[test]
fn restart_now_asks_the_app_to_restart() {
    let mut state = State::new();
    let mut intents = Vec::new();
    state.update(Message::RestartNow, &mut Vec::new(), &mut intents);
    assert_eq!(intents, [Intent::RestartApp]);
}

#[test]
fn restart_note_shows_after_a_saved_proxy() {
    let mut state = with_proxy(None);
    let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
    let (request, _, _, _) = only_set(&outbox);
    assert!(!state.proxy.saved, "not saved before the core answers");

    state.on_event(&done(request));

    assert!(state.proxy.saved);
    assert!(state.proxy.write.is_none());
    assert_eq!(
        state.proxy.stored.as_deref(),
        Some("http://proxy.example.org:8080")
    );
}

#[test]
fn restart_note_hidden_after_a_refused_save() {
    let mut state = with_proxy(None);
    let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
    let (request, _, _, _) = only_set(&outbox);

    state.on_event(&refused(request));

    assert!(!state.proxy.saved);
    assert!(state.save_failed);
    assert_eq!(
        state.proxy.draft, "http://proxy.example.org:8080",
        "the text is kept"
    );
}

#[test]
fn restart_note_cleared_by_the_next_load() {
    let mut state = with_proxy(None);
    let outbox = save_typed(&mut state, "http://proxy.example.org:8080");
    let (request, _, _, _) = only_set(&outbox);
    state.on_event(&done(request));

    state.load(&mut Vec::new(), &mut Vec::new());

    assert!(!state.proxy.saved);
}

#[test]
fn stored_proxy_keeps_only_non_empty_strings() {
    assert_eq!(
        stored_proxy(Some(&json!("http://proxy.example.org"))),
        Some("http://proxy.example.org".to_owned())
    );
    assert_eq!(stored_proxy(Some(&json!(""))), None);
    assert_eq!(stored_proxy(Some(&json!(3))), None);
    assert_eq!(stored_proxy(None), None);
}
