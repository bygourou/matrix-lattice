use super::*;

/// The focus commands of `outbox`: their request, room and event.
pub(super) fn focus_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId, Option<EventId>)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::Focus {
                request,
                room,
                event,
            }) => Some((*request, room.clone(), event.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn jump_to_loaded_event_scrolls_without_command() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$one"),
        message_item("$two"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(RoomId::from("!design:lattice.test"), EventId::from("$one"));
    assert!(state.take_outbox().is_empty());
    assert_eq!(state.list.anchor(), Anchor::Free);
    assert!(state.jump.is_none());
}

#[test]
fn jump_to_other_room_sends_focus_after_open() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(RoomId::from("!other:lattice.test"), EventId::from("$event"));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    state.open(joined("!other:lattice.test"));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    let (request, room, event) = &focuses[0];
    assert_eq!(room.as_str(), "!other:lattice.test");
    assert_eq!(event.as_ref(), Some(&EventId::from("$event")));
    assert_eq!(
        state.focus.in_flight.as_ref().map(|(sent, _)| *sent),
        Some(*request)
    );
}

#[test]
fn jump_scrolls_once_focused_and_reset() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(
        RoomId::from("!design:lattice.test"),
        EventId::from("$target"),
    );
    let (request, room, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    // Focused first, then the list carries the event.
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
        request,
        room: room.clone(),
    }));
    assert!(state.jump.is_some());
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
        message_item("$after"),
    ]));
    assert!(state.jump.is_none());
    assert_eq!(state.list.anchor(), Anchor::Free);
}

#[test]
fn jump_scrolls_when_reset_comes_before_focused() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(
        RoomId::from("!design:lattice.test"),
        EventId::from("$target"),
    );
    let (request, room, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    // The list carries the event before the answer: no scroll yet.
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
        message_item("$after"),
    ]));
    assert!(state.jump.is_some());
    assert_eq!(state.list.anchor(), Anchor::Bottom);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
    assert!(state.jump.is_none());
    assert_eq!(state.list.anchor(), Anchor::Free);
}

#[test]
fn confirmed_jump_is_dropped_when_reset_lacks_its_event() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(
        RoomId::from("!design:lattice.test"),
        EventId::from("$target"),
    );
    let (request, room, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused { request, room }));
    assert!(state.jump.is_some());
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$before")]));
    assert!(state.jump.is_none());
    assert_eq!(state.list.anchor(), Anchor::Bottom);
}

#[test]
fn jump_is_dropped_on_error() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(
        RoomId::from("!design:lattice.test"),
        EventId::from("$target"),
    );
    let (request, _, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.jump.is_none());
}

#[test]
fn jump_is_dropped_when_another_room_opens() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.jump_to(RoomId::from("!other:lattice.test"), EventId::from("$event"));
    state.open(joined("!third:lattice.test"));
    assert!(state.jump.is_none());
    assert!(focus_requests(&state.take_outbox()).is_empty());
}

/// The joined room of the tests.
pub(super) fn design_room() -> RoomId {
    RoomId::from("!design:lattice.test")
}

/// A joined room with `$before` loaded and a jump to `target` (not loaded) under way: the
/// state and the request of its focus.
pub(super) fn focus_pending(target: &str) -> (State, RequestId) {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$before")]));
    state.take_outbox();
    let _ = state.jump_to(design_room(), EventId::from(target));
    let request = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .map(|(request, _, _)| request)
        .expect("a focus request");
    (state, request)
}

/// Answers `request` with `Focused` for the design room.
pub(super) fn focused(state: &mut State, request: RequestId) {
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
        request,
        room: design_room(),
    }));
}

#[test]
fn focused_sets_the_highlight_and_shows_the_button() {
    let (mut state, request) = focus_pending("$target");
    assert!(!state.focused);
    focused(&mut state, request);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
    assert!(state.focused);
}

#[test]
fn focused_event_is_highlighted_once_loaded() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
    ]));
    let target = state.event(&EventKey::Remote(EventId::from("$target")));
    assert!(target.is_some());
    assert!(is_highlighted(
        &message_item("$target"),
        state.highlighted.as_ref()
    ));
    assert!(!is_highlighted(
        &message_item("$before"),
        state.highlighted.as_ref()
    ));
}

