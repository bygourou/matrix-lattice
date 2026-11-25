use super::*;

pub(super) fn saved(
    room: &str,
    event: &str,
    sender: &str,
    room_name: &str,
    body: &str,
) -> SavedMessage {
    SavedMessage {
        room: RoomId::from(room),
        event: EventId::from(event),
        room_name: room_name.to_owned(),
        sender: UserId::from("@someone:example.org"),
        sender_name: sender.to_owned(),
        sender_avatar: None,
        ts_ms: 1_700_000_000_000,
        body: body.to_owned(),
        formatted_body: None,
        saved_at_ms: 1_700_000_100_000,
    }
}

pub(super) fn saved_event(request: Option<RequestId>, messages: Vec<SavedMessage>) -> Event {
    Event::Extras(ExtrasEvt::SavedMessages { request, messages })
}

/// The single queued extras command, a saved messages one.
pub(super) fn only_saved(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

#[test]
fn save_queues_command_and_answer_fills_list() {
    let mut state = loaded();
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    let request = match only_saved(&mut state) {
        ExtrasCmd::SaveMessage {
            request,
            room,
            event,
        } => {
            assert_eq!(
                (room, event),
                (RoomId::from("!a:example.org"), EventId::from("$one"))
            );
            request
        }
        other => panic!("expected SaveMessage, got {other:?}"),
    };
    assert!(!state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
    state.on_event(&saved_event(
        Some(request),
        vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
    ));
    assert!(state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
}

#[test]
fn remove_is_optimistic_and_queues_command() {
    let mut state = loaded();
    state.on_event(&saved_event(
        None,
        vec![
            saved("!a:example.org", "$one", "Alice", "A", "Hello"),
            saved("!a:example.org", "$two", "Bob", "A", "World"),
        ],
    ));
    let _ = state.update(Message::RemoveSavedMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    assert!(!state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$one")));
    assert!(state.is_message_saved(&RoomId::from("!a:example.org"), &EventId::from("$two")));
    match only_saved(&mut state) {
        ExtrasCmd::RemoveSavedMessage { room, event, .. } => {
            assert_eq!(
                (room, event),
                (RoomId::from("!a:example.org"), EventId::from("$one"))
            );
        }
        other => panic!("expected RemoveSavedMessage, got {other:?}"),
    }
}

#[test]
fn older_saved_answer_is_ignored_while_later_request_pending() {
    let mut state = loaded();
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    let first = match only_saved(&mut state) {
        ExtrasCmd::SaveMessage { request, .. } => request,
        other => panic!("expected SaveMessage, got {other:?}"),
    };
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$two"),
    ));
    let _ = only_saved(&mut state);
    state.on_event(&saved_event(
        Some(first),
        vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
    ));
    assert!(state.saved_messages.is_empty());
}

#[test]
fn saved_push_ignored_while_pending_applied_when_idle_and_when_empty() {
    let mut state = loaded();
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    let request = match only_saved(&mut state) {
        ExtrasCmd::SaveMessage { request, .. } => request,
        other => panic!("expected SaveMessage, got {other:?}"),
    };
    state.on_event(&saved_event(
        None,
        vec![saved("!b:example.org", "$b", "Bob", "B", "Pushed")],
    ));
    assert!(state.saved_messages.is_empty());

    state.on_event(&saved_event(
        Some(request),
        vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
    ));
    state.on_event(&saved_event(
        None,
        vec![saved("!b:example.org", "$b", "Bob", "B", "Pushed")],
    ));
    assert_eq!(state.saved_messages.len(), 1);
    assert!(state.is_message_saved(&RoomId::from("!b:example.org"), &EventId::from("$b")));
}

#[test]
fn empty_saved_push_applies_while_pending() {
    let mut state = loaded();
    state.on_event(&saved_event(
        None,
        vec![saved("!a:example.org", "$one", "Alice", "A", "Hello")],
    ));
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$two"),
    ));
    let _ = state.take_outbox();

    // The logout push: the request in flight will fail, the old messages must go now.
    state.on_event(&saved_event(None, Vec::new()));
    assert!(state.saved_messages.is_empty());
}

#[test]
fn error_on_latest_saved_change_queues_one_refetch_and_sets_error() {
    let mut state = loaded();
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    let request = match only_saved(&mut state) {
        ExtrasCmd::SaveMessage { request, .. } => request,
        other => panic!("expected SaveMessage, got {other:?}"),
    };
    let error = |request| Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    };
    state.on_event(&error(request));
    assert!(state.saved_error);
    let refetch = match only_saved(&mut state) {
        ExtrasCmd::GetSavedMessages { request } => request,
        other => panic!("expected GetSavedMessages, got {other:?}"),
    };
    // A failing refetch queues nothing more.
    state.on_event(&error(refetch));
    assert!(state.saved_error);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn saved_error_cleared_by_next_save() {
    let mut state = loaded();
    let _ = state.update(Message::RemoveSavedMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    let request = match only_saved(&mut state) {
        ExtrasCmd::RemoveSavedMessage { request, .. } => request,
        other => panic!("expected RemoveSavedMessage, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.saved_error);
    let _ = state.update(Message::SaveMessage(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    assert!(!state.saved_error);
}

#[test]
fn filter_matches_sender_room_and_body_ignoring_case() {
    let mut state = loaded();
    state.on_event(&saved_event(
        None,
        vec![
            saved(
                "!a:example.org",
                "$one",
                "Alice",
                "General",
                "Lunch at noon",
            ),
            saved("!d:example.org", "$two", "Bob", "Design", "Mockups"),
            saved(
                "!a:example.org",
                "$three",
                "Carol",
                "General",
                "Final DESIGN review",
            ),
        ],
    ));
    assert_eq!(state.filtered_saved().len(), 3);

    state.saved_query = "  alice ".to_owned();
    let found: Vec<&str> = state
        .filtered_saved()
        .iter()
        .map(|saved| saved.body.as_str())
        .collect();
    assert_eq!(found, ["Lunch at noon"]);

    state.saved_query = "design".to_owned();
    let found: Vec<&str> = state
        .filtered_saved()
        .iter()
        .map(|saved| saved.body.as_str())
        .collect();
    assert_eq!(found, ["Mockups", "Final DESIGN review"]);

    let _ = state.update(Message::SavedSearch("zzz".to_owned()));
    assert!(state.filtered_saved().is_empty());
}

#[test]
fn open_saved_messages_pushes_open_overlay_intent() {
    let mut state = loaded();
    let _ = state.update(Message::OpenSavedMessages);
    assert_eq!(state.take_intents(), vec![Intent::OpenOverlay]);
}

#[test]
fn more_button_selects_the_subscriptions_page_and_asks_for_the_settings() {
    let mut state = loaded();
    let _ = state.update(Message::OpenSubscriptionSettings);
    assert_eq!(state.page, SettingsPage::Subscriptions);
    assert_eq!(state.take_intents(), vec![Intent::OpenSubscriptionSettings]);
}

#[test]
fn jump_to_saved_pushes_jump_intent() {
    let mut state = loaded();
    let _ = state.update(Message::JumpToSaved(
        RoomId::from("!a:example.org"),
        EventId::from("$one"),
    ));
    assert_eq!(
        state.take_intents(),
        vec![Intent::JumpToEvent {
            room: RoomId::from("!a:example.org"),
            event: EventId::from("$one"),
        }]
    );
}
