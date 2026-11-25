use super::*;

pub(super) fn deleted_msg(room: &str, event: &str, body: &str) -> DeletedMessage {
    DeletedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        sender: UserId::from("@someone:example.org"),
        body: body.to_owned(),
        formatted_body: None,
        ts_ms: 1_700_000_000_000,
    }
}

pub(super) fn deleted_event(request: Option<RequestId>, messages: Vec<DeletedMessage>) -> Event {
    Event::Extras(ExtrasEvt::DeletedMessages { request, messages })
}

pub(super) fn logger_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }
}

/// The single queued extras command.
pub(super) fn only_logger(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

/// A loaded state whose message log holds `$a` and `$b` in `!a:example.org`.
pub(super) fn logger_loaded() -> State {
    let mut state = loaded();
    state.on_event(&deleted_event(
        None,
        vec![
            deleted_msg("!a:example.org", "$a", "A"),
            deleted_msg("!a:example.org", "$b", "B"),
        ],
    ));
    state
}

pub(super) fn is_deleted(state: &State, event: &str) -> bool {
    state
        .deleted_message(&RoomId::from("!a:example.org"), &EventId::from(event))
        .is_some()
}

#[test]
fn older_deleted_answer_is_ignored_while_later_request_pending() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    let first = match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { request, .. } => request,
        other => panic!("expected DismissDeleted, got {other:?}"),
    };
    let _ = state.update(Message::DismissDeleted(EventId::from("$b")));
    let second = match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { request, .. } => request,
        other => panic!("expected DismissDeleted, got {other:?}"),
    };
    state.on_event(&deleted_event(
        Some(first),
        vec![deleted_msg("!a:example.org", "$b", "B")],
    ));
    assert!(!is_deleted(&state, "$b"));
    state.on_event(&deleted_event(Some(second), vec![]));
    assert!(!is_deleted(&state, "$b"));
}

#[test]
fn deleted_push_ignored_while_pending_applied_when_idle() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    let request = match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { request, .. } => request,
        other => panic!("expected DismissDeleted, got {other:?}"),
    };
    state.on_event(&deleted_event(
        None,
        vec![deleted_msg("!a:example.org", "$c", "C")],
    ));
    assert!(!is_deleted(&state, "$c"));
    state.on_event(&deleted_event(
        Some(request),
        vec![deleted_msg("!a:example.org", "$b", "B")],
    ));
    assert!(is_deleted(&state, "$b"));
    state.on_event(&deleted_event(
        None,
        vec![deleted_msg("!a:example.org", "$c", "C")],
    ));
    assert!(is_deleted(&state, "$c"));
    assert!(!is_deleted(&state, "$b"));
}

#[test]
fn empty_deleted_push_applies_while_pending() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    let _ = state.take_outbox();
    state.on_event(&deleted_event(None, vec![]));
    assert!(!is_deleted(&state, "$b"));
}

#[test]
fn dismiss_is_optimistic_and_queues_command() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    assert!(!is_deleted(&state, "$a"));
    assert!(is_deleted(&state, "$b"));
    match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { event, .. } => assert_eq!(event, EventId::from("$a")),
        other => panic!("expected DismissDeleted, got {other:?}"),
    }
}

#[test]
fn error_on_latest_dismiss_queues_one_refetch() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    let request = match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { request, .. } => request,
        other => panic!("expected DismissDeleted, got {other:?}"),
    };
    state.on_event(&logger_error(request));
    assert!(state.deleted_error);
    let refetch = match only_logger(&mut state) {
        ExtrasCmd::GetDeletedMessages { request } => request,
        other => panic!("expected GetDeletedMessages, got {other:?}"),
    };
    // A failing refetch queues nothing more.
    state.on_event(&logger_error(refetch));
    assert!(state.deleted_error);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn clear_log_needs_a_second_confirm() {
    let mut state = logger_loaded();
    let _ = state.update(Message::ConfirmClearLog);
    assert!(state.take_outbox().is_empty());
    assert!(is_deleted(&state, "$a"));
    let _ = state.update(Message::AskClearLog);
    let _ = state.update(Message::ConfirmClearLog);
    assert!(matches!(
        only_logger(&mut state),
        ExtrasCmd::ClearMessageLog { .. }
    ));
    assert!(!is_deleted(&state, "$a"));
    assert!(!is_deleted(&state, "$b"));
}

