use super::*;

fn settings() -> AutocorrectSettings {
    AutocorrectSettings {
        server_url: ServerUrl("http://127.0.0.1:8091".to_owned()),
        language: "auto".to_owned(),
        username: Username(String::new()),
        native_spellcheck_off: false,
        has_api_key: false,
        ignored: Vec::new(),
        disabled_rules: Vec::new(),
    }
}

/// A state whose settings are read: the composers are checked.
fn loaded() -> State {
    State {
        settings: Some(settings()),
        ..State::default()
    }
}

fn found(start: usize, end: usize, kind: AutocorrectKind, rule: &str) -> AutocorrectMatch {
    AutocorrectMatch {
        start,
        end,
        kind,
        rule: rule.to_owned(),
        message: format!("message for {rule}"),
        replacements: vec!["the".to_owned(), "they".to_owned()],
    }
}

/// Gives `text` to the composer `slot` and runs its pause: returns the check's request, if
/// the check was sent.
fn check(state: &mut State, slot: ComposerSlot, text: &str) -> Option<RequestId> {
    let _ = state.composer_text(slot, text.to_owned());
    let generation = match slot {
        ComposerSlot::Room => state.room.generation,
        ComposerSlot::Thread => state.thread.generation,
    };
    state.check_due(slot, generation);
    state
        .take_outbox()
        .into_iter()
        .find_map(|command| match command {
            Command::Extras(ExtrasCmd::CheckText { request, .. }) => Some(request),
            _ => None,
        })
}

#[test]
fn a_text_too_short_is_not_sent_and_clears_the_decorations() {
    let mut state = loaded();
    assert!(check(&mut state, ComposerSlot::Room, "ab").is_none());
    let paints = state.take_paints();
    assert_eq!(paints.len(), 1);
    assert!(paints[0].items.is_empty());
}

#[test]
fn spelling_is_a_red_squiggle_and_grammar_a_blue_underline() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    state.take_paints();
    state.on_matches(
        request,
        vec![
            found(0, 3, AutocorrectKind::Spelling, "MORFOLOGIK"),
            found(4, 7, AutocorrectKind::Grammar, "AGREEMENT"),
        ],
    );
    let paints = state.take_paints();
    assert_eq!(paints.len(), 1);
    assert_eq!(paints[0].slot, ComposerSlot::Room);
    assert_eq!(paints[0].text.0, "teh cat is");
    let items = &paints[0].items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, 0);
    assert_eq!(items[0].range, 0..3);
    assert_eq!(items[0].severity, Severity::Error);
    assert_eq!(items[0].stroke, Stroke::Squiggly);
    assert_eq!(items[1].id, 1);
    assert_eq!(items[1].severity, Severity::Info);
    assert_eq!(items[1].stroke, Stroke::Solid);
}

#[test]
fn an_answer_to_an_older_check_is_ignored() {
    let mut state = loaded();
    let old = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    let _ = check(&mut state, ComposerSlot::Room, "teh dog is").expect("sent");
    state.take_paints();
    state.on_matches(old, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
    assert!(state.take_paints().is_empty());
}

#[test]
fn the_popover_needs_the_checked_text() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
    assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_some());
    assert!(
        state
            .popover(ComposerSlot::Room, 0, "teh cat was")
            .is_none()
    );
    assert!(state.popover(ComposerSlot::Room, 5, "teh cat is").is_none());
}

#[test]
fn ignore_drops_the_matches_of_the_rule_on_that_text() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    state.on_matches(
        request,
        vec![
            found(0, 3, AutocorrectKind::Spelling, "X"),
            found(4, 7, AutocorrectKind::Grammar, "Y"),
        ],
    );
    state.take_paints();
    let _ = state.update(Message::IgnoreMatch {
        rule: "X".to_owned(),
        text: ComposerText("teh".to_owned()),
    });
    let paints = state.take_paints();
    assert_eq!(paints.len(), 1);
    assert_eq!(paints[0].items.len(), 1);
    assert_eq!(paints[0].items[0].range, 4..7);
}

#[test]
fn a_failed_check_shows_the_hint_and_keeps_the_decorations() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Thread, "teh cat is").expect("sent");
    state.on_error(request, &ErrorKind::Other("HTTP status 500".to_owned()));
    assert!(state.check_failed());
    assert!(!state.action_error);
    assert!(state.take_paints().is_empty());
    assert!(!state.awaits(request));
}

#[test]
fn matches_of_the_next_check_clear_the_failed_hint() {
    let mut state = loaded();
    let failed = check(&mut state, ComposerSlot::Room, "teh cat").expect("sent");
    state.on_error(failed, &ErrorKind::Network);
    assert!(state.check_failed());
    let next = check(&mut state, ComposerSlot::Room, "teh cats").expect("sent");
    state.on_matches(
        next,
        vec![found(0, 3, AutocorrectKind::Spelling, "MORFOLOGIK")],
    );
    assert!(!state.check_failed());
}

#[test]
fn feature_off_clears_both_composers() {
    let mut state = State::default();
    state.feature_changed(false);
    let paints = state.take_paints();
    assert_eq!(paints.len(), 2);
    assert!(paints.iter().all(|paint| paint.items.is_empty()));
}

#[test]
fn feature_on_reads_the_settings_once() {
    let mut state = State::default();
    state.feature_changed(true);
    state.feature_changed(true);
    let reads = state
        .take_outbox()
        .into_iter()
        .filter(|command| {
            matches!(
                command,
                Command::Extras(ExtrasCmd::GetAutocorrectSettings { .. })
            )
        })
        .count();
    assert_eq!(reads, 1);
}