#[test]
fn jump_to_present_sends_focus_without_event_and_clears_on_its_answer() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    state.take_outbox();
    let _ = state.update(Message::JumpToPresent);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    let (present, room, event) = &focuses[0];
    assert_eq!(room, &design_room());
    assert_eq!(event, &None);
    // Nothing is cleared on send: the core's answer does it.
    assert!(state.focused);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
    focused(&mut state, *present);
    assert!(!state.focused);
    assert!(state.highlighted.is_none());
    assert!(state.jump.is_none());
}

#[test]
fn jump_to_present_drops_a_pending_jump() {
    let (mut state, request) = focus_pending("$target");
    let _ = state.update(Message::JumpToPresent);
    assert!(state.jump.is_none());
    // The late answer to the jump moves the core's flag only: no highlight.
    focused(&mut state, request);
    assert!(state.highlighted.is_none());
    assert!(state.focused);
    // The return goes out after that answer, and its answer ends the focus.
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, None);
    focused(&mut state, focuses[0].0);
    assert!(!state.focused);
    assert!(state.highlighted.is_none());
}

#[test]
fn present_pressed_while_a_jump_is_in_flight_is_sent_after_its_answer() {
    let (mut state, request) = focus_pending("$target");
    let _ = state.update(Message::JumpToPresent);
    assert!(focus_requests(&state.take_outbox()).is_empty());
    focused(&mut state, request);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, None);
}

#[test]
fn present_error_keeps_the_button_and_pushes_the_notice() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    state.take_outbox();
    let _ = state.update(Message::JumpToPresent);
    let (present, _, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a present request");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(present),
        kind: ErrorKind::Network,
    });
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::PresentFailed)]
    );
    assert!(state.focused);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
}

#[test]
fn second_jump_is_sent_after_the_first_answers_and_wins() {
    let (mut state, first) = focus_pending("$first");
    let _ = state.jump_to(design_room(), EventId::from("$second"));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    focused(&mut state, first);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, Some(EventId::from("$second")));
    assert!(
        state.highlighted.is_none(),
        "the first answer is superseded"
    );
    focused(&mut state, focuses[0].0);
    assert_eq!(state.highlighted, Some(EventId::from("$second")));
    assert!(state.focused);
}

#[test]
fn loaded_jump_while_a_focus_is_in_flight_ends_at_the_live_end() {
    let (mut state, target) = focus_pending("$target");
    // `$after` is newer than `$before`, so the jump below is not to the newest row.
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$after"),
    ]));
    let _ = state.jump_to(design_room(), EventId::from("$before"));
    assert_eq!(state.highlighted, Some(EventId::from("$before")));
    assert!(focus_requests(&state.take_outbox()).is_empty());
    focused(&mut state, target);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, None);
    assert_eq!(state.highlighted, Some(EventId::from("$before")));
    focused(&mut state, focuses[0].0);
    assert!(!state.focused);
    assert_eq!(state.highlighted, Some(EventId::from("$before")));
}

#[test]
fn found_event_is_focused_then_highlighted_with_the_button() {
    let (mut state, request) = searching(jump::Choice::LastWeek);
    let _ = state.on_event(&event_at(request, DATE_ROOM, Some("$target")));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, Some(EventId::from("$target")));
    assert!(state.highlighted.is_none());
    focused(&mut state, focuses[0].0);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
    assert!(state.focused);
}

/// A jump to the newest loaded event lands at the live end, so its highlight goes at once:
/// the list is at the bottom and the core is not focused.
#[test]
fn jump_to_the_newest_loaded_event_clears_its_highlight_at_once() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(design_room(), EventId::from("$target"));
    assert_eq!(state.list.anchor(), Anchor::Bottom);
    assert!(state.highlighted.is_none());
}

#[test]
fn focus_error_pushes_the_notice_and_keeps_the_live_state() {
    let (mut state, request) = focus_pending("$target");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::NotFound,
    });
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::EventUnavailable)]
    );
    assert!(state.jump.is_none());
    assert!(state.highlighted.is_none());
    assert!(!state.focused);
}

