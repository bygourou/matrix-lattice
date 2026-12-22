use super::*;

#[test]
fn open_notifications_sends_first_page() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenNotifications);

    assert_eq!(state.page, Page::Notifications);
    let (_, from) = notifications_command(&mut state);
    assert_eq!(from, None);
}

#[test]
fn notifications_answer_appends_pages() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let (request, _) = notifications_command(&mut state);
    answer_notifications(
        &mut state,
        request,
        vec![
            notification("$n1", "First", false),
            notification("$n2", "Second", true),
        ],
        Some("tok-1"),
    );

    let _ = state.update(Message::LoadMoreNotifications);
    let (next_request, from) = notifications_command(&mut state);
    assert_eq!(from.as_deref(), Some("tok-1"));
    answer_notifications(
        &mut state,
        next_request,
        vec![notification("$n3", "Third", true)],
        None,
    );

    let bodies: Vec<&str> = state
        .notifications()
        .rows()
        .iter()
        .map(|entry| entry.body.as_str())
        .collect();
    assert_eq!(bodies, ["First", "Second", "Third"]);
    assert!(!state.notifications().has_next());
}

#[test]
fn stale_notifications_answer_is_ignored() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let (old, _) = notifications_command(&mut state);
    // Opening again starts over: the first request is no longer the one awaited.
    let _ = state.update(Message::OpenNotifications);
    let (current, _) = notifications_command(&mut state);

    answer_notifications(
        &mut state,
        old,
        vec![notification("$old", "Stale", false)],
        None,
    );
    assert!(state.notifications().rows().is_empty());
    assert!(!state.notifications().loaded());

    answer_notifications(
        &mut state,
        current,
        vec![notification("$new", "Fresh", false)],
        None,
    );
    assert_eq!(state.notifications().rows().len(), 1);
}

#[test]
fn open_notification_asks_to_open_event() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let (request, _) = notifications_command(&mut state);
    answer_notifications(
        &mut state,
        request,
        vec![
            notification("$one", "First", false),
            notification("$two", "Second", true),
        ],
        None,
    );

    let _ = state.update(Message::OpenNotification(1));

    match state.take_intents().as_slice() {
        [Intent::OpenEvent { room, event }] => {
            assert_eq!(room, &RoomId::from("!a:lattice.test"));
            assert_eq!(event, &EventId::from("$two"));
        }
        other => panic!("expected one OpenEvent, got {other:?}"),
    }
}

#[test]
fn notifications_filter_sends_highlight_only() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let (first, _) = notifications_command(&mut state);
    answer_notifications(
        &mut state,
        first,
        vec![notification("$n1", "First", false)],
        None,
    );

    let _ = state.update(Message::NotificationsFilter(true));

    assert!(state.notifications_mentions());
    assert!(state.notifications().rows().is_empty());
    assert!(state.notifications().loading());
    let (request, from) = mentions_command(&mut state);
    assert_eq!(from, None);

    // The answer of the list asked before the filter change is ignored.
    answer_notifications(
        &mut state,
        first,
        vec![notification("$stale", "Stale", false)],
        None,
    );
    assert!(state.notifications().rows().is_empty());

    answer_notifications(&mut state, request, vec![highlight("$m1", "Ping")], None);
    let bodies: Vec<&str> = state
        .notifications()
        .rows()
        .iter()
        .map(|entry| entry.body.as_str())
        .collect();
    assert_eq!(bodies, ["Ping"]);

    // Back to all: the list starts again without the filter.
    let _ = state.update(Message::NotificationsFilter(false));
    assert!(!state.notifications_mentions());
    let (_, from) = notifications_command(&mut state);
    assert_eq!(from, None);
}

#[test]
fn notifications_load_more_keeps_filter() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let _ = state.take_outbox();
    let _ = state.update(Message::NotificationsFilter(true));
    let (request, _) = mentions_command(&mut state);
    answer_notifications(
        &mut state,
        request,
        vec![highlight("$m1", "Ping")],
        Some("tok-1"),
    );

    let _ = state.update(Message::LoadMoreNotifications);

    let (_, from) = mentions_command(&mut state);
    assert_eq!(from.as_deref(), Some("tok-1"));
}

#[test]
fn notifications_same_filter_sends_nothing() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenNotifications);
    let _ = state.take_outbox();

    // The filter is already "all": setting it again changes nothing.
    let _ = state.update(Message::NotificationsFilter(false));
    assert!(state.take_outbox().is_empty());

    let _ = state.update(Message::NotificationsFilter(true));
    let _ = state.take_outbox();
    let _ = state.update(Message::NotificationsFilter(true));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn notifications_page_opens_without_a_room() {
    let mut state = State::default();

    let _ = state.update(Message::OpenNotifications);

    assert_eq!(state.page(), &Page::Notifications);
    assert!(state.room().is_none());
    let (_, from) = notifications_command(&mut state);
    assert_eq!(from, None);
}
