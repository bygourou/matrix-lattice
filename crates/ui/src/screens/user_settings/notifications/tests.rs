use lattice_core::api::{Area, ErrorKind};

use super::*;

fn settings() -> AccountNotificationSettings {
    AccountNotificationSettings {
        direct_messages: NotifyMode::AllMessages,
        group_chats: NotifyMode::MentionsOnly,
        user_mentions: true,
        room_mentions: false,
        invites: true,
        calls: false,
        keywords: vec!["lattice".to_owned(), "release".to_owned()],
        email_addresses: vec!["alice@example.org".to_owned()],
    }
}

/// The single command of `out`.
fn only(out: &[Command]) -> &RoomsCmd {
    match out {
        [Command::Rooms(command)] => command,
        other => panic!("expected one rooms command, got {other:?}"),
    }
}

/// The request of the `GetNotificationSettings` in `out`, among the other commands.
fn get_request(out: &[Command]) -> RequestId {
    let found = out.iter().find_map(|command| match command {
        Command::Rooms(RoomsCmd::GetNotificationSettings { request }) => Some(*request),
        _ => None,
    });
    let Some(request) = found else {
        panic!("expected GetNotificationSettings in {out:?}");
    };
    request
}

/// The request of the `GetThreepids` in `out`, among the other commands.
fn threepids_request(out: &[Command]) -> RequestId {
    let found = out.iter().find_map(|command| match command {
        Command::Session(SessionCmd::GetThreepids { request }) => Some(*request),
        _ => None,
    });
    let Some(request) = found else {
        panic!("expected GetThreepids in {out:?}");
    };
    request
}

/// The request of the single change in `out`.
fn change_request(out: &[Command]) -> RequestId {
    match only(out) {
        RoomsCmd::SetDefaultNotifyMode { request, .. }
        | RoomsCmd::SetNotifyRule { request, .. }
        | RoomsCmd::AddKeyword { request, .. }
        | RoomsCmd::RemoveKeyword { request, .. }
        | RoomsCmd::SetEmailNotifications { request, .. } => *request,
        other => panic!("expected a change, got {other:?}"),
    }
}

/// A tab whose loads were answered with `settings()` and one address, `alice@example.org`.
fn loaded_state() -> State {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request,
            settings: settings(),
        }),
        &mut out,
    );
    let threepids = threepids_request(&out);
    state.on_event(
        &Event::Session(SessionEvt::Threepids {
            request: threepids,
            threepids: vec![email("alice@example.org")],
        }),
        &mut out,
    );
    state
}

fn email(address: &str) -> Threepid {
    Threepid {
        medium: ThreepidMedium::Email,
        address: address.to_owned(),
    }
}

/// The settings shown by a loaded tab.
fn shown(state: &State) -> &AccountNotificationSettings {
    match &state.status {
        Status::Loaded(settings) => settings,
        other => panic!("expected Loaded, got {other:?}"),
    }
}

fn rooms_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    }
}

#[test]
fn load_sends_get_settings() {
    let mut state = State::new();
    let mut out = Vec::new();

    state.load(&mut out);

    let request = get_request(&out);
    assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
}

#[test]
fn settings_answer_applied_only_for_pending_load() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);

    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request: RequestId::next(),
            settings: settings(),
        }),
        &mut out,
    );
    assert!(matches!(state.status, Status::Loading { .. }));

    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request,
            settings: settings(),
        }),
        &mut out,
    );
    assert_eq!(shown(&state), &settings());
}

#[test]
fn load_error_shows_failed() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    out.clear();

    state.on_event(&rooms_error(request), &mut out);

    assert!(matches!(state.status, Status::Failed));
    assert!(out.is_empty());
}

#[test]
fn retry_reloads() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    state.on_event(&rooms_error(get_request(&out)), &mut out);
    out.clear();

    state.update(Message::Retry, &mut out);

    let request = get_request(&out);
    assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
}

#[test]
fn default_mode_sends_set_default() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(
        Message::SetDefault(ChatCategory::GroupChats, NotifyMode::AllMessages),
        &mut out,
    );

    match only(&out) {
        RoomsCmd::SetDefaultNotifyMode { category, mode, .. } => {
            assert_eq!(*category, ChatCategory::GroupChats);
            assert_eq!(*mode, NotifyMode::AllMessages);
        }
        other => panic!("expected SetDefaultNotifyMode, got {other:?}"),
    }
    assert_eq!(shown(&state).group_chats, NotifyMode::AllMessages);
    assert_eq!(state.pending.len(), 1);
}

#[test]
fn same_default_mode_sends_nothing() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(
        Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::AllMessages),
        &mut out,
    );

    assert!(out.is_empty());
    assert!(state.pending.is_empty());
}