/// A failed jump clears the highlight of the previous jump, and the focus stays on:
/// the core is still focused on the live end of a previous jump.
#[test]
fn focus_error_clears_the_highlight_and_keeps_the_focus() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    state.take_outbox();
    let _ = state.jump_to(design_room(), EventId::from("$other"));
    let (request, _, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::NotFound,
    });
    assert!(state.highlighted.is_none());
    assert!(state.focused);
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::EventUnavailable)]
    );
}

#[test]
fn jump_to_loaded_event_highlights_it_and_keeps_the_focus() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
    ]));
    let _ = state.jump_to(design_room(), EventId::from("$before"));
    assert_eq!(state.highlighted, Some(EventId::from("$before")));
    assert!(state.focused);
}

#[test]
fn jump_to_loaded_event_without_a_focus_highlights_it_and_asks_nothing() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(design_room(), EventId::from("$before"));
    assert_eq!(state.highlighted, Some(EventId::from("$before")));
    assert!(!state.focused);
    assert!(focus_requests(&state.take_outbox()).is_empty());
}

#[test]
fn highlight_clears_at_the_live_end_when_not_focused() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$before"),
        message_item("$target"),
    ]));
    state.take_outbox();
    let _ = state.jump_to(design_room(), EventId::from("$before"));
    assert_eq!(state.list.anchor(), Anchor::Free);
    assert!(state.highlighted.is_some());
    let _ = state.update(Message::JumpToBottom);
    assert_eq!(state.list.anchor(), Anchor::Bottom);
    assert!(state.highlighted.is_none());
}

#[test]
fn highlight_stays_at_the_live_end_while_focused() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    assert!(state.focused);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
    let _ = state.update(Message::JumpToBottom);
    assert_eq!(state.highlighted, Some(EventId::from("$target")));
}

#[test]
fn room_change_clears_the_highlight_and_the_focus() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    state.open(joined("!other:lattice.test"));
    assert!(state.highlighted.is_none());
    assert!(!state.focused);
}

#[test]
fn stale_focused_answer_is_ignored() {
    let (mut state, _) = focus_pending("$target");
    // An answer to a request the state never sent: nothing in the state moves.
    let _ = state.on_event(&Event::Timeline(TimelineEvt::Focused {
        request: RequestId::next(),
        room: design_room(),
    }));
    assert!(state.highlighted.is_none());
    assert!(!state.focused);
    assert!(state.jump.is_some(), "the jump still waits");
}

#[test]
fn network_error_on_a_jump_gives_the_generic_notice_and_clears_the_highlight() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    let _ = state.jump_to(design_room(), EventId::from("$other"));
    let (request, _, _) = focus_requests(&state.take_outbox())
        .into_iter()
        .next()
        .expect("a focus request");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::Failed)]
    );
    assert!(state.highlighted.is_none());
    assert!(state.jump.is_none());
}

#[test]
fn forbidden_jump_gives_the_event_unavailable_notice() {
    let (mut state, request) = focus_pending("$target");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(
        state.take_intents(),
        [Intent::JumpNotice(jump::Notice::EventUnavailable)]
    );
}

#[test]
fn superseded_error_pushes_no_notice_and_sends_the_newest_target() {
    let (mut state, first) = focus_pending("$first");
    let _ = state.jump_to(design_room(), EventId::from("$second"));
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(first),
        kind: ErrorKind::NotFound,
    });
    assert!(state.take_intents().is_empty());
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, Some(EventId::from("$second")));
}

/// A joined room with `$one` and `$two` loaded, no read marker loaded, and `unread` unread
/// messages.
pub(super) fn unread_room(unread: u64) -> State {
    let mut state = State::default();
    let mut room = joined("!design:lattice.test");
    room.unread_count = unread;
    state.open(room);
    let _ = state.on_diff(ListDiff::Reset(vec![
        message_item("$one"),
        message_item("$two"),
    ]));
    state.take_outbox();
    state
}

