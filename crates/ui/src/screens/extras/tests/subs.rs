use super::*;

pub(super) fn sub(id: u64, room: &str, word: &str, total: u32, new: u32) -> Subscription {
    Subscription {
        id,
        room: RoomId::from(room),
        room_name: format!("Room {id}"),
        word: SubscriptionWord(word.to_owned()),
        days: 7,
        total,
        new,
    }
}

pub(super) fn subscriptions_event(
    request: Option<RequestId>,
    subscriptions: Vec<Subscription>,
) -> Event {
    Event::Extras(ExtrasEvt::Subscriptions {
        request,
        subscriptions,
    })
}

/// A loaded state with the MessageSubscriptions feature on and no subscription yet.
pub(super) fn subscriptions_on() -> State {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::MessageSubscriptions]));
    state
}

/// The extras commands queued since the last call.
pub(super) fn queued(state: &mut State) -> Vec<ExtrasCmd> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Extras(command) => Some(command),
            _ => None,
        })
        .collect()
}

/// The request of the only queued command, which must be a subscriptions one.
pub(super) fn only_subscription_request(state: &mut State) -> RequestId {
    match queued(state).as_slice() {
        [command] => request_of(command),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

pub(super) fn request_of(command: &ExtrasCmd) -> RequestId {
    match command {
        ExtrasCmd::GetSubscriptions { request }
        | ExtrasCmd::AddSubscription { request, .. }
        | ExtrasCmd::RemoveSubscription { request, .. }
        | ExtrasCmd::MarkSubscriptionSeen { request, .. }
        | ExtrasCmd::GetSubscriptionMatches { request, .. } => *request,
        other => panic!("expected a subscriptions command, got {other:?}"),
    }
}

pub(super) fn subscription_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }
}

#[test]
fn older_subscriptions_answer_is_ignored_while_later_request_pending() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![
            sub(1, "!a:example.org", "rust", 1, 0),
            sub(2, "!b:example.org", "go", 1, 0),
        ],
    ));
    let _ = state.update(Message::RemoveSubscription(1));
    let first = only_subscription_request(&mut state);
    let _ = state.update(Message::RemoveSubscription(2));
    let second = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(
        Some(first),
        vec![
            sub(1, "!a:example.org", "rust", 1, 0),
            sub(2, "!b:example.org", "go", 1, 0),
        ],
    ));
    assert!(state.subscriptions().is_empty());
    state.on_event(&subscriptions_event(Some(second), Vec::new()));
    assert!(state.subscriptions().is_empty());
}

#[test]
fn push_without_request_waits_while_a_request_is_pending() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 1, 0)],
    ));
    let _ = state.update(Message::RemoveSubscription(1));
    let request = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 1, 0)],
    ));
    assert!(state.subscriptions().is_empty());
    state.on_event(&subscriptions_event(Some(request), Vec::new()));
    state.on_event(&subscriptions_event(
        None,
        vec![sub(2, "!b:example.org", "go", 1, 0)],
    ));
    assert_eq!(state.subscriptions().len(), 1);
}

#[test]
fn empty_push_applies_while_a_request_is_pending() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![
            sub(1, "!a:example.org", "rust", 1, 0),
            sub(2, "!b:example.org", "go", 1, 0),
        ],
    ));
    let _ = state.update(Message::RemoveSubscription(1));
    let _ = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(None, Vec::new()));
    assert!(state.subscriptions().is_empty());
}

#[test]
fn failed_remove_refetches_once_and_the_refetch_restores_the_list() {
    let mut state = subscriptions_on();
    let rows = vec![
        sub(1, "!a:example.org", "rust", 1, 0),
        sub(2, "!b:example.org", "go", 1, 0),
    ];
    state.on_event(&subscriptions_event(None, rows.clone()));
    let _ = state.update(Message::RemoveSubscription(1));
    let remove = only_subscription_request(&mut state);
    assert_eq!(state.subscriptions().len(), 1);
    state.on_event(&subscription_error(remove));
    let refetch = only_subscription_request(&mut state);
    assert!(state.remove_error);
    assert!(!state.subscription_error);
    state.on_event(&subscriptions_event(Some(refetch), rows));
    assert_eq!(state.subscriptions().len(), 2);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn failed_refetch_queues_no_more_requests() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 1, 0)],
    ));
    let _ = state.update(Message::RemoveSubscription(1));
    let remove = only_subscription_request(&mut state);
    state.on_event(&subscription_error(remove));
    let refetch = only_subscription_request(&mut state);
    state.on_event(&subscription_error(refetch));
    assert!(state.take_outbox().is_empty());
    assert!(state.subscription_error);
}