#[test]
fn an_invalid_setting_is_told_apart_from_a_failed_save() {
    let mut state = State {
        settings_latest: Some(RequestId::next()),
        ..State::default()
    };
    let request = state.queue_settings(|request| ExtrasCmd::SetAutocorrectSettings {
        request,
        server_url: ServerUrl("nope".to_owned()),
        language: "xx".to_owned(),
        username: Username(String::new()),
        native_spellcheck_off: false,
    });
    state.save_request = Some(request);
    state.on_error(
        request,
        &ErrorKind::Other("invalid autocorrect setting: server".to_owned()),
    );
    assert_eq!(state.save_note, Some(SaveNote::Invalid));
}

#[test]
fn settings_answers_apply_only_when_latest() {
    let mut state = State::default();
    state.read_settings();
    let stale = state.settings_latest.expect("read queued");
    let _ = state.update(Message::Save);
    let latest = state.settings_latest.expect("save queued");
    state.on_settings(stale, &settings());
    assert!(state.settings().is_none());
    state.on_settings(latest, &settings());
    assert!(state.settings().is_some());
}

#[test]
fn a_key_answer_clears_the_key_field() {
    let mut state = State::default();
    state.read_settings();
    let _ = state.update(Message::KeyInput(Secret("secret-key".to_owned())));
    let _ = state.update(Message::SaveKey);
    let request = state.key_request.expect("key queued");
    state.on_settings(request, &settings());
    assert!(state.key.is_none());
    assert!(state.key_request.is_none());
}

#[test]
fn a_stale_pause_sends_nothing() {
    let mut state = loaded();
    let _ = state.composer_text(ComposerSlot::Room, "teh cat is".to_owned());
    let old = state.room.generation;
    let _ = state.composer_text(ComposerSlot::Room, "teh cat was".to_owned());
    state.check_due(ComposerSlot::Room, old);
    assert!(state.take_outbox().is_empty());
    let current = state.room.generation;
    state.check_due(ComposerSlot::Room, current);
    assert_eq!(state.take_outbox().len(), 1);
}

#[test]
fn nothing_is_checked_before_the_settings_are_read() {
    let mut state = State::default();
    assert!(!state.wants_text(ComposerSlot::Room));
    let _ = state.composer_text(ComposerSlot::Room, "teh cat is".to_owned());
    state.check_due(ComposerSlot::Room, state.room.generation);
    assert!(state.take_outbox().is_empty());
    assert!(state.take_paints().is_empty());
    // The read is answered: the composers now ask for their text, which is then checked.
    state.read_settings();
    let read = state.settings_latest.expect("read queued");
    state.take_outbox();
    state.on_settings(read, &settings());
    assert!(state.wants_text(ComposerSlot::Room));
    assert!(check(&mut state, ComposerSlot::Room, "teh cat is").is_some());
}

#[test]
fn an_answer_after_the_text_changed_is_dropped() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    let _ = state.composer_text(ComposerSlot::Room, "ab".to_owned());
    state.take_paints();
    state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
    assert!(state.take_paints().is_empty());
    assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_none());
}

#[test]
fn a_switch_to_another_draft_forgets_the_old_matches() {
    let mut state = loaded();
    let request = check(&mut state, ComposerSlot::Room, "teh cat is").expect("sent");
    state.on_matches(request, vec![found(0, 3, AutocorrectKind::Spelling, "X")]);
    state.take_paints();
    // The draft of the room switched to is empty: its slot is reset and its marks cleared.
    let _ = state.composer_text(ComposerSlot::Room, String::new());
    let paints = state.take_paints();
    assert_eq!(paints.len(), 1);
    assert!(paints[0].items.is_empty());
    assert!(state.popover(ComposerSlot::Room, 0, "teh cat is").is_none());
}

#[test]
fn feature_off_sends_nothing_to_the_core() {
    let mut state = loaded();
    state.feature_changed(false);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn a_blank_key_is_not_saved_and_the_stored_one_stays() {
    let mut state = loaded();
    let _ = state.update(Message::KeyInput(Secret(String::new())));
    let _ = state.update(Message::SaveKey);
    assert!(state.take_outbox().is_empty());
    assert!(state.key_request.is_none());
}

#[test]
fn save_and_key_changes_wait_for_their_answer() {
    let mut state = loaded();
    let _ = state.update(Message::Save);
    let _ = state.update(Message::Save);
    let _ = state.update(Message::KeyInput(Secret("key".to_owned())));
    let _ = state.update(Message::SaveKey);
    let _ = state.update(Message::SaveKey);
    let _ = state.update(Message::RemoveKey);
    // One form save and one key save: the repeats were not queued.
    assert_eq!(state.take_outbox().len(), 2);
}

#[test]
fn debug_shows_lengths_not_the_typed_values() {
    let typed = [
        "https://secret-server.example",
        "fr-secret",
        "marc-secret",
        "hunter2-secret",
        "teh-secret",
    ];
    let messages = [
        Message::ServerInput(typed[0].to_owned()),
        Message::LanguageInput(typed[1].to_owned()),
        Message::UsernameInput(typed[2].to_owned()),
        Message::KeyInput(Secret(typed[3].to_owned())),
        Message::IgnoreMatch {
            rule: "X".to_owned(),
            text: ComposerText(typed[4].to_owned()),
        },
    ];
    let mut state = State::default();
    for message in &messages {
        let _ = state.update(message.clone());
    }
    let mut shown = format!("{state:?}");
    for message in &messages {
        shown.push_str(&format!("{message:?}"));
    }
    for value in typed {
        assert!(!shown.contains(value), "a typed value is logged");
    }
    assert!(shown.contains("server_len"));
    assert!(shown.contains("key_len"));
}