#[test]
fn cancel_clear_log_keeps_the_log_and_closes_the_confirm() {
    let mut state = logger_loaded();
    let _ = state.update(Message::AskClearLog);
    let _ = state.update(Message::CancelClearLog);
    assert!(!state.clear_confirming);
    assert!(state.take_outbox().is_empty());
    assert!(is_deleted(&state, "$a"));

    // The next press asks again instead of clearing.
    let _ = state.update(Message::ConfirmClearLog);
    assert!(state.take_outbox().is_empty());
    assert!(is_deleted(&state, "$a"));
}

#[test]
fn leaving_the_page_cancels_clear_log() {
    let mut state = logger_loaded();
    let _ = state.update(Message::AskClearLog);
    let _ = state.update(Message::SelectPage(SettingsPage::Features));
    let _ = state.update(Message::ConfirmClearLog);
    assert!(state.take_outbox().is_empty());
    assert!(is_deleted(&state, "$a"));
}

#[test]
fn live_deleted_event_joins_the_map() {
    let mut state = loaded();
    state.on_event(&Event::Extras(ExtrasEvt::Deleted {
        request: None,
        message: deleted_msg("!a:example.org", "$a", "A"),
    }));
    assert!(is_deleted(&state, "$a"));
    assert!(
        state
            .deleted_message(&RoomId::from("!other:example.org"), &EventId::from("$a"))
            .is_none()
    );
}

#[test]
fn logout_clears_the_log_and_the_limits() {
    let mut state = logger_loaded();
    let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    let request = match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits { request, .. } => request,
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    };
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert!(!is_deleted(&state, "$a"));
    assert_eq!(state.logger_limits, LogLimits::default());
    assert_eq!(state.entries_input, "2000");
    assert_eq!(state.body_input, "5000");
    // The answer in flight is no longer the latest.
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: Some(request),
        max_entries: 300,
        max_body: 5000,
    }));
    assert_eq!(state.logger_limits, LogLimits::default());
}

#[test]
fn limits_are_clamped_and_sent_with_a_note() {
    let mut state = loaded();
    let _ = state.update(Message::LoggerEntriesInput("50".to_owned()));
    let _ = state.update(Message::LoggerBodyInput("99999".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    assert_eq!(state.limit_note, Some(LimitNote::Clamped));
    match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits {
            max_entries,
            max_body,
            ..
        } => assert_eq!(
            (max_entries, max_body),
            (LOGGER_LIMIT_MIN, LOGGER_LIMIT_MAX)
        ),
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    }
    assert_eq!(state.entries_input, "100");
    assert_eq!(state.body_input, "20000");
}

#[test]
fn limits_that_are_not_numbers_send_nothing() {
    let mut state = loaded();
    let _ = state.update(Message::LoggerEntriesInput("many".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    assert_eq!(state.limit_note, Some(LimitNote::Invalid));
    assert!(state.take_outbox().is_empty());
    assert_eq!(state.logger_limits, LogLimits::default());
}

#[test]
fn older_limits_answer_is_ignored_while_later_request_pending() {
    let mut state = loaded();
    let _ = state.update(Message::LoggerEntriesInput("500".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    let first = match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits { request, .. } => request,
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    };
    let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    let second = match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits { request, .. } => request,
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: Some(first),
        max_entries: 500,
        max_body: 5000,
    }));
    assert_eq!(state.logger_limits.max_entries, 300);
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: Some(second),
        max_entries: 350,
        max_body: 5000,
    }));
    assert_eq!(state.logger_limits.max_entries, 350);
}