#[test]
fn remove_is_optimistic_and_queues_one_command() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![
            sub(1, "!a:example.org", "rust", 1, 0),
            sub(2, "!b:example.org", "go", 1, 0),
        ],
    ));
    let _ = state.update(Message::RemoveSubscription(1));
    assert_eq!(state.subscriptions().len(), 1);
    match queued(&mut state).as_slice() {
        [ExtrasCmd::RemoveSubscription { id: 1, .. }] => {}
        other => panic!("expected RemoveSubscription for 1, got {other:?}"),
    }
}

#[test]
fn click_queues_matches_and_mark_seen_and_opens_the_page() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    assert_eq!(state.overlay_page, OverlayPage::Subscription(1));
    assert_eq!(state.take_intents().len(), 1);
    match queued(&mut state).as_slice() {
        [
            ExtrasCmd::GetSubscriptionMatches { id: 1, .. },
            ExtrasCmd::MarkSubscriptionSeen { id: 1, .. },
        ] => {}
        other => panic!("expected matches then mark seen, got {other:?}"),
    }
}

#[test]
fn older_matches_answer_is_ignored_after_a_newer_read() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let first = match queued(&mut state).first() {
        Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
        other => panic!("expected matches read, got {other:?}"),
    };
    let _ = state.update(Message::OpenSubscription(1));
    let second = match queued(&mut state).first() {
        Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
        other => panic!("expected matches read, got {other:?}"),
    };
    let found = SubscriptionMatch {
        event: EventId::from("$event:example.org"),
        room: RoomId::from("!a:example.org"),
        sender: UserId::from("@someone:example.org"),
        sender_name: Some("Someone".to_owned()),
        body: "rust is nice".to_owned(),
        timestamp_ms: 1,
    };
    state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
        request: first,
        id: 1,
        matches: vec![found.clone()],
    }));
    assert!(state.subscription_matches.is_empty());
    state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
        request: second,
        id: 1,
        matches: vec![found],
    }));
    assert_eq!(state.subscription_matches.len(), 1);
}

#[test]
fn changed_total_of_the_open_subscription_reads_its_matches_again() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let mark = match queued(&mut state).last() {
        Some(ExtrasCmd::MarkSubscriptionSeen { request, .. }) => *request,
        other => panic!("expected mark seen last, got {other:?}"),
    };
    state.on_event(&subscriptions_event(
        Some(mark),
        vec![sub(1, "!a:example.org", "rust", 3, 0)],
    ));
    match queued(&mut state).as_slice() {
        [ExtrasCmd::GetSubscriptionMatches { id: 1, .. }] => {}
        other => panic!("expected one matches read, got {other:?}"),
    }
}

#[test]
fn add_validates_the_word_and_the_days_and_sends_nothing_when_invalid() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room.clone()));
    assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
    assert_eq!(state.add_days, SUBSCRIPTION_DEFAULT_DAYS.to_string());

    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "   ".into(),
    )));
    let _ = state.update(Message::SubmitSubscription);
    assert_eq!(state.add_note, Some(AddNote::InvalidWord));

    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "rust".into(),
    )));
    let _ = state.update(Message::SubscriptionDaysInput("3651".into()));
    let _ = state.update(Message::SubmitSubscription);
    assert_eq!(state.add_note, Some(AddNote::InvalidDays));
    assert!(queued(&mut state).is_empty());
}

#[test]
fn valid_add_sends_the_trimmed_word_and_the_days() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room.clone()));
    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "  Rust ".into(),
    )));
    let _ = state.update(Message::SubscriptionDaysInput("0".into()));
    let _ = state.update(Message::SubmitSubscription);
    match queued(&mut state).as_slice() {
        [
            ExtrasCmd::AddSubscription {
                room: sent_room,
                word,
                days: 0,
                ..
            },
        ] => {
            assert_eq!(sent_room, &room);
            assert_eq!(word.0, "Rust");
        }
        other => panic!("expected AddSubscription, got {other:?}"),
    }
}

