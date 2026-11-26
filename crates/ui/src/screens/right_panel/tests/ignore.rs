use super::*;

#[test]
fn ignore_refused_while_in_flight() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));

    let _ = state.update(Message::Ignore(UserId::from("@carol:lattice.test")));
    assert_eq!(state.take_outbox().len(), 1);

    let _ = state.update(Message::Ignore(UserId::from("@dave:lattice.test")));
    let _ = state.update(Message::Unignore(UserId::from("@carol:lattice.test")));

    assert!(state.take_outbox().is_empty());
}

#[test]
fn ignore_error_releases_button_and_fails() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::Ignore(carol.clone()));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::IgnoreUser { request, .. })] => *request,
        other => panic!("expected one IgnoreUser, got {other:?}"),
    };

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.failed);
    assert!(!state.is_ignored(&carol));
    let _ = state.update(Message::Ignore(carol));
    assert_eq!(state.take_outbox().len(), 1, "the button is released");
}

#[test]
fn ignored_users_error_shows_failed() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
        other => panic!("expected one GetIgnoredUsers, got {other:?}"),
    };

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.failed);
    assert!(state.ignored_request.is_none());
}

#[test]
fn room_change_drops_ignore_in_flight() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::Ignore(UserId::from("@carol:lattice.test")));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::IgnoreUser { request, .. })] => *request,
        other => panic!("expected one IgnoreUser, got {other:?}"),
    };

    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );
    assert!(state.ignoring.is_none());

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(
        !state.failed,
        "the error of the old room does not mark the new one"
    );
}

#[test]
fn unignore_sends_for_ignored_user() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::OpenMember(carol.clone()));
    let refresh = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
        other => panic!("expected one GetIgnoredUsers, got {other:?}"),
    };
    state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
        request: refresh,
        users: vec![carol.clone()],
    }));

    // The member page offers Unignore for Carol: it is the message sent.
    assert!(state.is_ignored(&carol));
    let _ = state.update(Message::Unignore(carol.clone()));
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnignoreUser { user, .. })] => assert_eq!(user, &carol),
        other => panic!("expected one UnignoreUser, got {other:?}"),
    }
}

#[test]
fn ignore_refused_for_self() {
    let mut state = panel(sample());
    let bob = UserId::from("@bob:lattice.test");
    state.set_own_user(Some(bob.clone()));
    let _ = state.update(Message::OpenMember(bob.clone()));
    // The member page of our own user offers no ignore button: the view hides it for us.
    assert!(state.is_self(&bob));
    let _ = state.take_outbox();

    let _ = state.update(Message::Ignore(bob));

    assert!(state.take_outbox().is_empty());
}

#[test]
fn member_page_requests_ignored_users() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);

    let _ = state.update(Message::OpenMember(UserId::from("@carol:lattice.test")));

    assert_eq!(
        state.page,
        Page::Member(UserId::from("@carol:lattice.test"))
    );
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetIgnoredUsers { .. })] => {}
        other => panic!("expected one GetIgnoredUsers, got {other:?}"),
    }
}

#[test]
fn ignore_sends_command_and_refreshes_on_done() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::Ignore(carol.clone()));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::IgnoreUser { request, user })] => {
            assert_eq!(user, &carol);
            *request
        }
        other => panic!("expected one IgnoreUser, got {other:?}"),
    };

    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    let refresh = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
        other => panic!("expected one GetIgnoredUsers, got {other:?}"),
    };

    state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
        request: refresh,
        users: vec![carol.clone()],
    }));
    assert!(state.is_ignored(&carol));
}