#[test]
fn rule_toggle_sends_set_rule() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(Message::SetRule(NotifyRule::RoomMentions, true), &mut out);

    match only(&out) {
        RoomsCmd::SetNotifyRule { rule, enabled, .. } => {
            assert_eq!(*rule, NotifyRule::RoomMentions);
            assert!(*enabled);
        }
        other => panic!("expected SetNotifyRule, got {other:?}"),
    }
    assert!(shown(&state).room_mentions);
}

#[test]
fn add_keyword_trims_and_sends() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::KeywordDraft("  hello  ".to_owned()), &mut out);

    state.update(Message::AddKeyword, &mut out);

    match only(&out) {
        RoomsCmd::AddKeyword { keyword, .. } => assert_eq!(keyword, "hello"),
        other => panic!("expected AddKeyword, got {other:?}"),
    }
    assert!(shown(&state).keywords.contains(&"hello".to_owned()));
    assert!(state.keyword_draft.is_empty());
}

#[test]
fn add_keyword_ignores_empty_and_duplicate() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(Message::KeywordDraft("   ".to_owned()), &mut out);
    state.update(Message::AddKeyword, &mut out);
    assert!(out.is_empty());

    state.update(Message::KeywordDraft("lattice".to_owned()), &mut out);
    state.update(Message::AddKeyword, &mut out);
    assert!(out.is_empty());
    assert_eq!(shown(&state).keywords.len(), 2);
    assert_eq!(state.keyword_draft, "lattice");

    // The match is case-sensitive: "Lattice" is another keyword.
    state.update(Message::KeywordDraft("Lattice".to_owned()), &mut out);
    state.update(Message::AddKeyword, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(shown(&state).keywords.len(), 3);
}

#[test]
fn remove_keyword_sends_and_removes() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(Message::RemoveKeyword("lattice".to_owned()), &mut out);

    match only(&out) {
        RoomsCmd::RemoveKeyword { keyword, .. } => assert_eq!(keyword, "lattice"),
        other => panic!("expected RemoveKeyword, got {other:?}"),
    }
    assert_eq!(shown(&state).keywords, ["release".to_owned()]);
}

#[test]
fn email_toggle_sends_set_email() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(
        Message::SetEmail("alice@example.org".to_owned(), false),
        &mut out,
    );

    match only(&out) {
        RoomsCmd::SetEmailNotifications { email, enabled, .. } => {
            assert_eq!(email, "alice@example.org");
            assert!(!*enabled);
        }
        other => panic!("expected SetEmailNotifications, got {other:?}"),
    }
    assert!(shown(&state).email_addresses.is_empty());
}

#[test]
fn error_on_change_rereads_settings() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    let change = change_request(&out);
    out.clear();

    state.on_event(&rooms_error(change), &mut out);

    let reread = get_request(&out);
    assert!(state.failed);
    assert!(
        shown(&state).calls,
        "the optimistic value is kept until the read answers"
    );
    assert!(matches!(state.status, Status::Loaded(_)));
    assert_eq!(state.reload, Some(reread));
}

#[test]
fn reread_answer_replaces_local_copy() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    let change = change_request(&out);
    out.clear();
    state.on_event(&rooms_error(change), &mut out);
    let reread = get_request(&out);
    let mut server = settings();
    server.calls = false;
    server.keywords = vec!["server".to_owned()];

    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request: reread,
            settings: server.clone(),
        }),
        &mut out,
    );

    assert_eq!(shown(&state), &server);
    assert!(state.pending.is_empty());
    assert!(state.reload.is_none());
    assert!(state.failed, "the error line stays until the next change");
}

#[test]
fn reread_error_shows_failed() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    let change = change_request(&out);
    out.clear();
    state.on_event(&rooms_error(change), &mut out);
    let reread = get_request(&out);
    out.clear();

    state.on_event(&rooms_error(reread), &mut out);

    assert!(matches!(state.status, Status::Failed));
    assert!(out.is_empty());
}

#[test]
fn new_change_clears_failed() {
    let (mut state, reread) = rereading_state();
    let mut out = Vec::new();
    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request: reread,
            settings: settings(),
        }),
        &mut out,
    );
    assert!(state.failed);

    state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);

    assert!(!state.failed);
}

#[test]
fn action_done_clears_pending() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    let change = change_request(&out);
    assert!(state.pending.contains(&change));
    out.clear();

    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: change }),
        &mut out,
    );

    assert!(state.pending.is_empty());
    assert!(out.is_empty());
}

#[test]
fn foreign_error_ignored() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    out.clear();

    state.on_event(&rooms_error(RequestId::next()), &mut out);
    state.on_event(
        &Event::Error {
            area: Area::Rooms,
            request: None,
            kind: ErrorKind::Network,
        },
        &mut out,
    );

    assert!(out.is_empty());
    assert!(!state.failed);
    assert!(matches!(state.status, Status::Loaded(_)));
    assert!(shown(&state).calls);
}

/// A tab whose change `Calls` failed, with the read after it still in flight.
fn rereading_state() -> (State, RequestId) {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(Message::SetRule(NotifyRule::Calls, true), &mut out);
    let change = change_request(&out);
    out.clear();
    state.on_event(&rooms_error(change), &mut out);
    let reread = get_request(&out);
    out.clear();
    (state, reread)
}

