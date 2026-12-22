use super::*;

#[test]
fn room_change_clears_pinned() {
    let mut state = pinned_panel();
    assert!(state.pinned().pinned_events().is_some());
    // A request of the old room, still pending.
    let _ = state.update(Message::StartDm(UserId::from("@bob:lattice.test")));
    let old = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
        other => panic!("expected one CreateDm, got {other:?}"),
    };

    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );

    assert!(state.pinned().pinned_events().is_none());
    assert_eq!(state.page, Page::Summary);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(old),
        kind: ErrorKind::Network,
    });
    assert!(!state.failed, "the pending requests were cleared");
}

#[test]
fn open_pinned_queues_get_pinned_events() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenPinned);

    assert_eq!(state.page, Page::Pinned);
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetPinnedEvents { room, .. })] => {
            assert_eq!(room, &RoomId::from("!a:lattice.test"));
        }
        other => panic!("expected one GetPinnedEvents, got {other:?}"),
    }
}

#[test]
fn pin_change_asks_again_while_the_pinned_page_is_open() {
    let mut state = pinned_panel();
    let _ = state.update(Message::OpenPinned);
    let before = pinned_request(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: before,
        events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
    }));

    state.pins_changed(&RoomId::from("!a:lattice.test"));

    let after = pinned_request(&mut state);
    assert_ne!(after, before);
    assert!(
        state.pinned().pinned_events().is_some(),
        "the rows stay until the new answer"
    );
    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: after,
        events: Vec::new(),
    }));
    assert!(
        state
            .pinned()
            .pinned_events()
            .is_some_and(|rows| rows.is_empty())
    );
}

#[test]
fn pin_change_is_ignored_off_the_pinned_page_or_for_another_room() {
    let mut state = panel(sample());
    state.pins_changed(&RoomId::from("!a:lattice.test"));
    assert!(state.take_outbox().is_empty());

    let _ = state.update(Message::OpenPinned);
    state.take_outbox();
    state.pins_changed(&RoomId::from("!b:lattice.test"));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn pinned_answer_for_other_request_ignored() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPinned);
    let request = pinned_request(&mut state);
    let events = vec![pinned_event("$one", "@bob:lattice.test", Some("First"))];

    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: RequestId::next(),
        events: events.clone(),
    }));
    assert!(state.pinned().pinned_events().is_none());

    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents { request, events }));
    assert_eq!(
        state.pinned().pinned_events().map(|rows| rows.len()),
        Some(1)
    );
}

#[test]
fn pinned_reopen_ignores_first_answer() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPinned);
    let first = pinned_request(&mut state);
    let _ = state.update(Message::OpenPinned);
    let second = pinned_request(&mut state);

    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: first,
        events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
    }));
    assert!(state.pinned().pinned_events().is_none());

    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: second,
        events: vec![
            pinned_event("$one", "@bob:lattice.test", Some("First")),
            pinned_event("$two", "@carol:lattice.test", None),
        ],
    }));
    assert_eq!(
        state.pinned().pinned_events().map(|rows| rows.len()),
        Some(2)
    );
}

#[test]
fn pinned_answer_after_room_switch_ignored() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPinned);
    let old = pinned_request(&mut state);

    // A, then B, then A again: the request of the first visit to A is stale.
    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );
    state.set_room(
        Some(RoomId::from("!a:lattice.test")),
        Some(room("!a:lattice.test")),
    );
    state.on_event(&Event::Rooms(RoomsEvt::PinnedEvents {
        request: old,
        events: vec![pinned_event("$one", "@bob:lattice.test", Some("First"))],
    }));

    assert!(state.pinned().pinned_events().is_none());
}

#[test]
fn pinned_click_opens_event() {
    let mut state = pinned_panel();
    let _ = state.update(Message::OpenPinnedEvent(EventId::from("$two")));
    match state.take_intents().as_slice() {
        [Intent::OpenEvent { room, event }] => {
            assert_eq!(room, &RoomId::from("!a:lattice.test"));
            assert_eq!(event, &EventId::from("$two"));
        }
        other => panic!("expected one OpenEvent, got {other:?}"),
    }
}

#[test]
fn unpin_removes_row_and_sends_unpin() {
    let mut state = pinned_panel();

    let _ = state.update(Message::Unpin(EventId::from("$one")));

    let events = state.pinned().pinned_events().expect("the list is loaded");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, EventId::from("$two"));
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { event, .. })] => {
            assert_eq!(event, &EventId::from("$one"));
        }
        other => panic!("expected one UnpinEvent, got {other:?}"),
    }
}

#[test]
fn pinned_rows_follow_unpin_and_failure() {
    let mut state = pinned_panel();
    assert_eq!(
        pinned_row_ids(&state),
        [EventId::from("$one"), EventId::from("$two")]
    );

    let _ = state.update(Message::Unpin(EventId::from("$one")));
    assert_eq!(pinned_row_ids(&state), [EventId::from("$two")]);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert_eq!(
        pinned_row_ids(&state),
        [EventId::from("$one"), EventId::from("$two")]
    );
}

#[test]
fn pinned_rows_follow_unpin_done() {
    let mut state = pinned_panel();
    let _ = state.update(Message::Unpin(EventId::from("$two")));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };

    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    assert_eq!(pinned_row_ids(&state), [EventId::from("$one")]);
}

#[test]
fn unpin_error_restores_row() {
    let mut state = pinned_panel();
    let _ = state.update(Message::Unpin(EventId::from("$one")));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    let events = state.pinned().pinned_events().expect("the list is loaded");
    let ids: Vec<EventId> = events.iter().map(|row| row.event.clone()).collect();
    assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
    assert!(state.failed);
}

#[test]
fn unpin_errors_out_of_order_restore_pin_order() {
    let mut state = pinned_panel();
    let _ = state.update(Message::Unpin(EventId::from("$one")));
    let first = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };
    let _ = state.update(Message::Unpin(EventId::from("$two")));
    let second = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };

    // The second unpin fails first: $two comes back, $one is still hidden.
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(second),
        kind: ErrorKind::Network,
    });
    let ids: Vec<EventId> = state
        .pinned()
        .pinned_events()
        .expect("the list is loaded")
        .iter()
        .map(|row| row.event.clone())
        .collect();
    assert_eq!(ids, [EventId::from("$two")]);

    // Then the first one fails: both rows are back, in pin order.
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(first),
        kind: ErrorKind::Network,
    });
    let ids: Vec<EventId> = state
        .pinned()
        .pinned_events()
        .expect("the list is loaded")
        .iter()
        .map(|row| row.event.clone())
        .collect();
    assert_eq!(ids, [EventId::from("$one"), EventId::from("$two")]);
}

#[test]
fn unpin_error_after_room_switch_does_not_fail() {
    let mut state = pinned_panel();
    let _ = state.update(Message::Unpin(EventId::from("$one")));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnpinEvent { request, .. })] => *request,
        other => panic!("expected one UnpinEvent, got {other:?}"),
    };
    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(!state.failed);
}