/// The `GetFullyRead` commands of `outbox`: their request and room.
pub(super) fn fully_read_requests(outbox: &[Command]) -> Vec<(RequestId, RoomId)> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::GetFullyRead { request, room }) => {
                Some((*request, room.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Sends the read marker jump and returns the request it asked with.
pub(super) fn ask_unread(state: &mut State) -> RequestId {
    let _ = state.update(Message::JumpToUnread);
    let requests = fully_read_requests(&state.take_outbox());
    assert_eq!(requests.len(), 1, "{requests:?}");
    requests[0].0
}

#[test]
fn highlight_expires_after_timeout() {
    let mut state = unread_room(0);
    let _ = state.jump_to(design_room(), EventId::from("$one"));
    assert_eq!(state.highlighted, Some(EventId::from("$one")));
    let _ = state.update(Message::HighlightExpired(state.highlight_generation));
    assert!(state.highlighted.is_none());
}

#[test]
fn stale_highlight_expiry_keeps_new_highlight() {
    let mut state = unread_room(0);
    let _ = state.jump_to(design_room(), EventId::from("$one"));
    let first = state.highlight_generation;
    // `$one` is not the newest row: the list stays off the live end and keeps the highlight.
    let _ = state.jump_to(design_room(), EventId::from("$one"));
    let _ = state.update(Message::HighlightExpired(first));
    assert_eq!(state.highlighted, Some(EventId::from("$one")));
    assert_ne!(state.highlight_generation, first);
    let _ = state.update(Message::HighlightExpired(state.highlight_generation));
    assert!(state.highlighted.is_none());
}

#[test]
fn own_send_clears_highlight() {
    let mut state = unread_room(0);
    let _ = state.jump_to(design_room(), EventId::from("$one"));
    state.on_own_send();
    assert!(state.highlighted.is_none());
}

#[test]
fn jump_to_unread_without_marker_asks_fully_read() {
    let mut state = unread_room(3);
    let request = ask_unread(&mut state);
    assert_eq!(state.fully_read, Some(request));
}

#[test]
fn fully_read_answer_jumps_to_event() {
    let mut state = unread_room(3);
    let request = ask_unread(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$one")),
    }));
    assert_eq!(state.highlighted, Some(EventId::from("$one")));
    assert!(state.fully_read.is_none());
    // An event that is not loaded is focused, as any jump does.
    let request = ask_unread(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$far")),
    }));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, Some(EventId::from("$far")));
}

#[test]
fn fully_read_none_does_nothing() {
    let mut state = unread_room(3);
    let request = ask_unread(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: None,
    }));
    assert!(state.fully_read.is_none());
    assert!(state.highlighted.is_none());
    assert!(state.jump.is_none());
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert!(state.take_intents().is_empty());
    // The same silence for an error of the request.
    let request = ask_unread(&mut state);
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.fully_read.is_none());
    assert!(state.take_intents().is_empty());
}

#[test]
fn unread_bar_needs_unread_messages_when_marker_is_not_loaded() {
    assert!(unread_room(3).unread_above_view());
    assert!(!unread_room(0).unread_above_view());
}

#[test]
fn superseded_focus_error_is_silent() {
    let (mut state, request) = focus_pending("$target");
    let _ = state.on_event(&Event::Error {
        area: Area::Timeline,
        request: Some(request),
        kind: ErrorKind::Other("superseded by a newer focus".to_owned()),
    });
    assert!(state.take_intents().is_empty());
    assert!(state.focus.in_flight.is_none());
}

#[test]
fn reply_quote_click_jumps() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    state.take_outbox();
    let _ = state.update(Message::Tile(tiles::Message::Decoration(
        tiles::decorations::Message::JumpTo(EventId::from("$quoted")),
    )));
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].1.as_str(), "!design:lattice.test");
    assert_eq!(focuses[0].2.as_ref(), Some(&EventId::from("$quoted")));
}

/// A joined room opened with 3 unread messages and `rows` messages `$e0`.. loaded at the bottom,
/// and the request of the read marker asked on open.
fn opened_with_unread(rows: usize) -> (State, RequestId) {
    let mut state = State::default();
    let mut room = joined("!design:lattice.test");
    room.unread_count = 3;
    state.open(room);
    let requests = fully_read_requests(&state.take_outbox());
    assert_eq!(
        requests.len(),
        1,
        "the marker is asked on open: {requests:?}"
    );
    let items = (0..rows).map(|i| message_item(&format!("$e{i}"))).collect();
    let _ = state.on_diff(ListDiff::Reset(items));
    (state, requests[0].0)
}