#[test]
fn error_on_latest_limits_change_queues_one_refetch() {
    let mut state = loaded();
    let _ = state.update(Message::ApplyLoggerLimits);
    let request = match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits { request, .. } => request,
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    };
    state.on_event(&logger_error(request));
    assert!(state.limits_error);
    let refetch = match only_logger(&mut state) {
        ExtrasCmd::GetLoggerLimits { request } => request,
        other => panic!("expected GetLoggerLimits, got {other:?}"),
    };
    state.on_event(&logger_error(refetch));
    assert!(state.limits_error);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn limits_push_applies_only_when_idle() {
    let mut state = loaded();
    let _ = state.update(Message::ApplyLoggerLimits);
    let _ = state.take_outbox();
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: None,
        max_entries: 700,
        max_body: 700,
    }));
    assert_eq!(state.logger_limits, LogLimits::default());
}

#[test]
fn read_limit_clamps_and_rejects_what_is_not_a_number() {
    assert_eq!(read_limit(" 250 "), Some((250, false)));
    assert_eq!(read_limit("20000"), Some((20_000, false)));
    assert_eq!(read_limit("0"), Some((100, true)));
    assert_eq!(read_limit("-3"), Some((100, true)));
    assert_eq!(read_limit("30000"), Some((20_000, true)));
    assert_eq!(read_limit("12a"), None);
    assert_eq!(read_limit(""), None);
}

#[test]
fn read_limit_takes_an_optional_sign_and_ascii_digits_only() {
    assert_eq!(read_limit("+250"), Some((250, false)));
    assert_eq!(read_limit("-0"), Some((LOGGER_LIMIT_MIN, true)));
    assert_eq!(read_limit("+"), None);
    assert_eq!(read_limit("-"), None);
    assert_eq!(read_limit("--5"), None);
    assert_eq!(read_limit("1 000"), None);
    assert_eq!(read_limit("1.5"), None);
    assert_eq!(read_limit("1_000"), None);
    assert_eq!(read_limit("\u{661}\u{662}"), None);
}

#[test]
fn read_limit_clamps_a_number_too_large_to_read_by_its_sign() {
    let forty = "9".repeat(40);
    assert_eq!(read_limit(&forty), Some((LOGGER_LIMIT_MAX, true)));
    assert_eq!(
        read_limit(&format!("+{forty}")),
        Some((LOGGER_LIMIT_MAX, true))
    );
    assert_eq!(
        read_limit(&format!("-{forty}")),
        Some((LOGGER_LIMIT_MIN, true))
    );
}

#[test]
fn typed_fields_survive_the_answer_to_an_apply() {
    let mut state = loaded();
    let _ = state.update(Message::LoggerBodyInput("6000".to_owned()));
    let _ = state.update(Message::ApplyLoggerLimits);
    let request = match only_logger(&mut state) {
        ExtrasCmd::SetLoggerLimits { request, .. } => request,
        other => panic!("expected SetLoggerLimits, got {other:?}"),
    };
    let _ = state.update(Message::LoggerBodyInput("7000".to_owned()));
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: Some(request),
        max_entries: 2000,
        max_body: 6000,
    }));
    assert_eq!(state.logger_limits.max_body, 6000);
    assert_eq!(state.body_input, "7000");
}

#[test]
fn limits_push_leaves_the_typed_fields_alone() {
    let mut state = loaded();
    let _ = state.update(Message::LoggerEntriesInput("300".to_owned()));
    state.on_event(&Event::Extras(ExtrasEvt::LoggerLimits {
        request: None,
        max_entries: 700,
        max_body: 5000,
    }));
    assert_eq!(state.logger_limits.max_entries, 700);
    assert_eq!(state.entries_input, "300");
}

