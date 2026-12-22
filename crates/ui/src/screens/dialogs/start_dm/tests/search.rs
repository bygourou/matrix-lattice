use super::*;

#[test]
fn a_failed_search_shows_its_line_and_the_next_search_clears_it() {
    let mut state = asked("ann");
    let (request, _) = searches(&mut state).remove(0);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.search_failed);
    assert!(state.rows.is_empty());
    assert!(!state.shows_no_results());
    let _ = state.update(Message::QueryChanged("anna".to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    assert_eq!(searches(&mut state).len(), 1);
    assert!(!state.search_failed);
}

#[test]
fn a_send_that_fails_while_searching_shows_the_search_failure() {
    let mut state = asked("ann");
    let _ = searches(&mut state);
    state.send_failed();
    assert!(state.search_failed);
    assert!(!state.busy());
    assert!(state.is_open());
}

#[test]
fn a_send_that_fails_stops_the_direct_message_wait() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = dms(&mut state);
    state.send_failed();
    assert!(!state.busy());
    assert!(state.failed);
    assert!(state.is_open());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn reopening_after_a_failure_is_fresh() {
    let mut state = asked("ann");
    let _ = searches(&mut state);
    state.send_failed();
    state.open();
    assert!(state.is_open());
    assert!(!state.search_failed);
    assert!(!state.busy());
    assert!(state.query.is_empty());
}

#[test]
fn typing_queues_one_search_after_the_pause() {
    let mut state = State::default();
    state.open();
    let _ = state.update(Message::QueryChanged("an".to_owned()));
    let stale = state.generation();
    let _ = state.update(Message::QueryChanged("ann".to_owned()));
    let due = state.generation();
    let _ = state.update(Message::SearchDue(stale));
    assert!(searches(&mut state).is_empty());
    let _ = state.update(Message::SearchDue(due));
    let requests = searches(&mut state);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].1, "ann");
}

#[test]
fn a_short_term_is_not_searched() {
    let mut state = State::default();
    state.open();
    let _ = state.update(Message::QueryChanged("a".to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    assert!(searches(&mut state).is_empty());
    assert!(state.rows.is_empty());
}

#[test]
fn stale_results_are_ignored() {
    let mut state = State::default();
    state.open();
    let _ = state.update(Message::QueryChanged("ann".to_owned()));
    let _ = state.update(Message::SearchDue(state.generation()));
    let (old, _) = searches(&mut state).remove(0);
    let _ = state.update(Message::QueryChanged("bob".to_owned()));
    let _ = state.update(Message::SearchDue(state.generation()));
    let (latest, _) = searches(&mut state).remove(0);
    state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
        request: old,
        users: vec![hit("@ann:lattice.test", Some("Ann"))],
    }));
    assert!(state.rows.is_empty());
    state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
        request: latest,
        users: vec![hit("@bob:lattice.test", Some("Bob"))],
    }));
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].id, UserId::from("@bob:lattice.test"));
}

#[test]
fn a_typed_matrix_id_is_its_own_first_row() {
    let state = answered(
        "@dave:lattice.test",
        vec![hit("@ann:lattice.test", Some("Ann"))],
    );
    assert_eq!(state.rows.len(), 2);
    assert_eq!(state.rows[0].id, UserId::from("@dave:lattice.test"));
    assert_eq!(state.rows[1].id, UserId::from("@ann:lattice.test"));
}

#[test]
fn a_typed_matrix_id_already_in_the_results_is_not_repeated() {
    let state = answered(
        "@dave:lattice.test",
        vec![hit("@dave:lattice.test", Some("Dave"))],
    );
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].name, "Dave");
}

#[test]
fn go_is_disabled_until_a_pick() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    assert!(!state.can_go());
    let _ = state.update(Message::Go);
    assert!(dms(&mut state).is_empty());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert!(state.can_go());
}

#[test]
fn go_sends_create_dm_with_the_picked_user() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let sent = dms(&mut state);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, UserId::from("@ann:lattice.test"));
    assert!(state.busy());
    assert!(!state.can_go());
}

#[test]
fn dm_ready_for_our_request_closes_and_opens_the_room() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let (request, _) = dms(&mut state).remove(0);
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: false,
    }));
    assert!(!state.is_open());
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!dm:lattice.test")))
    );
}

#[test]
fn dm_ready_for_another_request_is_ignored() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = dms(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request: RequestId::next(),
        room: RoomId::from("!other:lattice.test"),
        existed: true,
    }));
    assert!(state.is_open());
    assert!(state.busy());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn failure_keeps_the_dialog_open_with_an_error() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let (request, _) = dms(&mut state).remove(0);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.is_open());
    assert!(state.failed);
    assert!(!state.busy());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn cancel_is_refused_while_the_direct_message_opens() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = state.update(Message::Cancel);
    assert!(state.is_open());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn quick_switcher_open_with_query_prefills_the_field_and_searches() {
    let mut state = State::default();
    let _ = state.open_with_query("gael".to_owned());
    assert!(state.is_open());
    assert_eq!(state.query, "gael");
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    let searches = searches(&mut state);
    assert_eq!(searches.len(), 1);
    assert_eq!(searches[0].1, "gael");
}
