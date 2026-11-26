use super::*;

#[test]
fn without_the_prompt_go_sends_the_direct_message_at_once() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let sent = state.take_outbox();
    assert_eq!(sent.len(), 1);
    assert!(matches!(sent[0], Command::Rooms(RoomsCmd::CreateDm { .. })));
}

#[test]
fn with_the_prompt_go_looks_the_person_up_first() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    assert!(state.busy());
    assert!(!state.can_go());
    let asked = lookups(&mut state);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, UserId::from("@ann:lattice.test"));
    assert!(dms(&mut state).is_empty());
    found(&mut state, asked[0].0, &asked[0].1);
    assert!(state.unknown.is_empty());
    assert_eq!(dms(&mut state).len(), 1);
}

#[test]
fn a_person_not_found_gets_the_warning_and_no_direct_message() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    not_found(&mut state, asked[0].0);
    assert!(state.is_open());
    assert!(!state.busy());
    assert!(!state.can_go());
    assert_eq!(state.unknown, vec![UserId::from("@ann:lattice.test")]);
    assert_eq!(state.hint(), None);
    assert!(dms(&mut state).is_empty());
}

#[test]
fn invite_anyway_goes_on_with_the_direct_message() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    not_found(&mut state, asked[0].0);
    let _ = state.update(Message::InviteAnyway);
    assert!(state.unknown.is_empty());
    assert!(state.busy());
    assert_eq!(dms(&mut state).len(), 1);
}

#[test]
fn cancel_of_the_warning_sends_nothing_and_keeps_the_pick() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    not_found(&mut state, asked[0].0);
    let _ = state.update(Message::DismissUnknown);
    assert!(state.unknown.is_empty());
    assert!(state.take_outbox().is_empty());
    assert!(state.is_open());
    assert!(state.can_go());
    assert_eq!(state.picked, Some(UserId::from("@ann:lattice.test")));
}

#[test]
fn cancel_is_refused_while_the_profiles_are_looked_up() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = state.update(Message::Cancel);
    assert!(state.is_open());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn a_send_that_fails_during_the_lookup_shows_the_error_not_the_warning() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = lookups(&mut state);
    state.send_failed();
    assert!(!state.busy());
    assert!(state.is_open());
    assert!(state.unknown.is_empty());
    assert!(state.check_failed);
    assert!(dms(&mut state).is_empty());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn a_lookup_failing_for_another_reason_than_not_found_invites_nobody() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(asked[0].0),
        kind: ErrorKind::Network,
    });
    assert!(state.is_open());
    assert!(!state.busy());
    assert!(state.unknown.is_empty());
    assert!(state.check_failed);
    assert!(dms(&mut state).is_empty());
    assert!(state.take_outbox().is_empty());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn go_again_after_a_failed_lookup_looks_up_again() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(asked[0].0),
        kind: ErrorKind::Network,
    });
    assert!(state.can_go());
    let _ = state.update(Message::Go);
    assert!(!state.check_failed);
    let retried = lookups(&mut state);
    assert_eq!(retried.len(), 1);
    found(&mut state, retried[0].0, &retried[0].1);
    assert_eq!(dms(&mut state).len(), 1);
}

#[test]
fn invite_looks_up_each_person_then_invites_them() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    assert!(!state.can_go());
    let asked = lookups(&mut state);
    assert_eq!(asked.len(), 2);
    assert!(invites(&mut state).is_empty());
    found(&mut state, asked[0].0, &asked[0].1);
    found(&mut state, asked[1].0, &asked[1].1);
    let sent = invites(&mut state);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].2, UserId::from("@ann:lattice.test"));
    assert_eq!(sent[1].2, UserId::from("@bob:lattice.test"));
}

#[test]
fn invite_warns_about_the_people_not_found_and_invites_all_on_invite_anyway() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    state.set_prompt_unknown(true);
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    let asked = lookups(&mut state);
    found(&mut state, asked[0].0, &asked[0].1);
    not_found(&mut state, asked[1].0);
    assert!(invites(&mut state).is_empty());
    assert_eq!(state.unknown, vec![UserId::from("@bob:lattice.test")]);
    assert!(!state.can_go());
    let _ = state.update(Message::InviteAnyway);
    assert_eq!(invites(&mut state).len(), 2);
}