#[test]
fn add_answer_opens_the_new_subscription() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room.clone()));
    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "Rust".into(),
    )));
    let _ = state.update(Message::SubmitSubscription);
    let add = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(
        Some(add),
        vec![sub(5, "!a:example.org", "rust", 0, 0)],
    ));
    assert_eq!(state.overlay_page, OverlayPage::Subscription(5));
    let kinds: Vec<ExtrasCmd> = queued(&mut state);
    assert!(matches!(
        kinds.as_slice(),
        [
            ExtrasCmd::GetSubscriptionMatches { id: 5, .. },
            ExtrasCmd::MarkSubscriptionSeen { id: 5, .. },
        ]
    ));
}

#[test]
fn add_answer_without_the_word_or_an_error_says_it_failed() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room));
    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "Rust".into(),
    )));
    let _ = state.update(Message::SubmitSubscription);
    let add = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(Some(add), Vec::new()));
    assert_eq!(state.add_note, Some(AddNote::Failed));
    assert!(matches!(
        state.overlay_page,
        OverlayPage::AddSubscription(_)
    ));

    let _ = state.update(Message::SubmitSubscription);
    let add = only_subscription_request(&mut state);
    state.on_event(&subscription_error(add));
    assert_eq!(state.add_note, Some(AddNote::Failed));
    assert!(!state.subscription_error);
}

#[test]
fn subscriptions_page_only_when_feature_on() {
    let mut state = State::default();
    state.on_event(&features(&[FeatureId::MessageSubscriptions]));
    assert!(
        state
            .settings_pages()
            .contains(&SettingsPage::Subscriptions)
    );
    state.on_event(&features(&[]));
    assert!(
        !state
            .settings_pages()
            .contains(&SettingsPage::Subscriptions)
    );
}

/// The request of the matches read at the head of the queue.
pub(super) fn matches_request(state: &mut State) -> RequestId {
    match queued(state).first() {
        Some(ExtrasCmd::GetSubscriptionMatches { request, .. }) => *request,
        other => panic!("expected matches read, got {other:?}"),
    }
}

/// The request of the mark seen at the tail of the queue.
pub(super) fn mark_request(state: &mut State) -> RequestId {
    match queued(state).last() {
        Some(ExtrasCmd::MarkSubscriptionSeen { request, .. }) => *request,
        other => panic!("expected mark seen last, got {other:?}"),
    }
}

#[test]
fn add_answer_after_the_dialog_closed_does_not_switch_the_page() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room.clone()));
    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "Rust".into(),
    )));
    let _ = state.update(Message::SubmitSubscription);
    let add = only_subscription_request(&mut state);
    state.overlay_closed();
    state.on_event(&subscriptions_event(
        Some(add),
        vec![sub(5, "!a:example.org", "rust", 0, 0)],
    ));
    assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
    assert!(state.subscription_add.is_none());
    assert!(queued(&mut state).is_empty());
}

#[test]
fn add_answer_of_an_earlier_submit_does_not_switch_the_page() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let _ = state.update(Message::OpenAddSubscription(room.clone()));
    let _ = state.update(Message::SubscriptionWordInput(SubscriptionWord(
        "rust".into(),
    )));
    let _ = state.update(Message::SubmitSubscription);
    let first = only_subscription_request(&mut state);
    let _ = state.update(Message::SubmitSubscription);
    let second = only_subscription_request(&mut state);
    state.on_event(&subscriptions_event(
        Some(first),
        vec![sub(5, "!a:example.org", "rust", 0, 0)],
    ));
    assert_eq!(state.overlay_page, OverlayPage::AddSubscription(room));
    assert!(state.subscription_add.is_some());
    state.on_event(&subscriptions_event(
        Some(second),
        vec![sub(6, "!a:example.org", "rust", 0, 0)],
    ));
    assert_eq!(state.overlay_page, OverlayPage::Subscription(6));
}

#[test]
fn only_the_latest_matches_read_failure_shows_the_matches_error() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let first = matches_request(&mut state);
    let _ = state.update(Message::OpenSubscription(1));
    let second = matches_request(&mut state);
    state.on_event(&subscription_error(first));
    assert!(!state.matches_error);
    assert_eq!(state.matches_latest, Some(second));
    state.on_event(&subscription_error(second));
    assert!(state.matches_error);
    assert!(state.matches_latest.is_none());
    assert!(!state.subscription_error);
    assert!(!state.remove_error);
}