#[test]
fn change_blocked_while_rereading() {
    let (mut state, reread) = rereading_state();
    let mut out = Vec::new();

    state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);

    assert!(out.is_empty());
    assert!(shown(&state).invites, "the blocked change is not applied");

    let mut server = settings();
    server.calls = false;
    state.on_event(
        &Event::Rooms(RoomsEvt::NotificationSettings {
            request: reread,
            settings: server,
        }),
        &mut out,
    );
    assert!(state.editable());

    state.update(Message::SetRule(NotifyRule::Invites, false), &mut out);
    let change = change_request(&out);
    assert!(!shown(&state).invites);
    out.clear();

    state.on_event(&rooms_error(change), &mut out);

    let reread = get_request(&out);
    assert!(state.failed);
    assert_eq!(state.reload, Some(reread));
}

#[test]
fn add_keyword_blocked_while_rereading() {
    let (mut state, _reread) = rereading_state();
    let mut out = Vec::new();
    state.update(Message::KeywordDraft("hello".to_owned()), &mut out);

    state.update(Message::AddKeyword, &mut out);
    state.update(Message::RemoveKeyword("lattice".to_owned()), &mut out);

    assert!(out.is_empty());
    assert_eq!(shown(&state).keywords.len(), 2);
    assert_eq!(
        state.keyword_draft, "hello",
        "a blocked add keeps the field"
    );
}

#[test]
fn email_reenable_seen_address() {
    let mut state = loaded_state();
    let mut out = Vec::new();
    state.update(
        Message::SetEmail("alice@example.org".to_owned(), false),
        &mut out,
    );
    out.clear();

    state.update(
        Message::SetEmail("alice@example.org".to_owned(), true),
        &mut out,
    );

    match only(&out) {
        RoomsCmd::SetEmailNotifications { email, enabled, .. } => {
            assert_eq!(email, "alice@example.org");
            assert!(*enabled);
        }
        other => panic!("expected SetEmailNotifications, got {other:?}"),
    }
    assert_eq!(
        shown(&state).email_addresses,
        ["alice@example.org".to_owned()]
    );
}

#[test]
fn notifications_requests_threepids_on_open() {
    let mut state = State::new();
    let mut out = Vec::new();

    state.load(&mut out);

    let request = threepids_request(&out);
    assert!(matches!(state.emails, Emails::Loading(pending) if pending == request));
}

#[test]
fn notifications_lists_threepid_emails() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = threepids_request(&out);

    out.clear();
    state.on_event(
        &Event::Session(SessionEvt::Threepids {
            request,
            threepids: vec![email("alice@example.org"), email("alice@work.example")],
        }),
        &mut out,
    );

    assert!(matches!(
        &state.emails,
        Emails::Loaded(addresses)
            if addresses == &["alice@example.org".to_owned(), "alice@work.example".to_owned()]
    ));
    assert!(out.is_empty());
}

#[test]
fn notifications_ignores_msisdn() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = threepids_request(&out);
    let phone = Threepid {
        medium: ThreepidMedium::Msisdn,
        address: "33612345678".to_owned(),
    };

    state.on_event(
        &Event::Session(SessionEvt::Threepids {
            request,
            threepids: vec![phone, email("alice@example.org")],
        }),
        &mut out,
    );

    assert!(matches!(
        &state.emails,
        Emails::Loaded(addresses) if addresses == &["alice@example.org".to_owned()]
    ));
}

#[test]
fn threepids_error_keeps_section_without_email() {
    let mut state = State::new();
    let mut out = Vec::new();
    state.load(&mut out);
    let threepids = threepids_request(&out);
    out.clear();

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(threepids),
            kind: ErrorKind::Network,
        },
        &mut out,
    );

    assert!(matches!(state.emails, Emails::Failed));
    assert!(matches!(state.status, Status::Loading { .. }));
    assert!(out.is_empty());
}

#[test]
fn remove_unknown_keyword_sends_nothing() {
    let mut state = loaded_state();
    let mut out = Vec::new();

    state.update(Message::RemoveKeyword("nope".to_owned()), &mut out);

    assert!(out.is_empty());
    assert!(state.pending.is_empty());
    assert_eq!(shown(&state).keywords.len(), 2);
}

#[test]
fn mute_default_choosing_sends_only_changes() {
    let mut state = loaded_state();
    if let Status::Loaded(settings) = &mut state.status {
        settings.direct_messages = NotifyMode::Mute;
    }
    let mut out = Vec::new();

    state.update(
        Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::Mute),
        &mut out,
    );
    assert!(out.is_empty());

    state.update(
        Message::SetDefault(ChatCategory::DirectMessages, NotifyMode::AllMessages),
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(shown(&state).direct_messages, NotifyMode::AllMessages);
}