/// Opening a room with unread messages above the fold shows the bar until the room is read
/// to the bottom: the read marker moved then, and the unread count dropped to 0.
#[test]
fn unread_bar_clears_once_the_room_is_read_to_the_bottom() {
    let (mut state, request) = opened_with_unread(200);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$e2")),
    }));
    assert!(state.unread_above_view());
    // The bottom was read: the room list reports no unread messages any more.
    state.set_summary(joined("!design:lattice.test"));
    assert!(
        !state.unread_above_view(),
        "the read receipt cleared the bar"
    );
    assert!(state.jump_pills().is_none());
    assert!(fully_read_requests(&state.take_outbox()).is_empty());
}

/// A marker that is not loaded is above the loaded rows: the bar shows and its jump focuses it.
#[test]
fn unread_bar_on_open_jumps_to_an_unloaded_marker() {
    let (mut state, request) = opened_with_unread(2);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$far")),
    }));
    assert!(state.unread_above_view());
    state.take_outbox();
    let _ = state.update(Message::JumpToUnread);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    assert_eq!(focuses[0].2, Some(EventId::from("$far")));
    assert!(state.first_unread.is_none());
}

/// A focused timeline at its live end shows no "Jump to present" pill at the bottom: there is
/// nothing to return to and nothing unread above.
#[test]
fn focused_live_bottom_shows_no_present_pill() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    let _ = state.on_diff(ListDiff::Reset(vec![message_item("$before")]));
    assert_eq!(state.list.anchor(), Anchor::Bottom);
    assert!(state.focused_at_live_end());
    assert!(state.jump_pills().is_none());
}

/// A first unread message already in view shows no unread pill.
#[test]
fn unread_pill_hides_when_the_marker_is_in_view() {
    let (mut state, request) = opened_with_unread(2);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$e0")),
    }));
    assert!(!state.unread_above_view());
    assert!(state.jump_pills().is_none());
}

/// Clicking the unread pill when the marker is loaded only scrolls to it: no focus command.
#[test]
fn unread_jump_to_a_loaded_marker_scrolls_without_focus() {
    let (mut state, request) = opened_with_unread(200);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$e2")),
    }));
    let _ = state.list.scroll_to(100);
    assert!(state.unread_above_view());
    state.take_outbox();
    let _ = state.update(Message::JumpToUnread);
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert!(state.first_unread.is_none());
    assert!(state.list.visible_range().contains(&2));
}

/// Pressing "Jump to present" twice while its focus request is in flight sends one command.
#[test]
fn jump_to_present_is_not_sent_twice() {
    let (mut state, request) = focus_pending("$target");
    focused(&mut state, request);
    state.take_outbox();
    let _ = state.update(Message::JumpToPresent);
    let focuses = focus_requests(&state.take_outbox());
    assert_eq!(focuses.len(), 1, "{focuses:?}");
    let _ = state.update(Message::JumpToPresent);
    assert!(focus_requests(&state.take_outbox()).is_empty());
}

/// "Jump to present" on an already live timeline scrolls without sending a focus command.
#[test]
fn jump_to_present_when_live_only_scrolls() {
    let mut state = State::default();
    state.open(joined("!design:lattice.test"));
    let items = (0..50).map(|i| message_item(&format!("$e{i}"))).collect();
    let _ = state.on_diff(ListDiff::Reset(items));
    let _ = state.list.scroll_to(0);
    assert!(!state.list.at_bottom());
    state.take_outbox();
    let _ = state.update(Message::JumpToPresent);
    assert!(focus_requests(&state.take_outbox()).is_empty());
    assert_eq!(state.list.anchor(), Anchor::Bottom);
}

/// A marker in view on open (few unread messages) shows no bar, and no marker at all neither.
#[test]
fn unread_bar_on_open_hides_for_a_marker_in_view() {
    let (mut state, request) = opened_with_unread(2);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: Some(EventId::from("$e0")),
    }));
    assert!(!state.unread_above_view());
    let (mut state, request) = opened_with_unread(200);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::FullyRead {
        request,
        room: design_room(),
        event: None,
    }));
    state.set_summary(joined("!design:lattice.test"));
    assert!(!state.unread_above_view());
}
