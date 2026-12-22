use super::*;

#[test]
fn invite_go_is_disabled_until_a_pick() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    assert!(!state.can_go());
    let _ = state.update(Message::Go);
    assert!(invites(&mut state).is_empty());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert!(state.can_go());
}

#[test]
fn invite_picks_toggle_and_survive_a_new_query() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert_eq!(
        picked_users(&state),
        vec![UserId::from("@bob:lattice.test")]
    );
    let _ = state.update(Message::QueryChanged("bob".to_owned()));
    assert_eq!(
        picked_users(&state),
        vec![UserId::from("@bob:lattice.test")]
    );
}

#[test]
fn a_pick_stays_a_chip_with_its_name_after_a_new_query() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::QueryChanged("zoe".to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    let (request, _) = searches(&mut state).remove(0);
    state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
        request,
        users: vec![hit("@zoe:lattice.test", Some("Zoe"))],
    }));
    assert!(
        !state
            .rows
            .iter()
            .any(|row| row.id.as_str() == "@ann:lattice.test")
    );
    assert_eq!(state.picks.len(), 1);
    assert_eq!(state.picks[0].id, UserId::from("@ann:lattice.test"));
    assert_eq!(state.picks[0].name, "Ann");
}

#[test]
fn the_chip_cross_removes_the_pick_only_in_invite_mode() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Unpick(UserId::from("@ann:lattice.test")));
    assert_eq!(
        picked_users(&state),
        vec![UserId::from("@bob:lattice.test")]
    );
    assert!(state.can_go());
    let _ = state.update(Message::Unpick(UserId::from("@bob:lattice.test")));
    assert!(state.picks.is_empty());
    assert!(!state.can_go());

    let mut direct = State::default();
    direct.open();
    let _ = direct.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = direct.update(Message::Unpick(UserId::from("@ann:lattice.test")));
    assert!(direct.can_go());
}

#[test]
fn go_invites_each_person_picked_once() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    let sent = invites(&mut state);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].1, RoomId::from("!design:lattice.test"));
    assert_eq!(sent[0].2, UserId::from("@ann:lattice.test"));
    assert_eq!(sent[1].2, UserId::from("@bob:lattice.test"));
    assert!(state.busy());
    assert!(!state.can_go());
}

#[test]
fn accepted_invites_close_the_dialog_with_the_count() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    for (request, _, _) in invites(&mut state) {
        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    }
    assert!(!state.is_open());
    assert!(!state.busy());
    assert_eq!(state.take_outcome(), Some(Outcome::Invited(2)));
}

#[test]
fn a_refused_invite_keeps_the_dialog_open_with_that_person_picked() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    let sent = invites(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: sent[0].0 }));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(sent[1].0),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.is_open());
    assert!(!state.busy());
    assert_eq!(state.take_outcome(), None);
    assert_eq!(
        picked_users(&state),
        vec![UserId::from("@bob:lattice.test")]
    );
    assert_eq!(refused_of(&state), vec![UserId::from("@bob:lattice.test")]);
}

#[test]
fn cancel_after_some_invites_reports_the_count() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Go);
    let sent = invites(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: sent[0].0 }));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(sent[1].0),
        kind: ErrorKind::Forbidden,
    });
    let _ = state.update(Message::Cancel);
    assert!(!state.is_open());
    assert_eq!(state.take_outcome(), Some(Outcome::Invited(1)));
}

#[test]
fn a_send_that_fails_refuses_the_invites_and_keeps_the_dialog_open() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    let _ = state.update(Message::Go);
    let _ = invites(&mut state);
    state.send_failed();
    assert!(state.is_open());
    assert!(!state.busy());
    assert_eq!(refused_of(&state), vec![UserId::from("@ann:lattice.test")]);
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn people_already_in_the_room_cannot_be_picked() {
    let members = [
        member("@bob:lattice.test", MemberState::Joined),
        member("@ann:lattice.test", MemberState::Invited),
        member("@carol:lattice.test", MemberState::Left),
    ];
    let mut state = invite_answered(
        &members,
        "ann",
        vec![
            hit("@ann:lattice.test", Some("Ann")),
            hit("@bob:lattice.test", Some("Bob")),
            hit("@carol:lattice.test", Some("Carol")),
        ],
    );
    let _ = state.update(Message::Pick(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert!(state.picks.is_empty());
    assert_eq!(
        state.presence(&UserId::from("@bob:lattice.test")),
        Some(Presence::InRoom)
    );
    assert_eq!(
        state.presence(&UserId::from("@ann:lattice.test")),
        Some(Presence::Invited)
    );
    assert_eq!(state.presence(&UserId::from("@carol:lattice.test")), None);
    let _ = state.update(Message::Pick(UserId::from("@carol:lattice.test")));
    assert_eq!(
        picked_users(&state),
        vec![UserId::from("@carol:lattice.test")]
    );
}

#[test]
fn the_hint_shows_exactly_while_go_is_off() {
    let mut state = answered("ann", vec![hit("@ann:lattice.test", Some("Ann"))]);
    assert!(!state.can_go());
    assert_eq!(
        state.hint().as_deref(),
        Some(t!("w11-start-dm-hint").as_str())
    );
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert!(state.can_go());
    assert_eq!(state.hint(), None);
    let _ = state.update(Message::Go);
    assert!(state.busy());
    assert_eq!(state.hint(), None, "the spinner says why Go is off");
}

#[test]
fn the_invite_hint_shows_until_someone_is_picked() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    assert_eq!(
        state.hint().as_deref(),
        Some(t!("w11-invite-hint").as_str())
    );
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    assert_eq!(state.hint(), None);
    let _ = state.update(Message::Unpick(UserId::from("@ann:lattice.test")));
    assert!(state.hint().is_some());
}

#[test]
fn no_hint_while_the_dialog_is_closed() {
    let mut state = State::default();
    assert_eq!(state.hint(), None);
    state.open();
    assert!(state.hint().is_some());
    state.cancel();
    assert_eq!(state.hint(), None);
}

#[test]
fn opening_the_dialog_again_is_direct_mode() {
    let mut state = invite_answered(&[], "ann", ann_and_bob());
    let _ = state.update(Message::Pick(UserId::from("@ann:lattice.test")));
    state.cancel();
    assert!(!state.is_open());
    state.open();
    assert!(matches!(state.mode, Mode::Direct));
    assert!(state.picks.is_empty());
    assert_eq!(state.title(), t!("w11-start-dm-title"));
}