#[test]
fn the_matches_are_loading_until_their_answer() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let request = matches_request(&mut state);
    assert!(state.matches_latest.is_some());
    state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
        request,
        id: 1,
        matches: Vec::new(),
    }));
    assert!(state.matches_latest.is_none());
    assert!(!state.matches_error);
}

#[test]
fn failed_mark_seen_shows_no_error_and_refetches_the_list_once() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let mark = mark_request(&mut state);
    state.on_event(&subscription_error(mark));
    assert!(!state.subscription_error);
    assert!(!state.remove_error);
    let _ = only_subscription_request(&mut state);
}

#[test]
fn a_new_count_change_of_the_open_subscription_reads_it_again_and_marks_it_seen() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 0)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let mark = mark_request(&mut state);
    state.on_event(&subscriptions_event(
        Some(mark),
        vec![sub(1, "!a:example.org", "rust", 2, 0)],
    ));
    let _ = queued(&mut state);
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 3)],
    ));
    match queued(&mut state).as_slice() {
        [
            ExtrasCmd::GetSubscriptionMatches { id: 1, .. },
            ExtrasCmd::MarkSubscriptionSeen { id: 1, .. },
        ] => {}
        other => panic!("expected matches read then mark seen, got {other:?}"),
    }
}

#[test]
fn logout_forgets_the_subscriptions_and_the_matches_in_flight() {
    let mut state = subscriptions_on();
    state.on_event(&subscriptions_event(
        None,
        vec![sub(1, "!a:example.org", "rust", 2, 2)],
    ));
    let _ = state.update(Message::OpenSubscription(1));
    let request = matches_request(&mut state);
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert!(state.subscriptions().is_empty());
    assert!(state.subscription_matches.is_empty());
    assert!(state.subscription_latest.is_none());
    assert!(state.matches_latest.is_none());
    assert!(!state.matches_error);
    assert!(state.subscription_add.is_none());
    state.on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
        request,
        id: 1,
        matches: vec![SubscriptionMatch {
            event: EventId::from("$event:example.org"),
            room: RoomId::from("!a:example.org"),
            sender: UserId::from("@someone:example.org"),
            sender_name: None,
            body: "rust".to_owned(),
            timestamp_ms: 1,
        }],
    }));
    assert!(state.subscription_matches.is_empty());
}

#[test]
fn jump_to_match_asks_to_open_the_room_at_the_event() {
    let mut state = subscriptions_on();
    let room = RoomId::from("!a:example.org");
    let event = EventId::from("$event:example.org");
    let _ = state.update(Message::JumpToMatch(room.clone(), event.clone()));
    match state.take_intents().as_slice() {
        [
            Intent::JumpToEvent {
                room: sent_room,
                event: sent_event,
            },
        ] => {
            assert_eq!(sent_room, &room);
            assert_eq!(sent_event, &event);
        }
        other => panic!("expected JumpToEvent, got {other:?}"),
    }
}

#[test]
fn the_word_limit_counts_characters_not_bytes() {
    let longest = "a".repeat(100);
    assert_eq!(read_word(&longest), Some(longest.clone()));
    assert_eq!(read_word(&"a".repeat(101)), None);
    // One emoji is one character, however many bytes it takes.
    let crabs = "\u{1F980}".repeat(100);
    assert_eq!(read_word(&crabs), Some(crabs.clone()));
    assert_eq!(read_word(&"\u{1F980}".repeat(101)), None);
    assert_eq!(read_word("   "), None);
    assert_eq!(read_word("  rust  "), Some("rust".to_owned()));
}

#[test]
fn the_look_back_is_a_whole_number_of_days_up_to_the_maximum() {
    assert_eq!(read_days("0"), Some(0));
    assert_eq!(read_days(" 3650 "), Some(3650));
    assert_eq!(read_days("3651"), None);
    assert_eq!(read_days("seven"), None);
    assert_eq!(read_days("7.5"), None);
    assert_eq!(read_days("-1"), None);
    assert_eq!(read_days(""), None);
}