#[test]
fn failed_clear_shows_its_own_error_and_refetch_restores_the_log() {
    let mut state = logger_loaded();
    let _ = state.update(Message::AskClearLog);
    let _ = state.update(Message::ConfirmClearLog);
    let clear = match only_logger(&mut state) {
        ExtrasCmd::ClearMessageLog { request } => request,
        other => panic!("expected ClearMessageLog, got {other:?}"),
    };
    assert!(!is_deleted(&state, "$a"));
    state.on_event(&logger_error(clear));
    assert!(state.clear_failed);
    assert!(!state.deleted_error);
    let refetch = match only_logger(&mut state) {
        ExtrasCmd::GetDeletedMessages { request } => request,
        other => panic!("expected GetDeletedMessages, got {other:?}"),
    };
    state.on_event(&deleted_event(
        Some(refetch),
        vec![
            deleted_msg("!a:example.org", "$a", "A"),
            deleted_msg("!a:example.org", "$b", "B"),
        ],
    ));
    assert!(is_deleted(&state, "$a"));
    assert!(is_deleted(&state, "$b"));
    assert!(state.clear_failed);
}

#[test]
fn failed_dismiss_shows_the_update_error_and_refetch_restores_the_entry() {
    let mut state = logger_loaded();
    let _ = state.update(Message::DismissDeleted(EventId::from("$a")));
    let request = match only_logger(&mut state) {
        ExtrasCmd::DismissDeleted { request, .. } => request,
        other => panic!("expected DismissDeleted, got {other:?}"),
    };
    state.on_event(&logger_error(request));
    assert!(state.deleted_error);
    assert!(!state.clear_failed);
    let refetch = match only_logger(&mut state) {
        ExtrasCmd::GetDeletedMessages { request } => request,
        other => panic!("expected GetDeletedMessages, got {other:?}"),
    };
    state.on_event(&deleted_event(
        Some(refetch),
        vec![
            deleted_msg("!a:example.org", "$a", "A"),
            deleted_msg("!a:example.org", "$b", "B"),
        ],
    ));
    assert!(is_deleted(&state, "$a"));
}

#[test]
fn live_deleted_while_clear_is_pending_joins_until_the_clear_answer() {
    let mut state = logger_loaded();
    let _ = state.update(Message::AskClearLog);
    let _ = state.update(Message::ConfirmClearLog);
    let clear = match only_logger(&mut state) {
        ExtrasCmd::ClearMessageLog { request } => request,
        other => panic!("expected ClearMessageLog, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::Deleted {
        request: None,
        message: deleted_msg("!a:example.org", "$c", "C"),
    }));
    assert!(is_deleted(&state, "$c"));
    state.on_event(&deleted_event(Some(clear), vec![]));
    assert!(!is_deleted(&state, "$c"));
}

#[test]
fn closing_the_dialog_cancels_clear_log() {
    let mut state = logger_loaded();
    let _ = state.update(Message::AskClearLog);
    state.overlay_closed();
    let _ = state.update(Message::ConfirmClearLog);
    assert!(state.take_outbox().is_empty());
    assert!(is_deleted(&state, "$a"));
}

#[test]
fn turning_the_logger_off_on_its_page_cancels_clear_log() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::MessageLogger]));
    let _ = state.update(Message::SelectPage(SettingsPage::MessageLogger));
    let _ = state.update(Message::AskClearLog);
    state.on_event(&features(&[]));
    assert_eq!(state.page, SettingsPage::Features);
    assert!(!state.clear_confirming);
}

#[test]
fn message_logger_page_only_when_feature_on() {
    let mut state = State::default();
    state.on_event(&features(&[FeatureId::MessageLogger]));
    assert!(
        state
            .settings_pages()
            .contains(&SettingsPage::MessageLogger)
    );
    state.on_event(&features(&[]));
    assert!(
        !state
            .settings_pages()
            .contains(&SettingsPage::MessageLogger)
    );
}
