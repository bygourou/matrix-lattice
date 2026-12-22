use super::*;

/// A joined room with the given ID and name.
fn room(id: &str, name: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        topic: None,
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space: false,
        member_count: 2,
        membership: Membership::Joined,
    }
}

/// A dialog open on `rooms`, with `query` typed.
fn typed(rooms: &[RoomSummary], query: &str) -> State {
    let mut state = State::default();
    state.open(rooms, &[]);
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    state
}

/// A space of the space bar.
fn space(id: &str, name: &str, invited: bool) -> SpaceSummary {
    SpaceSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        topic: None,
        parents: Vec::new(),
        children_count: 0,
        unread_count: 0,
        highlight_count: 0,
        order: None,
        invited,
    }
}

/// The room, person and public room results shown, in order (not the search shortcuts).
fn choices(state: &State) -> Vec<Choice> {
    state
        .rows()
        .map(|row| row.choice.clone())
        .filter(|choice| {
            matches!(
                choice,
                Choice::Room(_) | Choice::Person(_) | Choice::Public(_)
            )
        })
        .collect()
}

/// The requests of the people and directory searches in the outbox, which must hold
/// exactly those two.
fn searches(state: &mut State) -> (RequestId, RequestId) {
    let commands = state.take_outbox();
    let [
        Command::Rooms(RoomsCmd::SearchUsers { request: users, .. }),
        Command::Rooms(RoomsCmd::SearchDirectory {
            request: directory, ..
        }),
    ] = commands.as_slice()
    else {
        panic!("expected the two searches, got {commands:?}");
    };
    (*users, *directory)
}

fn user(id: &str, name: Option<&str>) -> UserHit {
    UserHit {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: None,
    }
}

fn public(id: &str, alias: Option<&str>) -> DirectoryRoom {
    DirectoryRoom {
        room: RoomId::from(id),
        name: Some(format!("Public {id}")),
        topic: None,
        alias: alias.map(str::to_owned),
        avatar: None,
        member_count: 3,
        guest_can_join: false,
        world_readable: true,
        room_type: None,
    }
}

fn users_answer(request: RequestId, users: Vec<UserHit>) -> Event {
    Event::Rooms(RoomsEvt::UserSearchResults { request, users })
}

fn directory_answer(request: RequestId, rooms: Vec<DirectoryRoom>) -> Event {
    Event::Rooms(RoomsEvt::DirectoryPage {
        request,
        rooms,
        next_batch: None,
    })
}

fn search_error(request: RequestId) -> Event {
    Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }
}

#[test]
fn query_filters_rooms_case_insensitively() {
    let rooms = [
        room("!design:x", "Design review"),
        room("!team:x", "Team Lattice"),
    ];
    let state = typed(&rooms, "DESIGN");
    assert_eq!(
        choices(&state),
        vec![Choice::Room(RoomId::from("!design:x"))]
    );
}

#[test]
fn short_query_sends_no_search() {
    let mut state = typed(&[room("!a:x", "Alpha")], "a");
    assert!(state.take_outbox().is_empty());
}

#[test]
fn search_queues_users_and_directory() {
    let mut state = typed(&[], "alice");
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(matches!(
        &commands[0],
        Command::Rooms(RoomsCmd::SearchUsers { term, limit, .. })
            if term == "alice" && *limit == MAX_PEOPLE as u64
    ));
    assert!(matches!(
        &commands[1],
        Command::Rooms(RoomsCmd::SearchDirectory { term, server: None, .. })
            if term == "alice"
    ));
}

#[test]
fn stale_results_are_ignored() {
    let mut state = typed(&[], "ali");
    let (old_users, old_directory) = searches(&mut state);
    let _ = state.update(Message::QueryChanged("alic".to_owned()));
    let (users, _directory) = searches(&mut state);

    state.on_event(&users_answer(old_users, vec![user("@old:x", None)]));
    state.on_event(&directory_answer(
        old_directory,
        vec![public("!old:x", None)],
    ));
    assert!(state.people.is_empty());
    assert!(state.public.is_empty());

    state.on_event(&users_answer(users, vec![user("@new:x", None)]));
    assert_eq!(state.people.len(), 1);
    assert_eq!(state.people[0].id, UserId::from("@new:x"));
}

#[test]
fn enter_opens_highlighted_room() {
    let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
    let mut state = typed(&rooms, "a");
    let _ = state.update(Message::MoveDown);
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!b:x")))
    );
    assert!(!state.is_open());
}

#[test]
fn arrow_down_wraps() {
    let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
    let mut state = typed(&rooms, "a");
    // The last row is the Messages shortcut.
    let _ = state.update(Message::MoveUp);
    assert_eq!(state.highlighted(), Some(&Choice::Messages));
    // Down from the last row wraps to the first room.
    let _ = state.update(Message::MoveDown);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Room(RoomId::from("!a:x")))
    );
    let _ = state.update(Message::MoveDown);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Room(RoomId::from("!b:x")))
    );
}

#[test]
fn arrows_and_enter_reach_the_search_shortcuts_without_results() {
    let mut state = typed(&[], "zzz");
    let _ = searches(&mut state);
    // The shortcuts start with public spaces; one step up wraps to Messages.
    assert_eq!(state.highlighted(), Some(&Choice::SearchPublicSpaces));
    let _ = state.update(Message::MoveUp);
    assert_eq!(state.highlighted(), Some(&Choice::Messages));
    let _ = state.update(Message::Submit);
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchMessages("zzz".to_owned()))
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn new_query_resets_the_highlight() {
    let rooms = [room("!a:x", "Alpha"), room("!b:x", "Beta")];
    let mut state = typed(&rooms, "a");
    let _ = state.update(Message::MoveDown);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Room(RoomId::from("!b:x")))
    );
    let _ = state.update(Message::QueryChanged("al".to_owned()));
    assert_eq!(state.highlight, None);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Room(RoomId::from("!a:x")))
    );
}

#[test]
fn highlight_follows_the_chosen_row_when_results_arrive() {
    let mut state = typed(&[], "al");
    let (users, directory) = searches(&mut state);
    state.on_event(&directory_answer(
        directory,
        vec![
            public("!one:x", Some("#one:x")),
            public("!two:x", Some("#two:x")),
        ],
    ));
    let _ = state.update(Message::MoveDown);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Public(RoomId::from("!two:x")))
    );

    // The people answer arrives later and is shown above the public rooms.
    state.on_event(&users_answer(users, vec![user("@alice:x", Some("Alice"))]));
    assert_eq!(choices(&state).len(), 3, "three results");
    assert_eq!(
        state.highlighted(),
        Some(&Choice::Public(RoomId::from("!two:x")))
    );

    let _ = state.update(Message::Submit);
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::JoinRoom { target, .. })] => {
            assert_eq!(target, "#two:x");
        }
        other => panic!("expected one JoinRoom, got {other:?}"),
    }
}

#[test]
fn escape_closes() {
    let mut state = typed(&[room("!a:x", "Alpha")], "al");
    let _ = state.update(Message::Escape);
    assert!(!state.is_open());
    assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    assert!(state.query.is_empty());
    assert!(state.rooms.is_empty());
}

#[test]
fn escape_while_opening_ignores_the_later_join() {
    let mut state = typed(&[], "club");
    let (_, directory) = searches(&mut state);
    state.on_event(&directory_answer(
        directory,
        vec![public("!club:x", Some("#club:x"))],
    ));
    let _ = state.update(Message::Activate(Choice::Public(RoomId::from("!club:x"))));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::JoinRoom { request, .. })] => *request,
        other => panic!("expected one JoinRoom, got {other:?}"),
    };

    let _ = state.update(Message::Escape);
    assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    state.on_event(&Event::Rooms(RoomsEvt::Joined {
        request,
        room: RoomId::from("!club:x"),
    }));
    assert_eq!(state.take_outcome(), None);
    assert!(!state.is_open());
}

#[test]
fn person_choice_waits_for_dm_ready() {
    let mut state = typed(&[], "alice");
    let (users, _) = searches(&mut state);
    state.on_event(&users_answer(users, vec![user("@alice:x", Some("Alice"))]));
    let _ = state.update(Message::Activate(Choice::Person(UserId::from("@alice:x"))));

    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, user })] => {
            assert_eq!(user, &UserId::from("@alice:x"));
            *request
        }
        other => panic!("expected one CreateDm, got {other:?}"),
    };
    assert!(state.is_open());
    assert_eq!(state.take_outcome(), None);

    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request: RequestId::next(),
        room: RoomId::from("!stale:x"),
        existed: false,
    }));
    assert_eq!(state.take_outcome(), None);

    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:x"),
        existed: false,
    }));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!dm:x")))
    );
    assert!(!state.is_open());
}

#[test]
fn public_room_already_joined_not_repeated() {
    let rooms = [room("!design:x", "Design review")];
    let mut state = typed(&rooms, "design");
    let (_, directory) = searches(&mut state);
    state.on_event(&directory_answer(
        directory,
        vec![
            public("!design:x", Some("#design:x")),
            public("!other:x", None),
        ],
    ));
    assert_eq!(
        choices(&state),
        vec![
            Choice::Room(RoomId::from("!design:x")),
            Choice::Public(RoomId::from("!other:x")),
        ]
    );
}

#[test]
fn joined_space_is_not_suggested_as_public_room() {
    let mut space = room("!space:x", "Design space");
    space.is_space = true;
    let mut state = typed(&[space], "design");
    let (_, directory) = searches(&mut state);
    state.on_event(&directory_answer(
        directory,
        vec![
            public("!space:x", Some("#space:x")),
            public("!other:x", None),
        ],
    ));
    assert_eq!(
        choices(&state),
        vec![Choice::Public(RoomId::from("!other:x"))]
    );
}

#[test]
fn joined_rooms_come_first_and_at_most_eight() {
    let rooms: Vec<RoomSummary> = (0..10)
        .map(|i| {
            let mut summary = room(&format!("!n{i}:x"), &format!("Note {i}"));
            if i < 4 {
                summary.membership = Membership::Invited;
            }
            summary
        })
        .collect();
    let state = typed(&rooms, "note");
    let expected: Vec<Choice> = [4, 5, 6, 7, 8, 9, 0, 1]
        .into_iter()
        .map(|i| Choice::Room(RoomId::from(format!("!n{i}:x").as_str())))
        .collect();
    assert_eq!(choices(&state), expected);
}

#[test]
fn people_capped_at_five() {
    let mut state = typed(&[], "al");
    let (users, directory) = searches(&mut state);
    let hits: Vec<UserHit> = (0..7).map(|i| user(&format!("@u{i}:x"), None)).collect();
    state.on_event(&users_answer(users, hits));
    state.on_event(&directory_answer(directory, Vec::new()));
    let people = choices(&state)
        .into_iter()
        .filter(|choice| matches!(choice, Choice::Person(_)))
        .count();
    assert_eq!(people, MAX_PEOPLE);
}

#[test]
fn public_rooms_capped_at_five() {
    let mut state = typed(&[], "club");
    let (_, directory) = searches(&mut state);
    let rooms: Vec<DirectoryRoom> = (0..7).map(|i| public(&format!("!p{i}:x"), None)).collect();
    state.on_event(&directory_answer(directory, rooms));
    assert_eq!(choices(&state).len(), MAX_PUBLIC);
}

#[test]
fn public_row_shows_the_member_count_next_to_the_alias() {
    let mut room = public("!p1:x", Some("#lounge:x"));
    room.member_count = 1;
    assert_eq!(public_row(&room).detail, "#lounge:x · 1 member");
    room.member_count = 12;
    assert_eq!(public_row(&room).detail, "#lounge:x · 12 members");
    room.alias = None;
    assert_eq!(public_row(&room).detail, "12 members");
}

#[test]
fn public_choice_waits_for_joined_and_joins_by_alias() {
    let mut state = typed(&[], "club");
    let (_, directory) = searches(&mut state);
    state.on_event(&directory_answer(
        directory,
        vec![public("!club:x", Some("#club:x"))],
    ));
    let _ = state.update(Message::Activate(Choice::Public(RoomId::from("!club:x"))));
    let request = match state.take_outbox().as_slice() {
        [
            Command::Rooms(RoomsCmd::JoinRoom {
                request,
                target,
                via,
            }),
        ] => {
            assert_eq!(target, "#club:x");
            assert_eq!(via, &vec!["x".to_owned()]);
            *request
        }
        other => panic!("expected one JoinRoom, got {other:?}"),
    };
    state.on_event(&Event::Rooms(RoomsEvt::Joined {
        request,
        room: RoomId::from("!club:x"),
    }));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!club:x")))
    );
}

#[test]
fn failed_opening_shows_error_and_keeps_dialog() {
    let mut state = typed(&[], "alice");
    let (users, _) = searches(&mut state);
    state.on_event(&users_answer(users, vec![user("@alice:x", None)]));
    let _ = state.update(Message::Activate(Choice::Person(UserId::from("@alice:x"))));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
        other => panic!("expected one CreateDm, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.is_open());
    assert!(state.failed);
    assert!(state.pending.is_none());
    assert_eq!(state.take_outcome(), None);
}

#[test]
fn failed_search_counts_as_no_results() {
    let mut state = typed(&[], "alice");
    let (users, directory) = searches(&mut state);
    state.on_event(&search_error(users));
    assert!(state.searching(), "the directory search is still awaited");
    assert!(!state.shows_no_results());

    state.on_event(&search_error(directory));
    assert!(!state.searching());
    assert!(state.shows_no_results());
    assert!(!state.failed, "a failed search is not a failed opening");
}

#[test]
fn no_match_and_answered_shows_no_results() {
    let mut state = typed(&[room("!a:x", "Alpha")], "zzz");
    let (users, directory) = searches(&mut state);
    assert!(state.searching());
    state.on_event(&users_answer(users, Vec::new()));
    state.on_event(&directory_answer(directory, Vec::new()));
    assert!(!state.searching());
    assert!(!state.has_matches());
    assert!(state.shows_no_results());
}

#[test]
fn message_shortcut_searches_the_query_when_no_room_matches() {
    let mut state = typed(&[], "polish");
    let (users, directory) = searches(&mut state);
    state.on_event(&users_answer(users, Vec::new()));
    state.on_event(&directory_answer(directory, Vec::new()));
    assert!(state.shows_no_results());
    let _ = state.update(Message::Activate(Choice::Messages));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchMessages("polish".to_owned()))
    );
}

#[test]
fn message_row_is_not_a_match() {
    let mut state = typed(&[], "zzz");
    let (users, directory) = searches(&mut state);
    assert!(!state.has_matches());
    assert!(state.searching());
    state.on_event(&users_answer(users, Vec::new()));
    state.on_event(&directory_answer(directory, Vec::new()));
    assert!(state.shows_no_results());
}

#[test]
fn blank_query_shows_search_for_and_no_room_or_person_results() {
    let state = typed(&[room("!a:x", "Alpha")], "   ");
    assert!(choices(&state).is_empty());
    assert!(state.rows().any(|row| row.choice == Choice::Messages));
}

#[test]
fn no_results_hidden_below_min_chars_without_local_match() {
    let state = typed(&[room("!a:x", "Alpha")], "q");
    assert!(!state.shows_no_results());
    let state = typed(&[room("!a:x", "Alpha")], "al");
    assert!(!state.sections.is_empty());
    assert!(!state.shows_no_results());
}

#[test]
fn joined_and_invited_spaces_are_found_like_rooms() {
    let mut state = State::default();
    state.open(
        &[room("!a:x", "Design")],
        &[
            space("!rv:x", "rv space", false),
            space("!club:x", "RV club", true),
        ],
    );
    let _ = state.update(Message::QueryChanged("rv".to_owned()));

    assert_eq!(
        choices(&state),
        [
            Choice::Room(RoomId::from("!rv:x")),
            Choice::Room(RoomId::from("!club:x")),
        ]
    );
}

#[test]
fn space_is_not_suggested_as_a_public_room() {
    let mut state = State::default();
    state.open(&[], &[space("!rv:x", "rv space", false)]);
    let _ = state.update(Message::QueryChanged("rv".to_owned()));
    let (_, directory) = searches(&mut state);
    state.on_event(&directory_answer(directory, vec![public("!rv:x", None)]));

    assert_eq!(choices(&state), [Choice::Room(RoomId::from("!rv:x"))]);
}

/// A switcher open on Alpha and Beta, with the PreloadOnHover mod on.
fn preload_open() -> State {
    let rooms = [room("!alpha:x", "Alpha"), room("!beta:x", "Beta")];
    let mut state = State::default();
    state.set_preload_on_hover(true);
    state.open(&rooms, &[]);
    // A query long enough to show the rooms; the search commands are not needed here.
    state.query = "a".to_owned();
    state.refresh();
    state
}

#[test]
fn highlighted_room_is_preloaded_after_the_dwell() {
    let mut state = preload_open();
    let since = state.dwell.as_ref().expect("a dwell runs").since;
    assert_eq!(
        state.dwell.as_ref().expect("a dwell").room.as_str(),
        "!alpha:x"
    );

    let _ = state.update(Message::DwellTick(since + Duration::from_millis(100)));
    assert!(state.take_outbox().is_empty(), "preloads before the dwell");

    let _ = state.update(Message::DwellTick(since + PRELOAD_DWELL));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!alpha:x"),
            aggressiveness: PreloadAggressiveness::Balanced,
        })]
    );
    let _ = state.update(Message::DwellTick(since + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty(), "a second preload goes out");
}

#[test]
fn moving_the_highlight_restarts_the_dwell_on_the_new_room() {
    let mut state = preload_open();
    let _ = state.update(Message::MoveDown);
    let dwell = state.dwell.as_ref().expect("a dwell runs").clone();
    assert_eq!(dwell.room.as_str(), "!beta:x");

    let _ = state.update(Message::DwellTick(dwell.since + PRELOAD_DWELL));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!beta:x"),
            aggressiveness: PreloadAggressiveness::Balanced,
        })]
    );
}

#[test]
fn light_dwell_waits_longer_before_preloading() {
    let rooms = [room("!alpha:x", "Alpha")];
    let mut state = State::default();
    state.set_preload_on_hover(true);
    state.set_preload_aggressiveness(PreloadAggressiveness::Light);
    state.open(&rooms, &[]);
    // The empty query shows the Spotlight sections: a query shows the room.
    let _ = state.take_outbox();
    state.query = "a".to_owned();
    state.refresh();
    let since = state.dwell.as_ref().expect("a dwell runs").since;

    let _ = state.update(Message::DwellTick(since + PRELOAD_DWELL));
    assert!(
        state.take_outbox().is_empty(),
        "the light dwell passed early"
    );

    let _ = state.update(Message::DwellTick(since + PRELOAD_DWELL_LIGHT));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!alpha:x"),
            aggressiveness: PreloadAggressiveness::Light,
        })]
    );
}

#[test]
fn aggressive_highlight_preloads_at_once() {
    let rooms = [room("!alpha:x", "Alpha")];
    let mut state = State::default();
    state.set_preload_on_hover(true);
    state.set_preload_aggressiveness(PreloadAggressiveness::Aggressive);
    state.open(&rooms, &[]);
    // The empty query shows the Spotlight sections: a query shows the room.
    let _ = state.take_outbox();
    state.query = "a".to_owned();
    state.refresh();
    assert!(
        state.dwell.is_none(),
        "an aggressive highlight keeps a dwell"
    );
    assert!(
        state
            .take_outbox()
            .contains(&Command::Timeline(TimelineCmd::Preload {
                room: RoomId::from("!alpha:x"),
                aggressiveness: PreloadAggressiveness::Aggressive,
            })),
        "an aggressive highlight does not preload at once"
    );
}

#[test]
fn highlighted_room_is_not_preloaded_while_the_mod_is_off() {
    let mut state = State::default();
    state.open(&[room("!alpha:x", "Alpha")], &[]);
    state.query = "a".to_owned();
    state.refresh();
    assert!(state.dwell.is_none(), "a dwell runs with the mod off");
    let _ = state.update(Message::DwellTick(Instant::now() + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn the_open_room_is_not_preloaded_by_the_switcher() {
    let mut state = State::default();
    state.set_preload_on_hover(true);
    state.set_open_room(Some(RoomId::from("!alpha:x")));
    state.open(&[room("!alpha:x", "Alpha")], &[]);
    state.query = "a".to_owned();
    state.refresh();
    assert!(state.dwell.is_none(), "a dwell runs for the open room");
    let _ = state.update(Message::DwellTick(Instant::now() + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn closing_the_switcher_cancels_the_dwell() {
    let mut state = preload_open();
    let since = state.dwell.as_ref().expect("a dwell runs").since;
    state.close();
    assert!(state.dwell.is_none());
    let _ = state.update(Message::DwellTick(since + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn choosing_a_joined_room_opens_it() {
    let rooms = [room("!design:x", "Design review")];
    let mut state = typed(&rooms, "design");
    let _ = state.update(Message::Activate(Choice::Room(RoomId::from("!design:x"))));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!design:x")))
    );
    assert!(!state.is_open());
}

#[test]
fn choosing_a_person_with_an_existing_dm_opens_it() {
    let mut state = typed(&[], "gael");
    let (users, _) = searches(&mut state);
    state.on_event(&users_answer(
        users,
        vec![user("@gael:example.org", Some("Gaël"))],
    ));
    let _ = state.update(Message::Activate(Choice::Person(UserId::from(
        "@gael:example.org",
    ))));
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, user })] => {
            assert_eq!(user, &UserId::from("@gael:example.org"));
            *request
        }
        other => panic!("expected one CreateDm, got {other:?}"),
    };
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:example.org"),
        existed: true,
    }));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!dm:example.org")))
    );
}

#[test]
fn choosing_a_person_without_a_dm_starts_one() {
    let mut state = typed(&[], "gael");
    let (users, _) = searches(&mut state);
    state.on_event(&users_answer(
        users,
        vec![user("@gael:example.org", Some("Gaël"))],
    ));
    let _ = state.update(Message::Submit);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, user })] => {
            assert_eq!(user, &UserId::from("@gael:example.org"));
            *request
        }
        other => panic!("expected one CreateDm, got {other:?}"),
    };
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!new-dm:example.org"),
        existed: false,
    }));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!new-dm:example.org")))
    );
}

#[test]
fn choosing_a_joined_or_invited_space_opens_it() {
    for invited in [false, true] {
        let mut state = State::default();
        state.open(
            &[room("!a:x", "Design")],
            &[space("!rv:x", "rv space", invited)],
        );
        let _ = state.update(Message::QueryChanged("rv".to_owned()));
        let _ = state.update(Message::Submit);
        assert_eq!(
            state.take_outcome(),
            Some(Outcome::OpenRoom(RoomId::from("!rv:x")))
        );
    }
}

#[test]
fn empty_query_shows_recents_and_search_for_sections() {
    let mut state = State::default();
    let viewed = [room("!new:x", "Newest"), room("!old:x", "Older")];
    let searched = [room("!searched:x", "Searched")];
    state.set_recents(&viewed, &searched);
    state.open(&[room("!other:x", "Other")], &[]);
    let headings: Vec<&str> = state.sections.iter().map(|s| s.heading.as_str()).collect();
    assert!(headings.contains(&"Recently viewed"), "{headings:?}");
    assert!(headings.contains(&"Recent searches"), "{headings:?}");
    assert!(headings.contains(&"Search for"), "{headings:?}");
    let all: Vec<Choice> = state.rows().map(|row| row.choice.clone()).collect();
    assert_eq!(
        all,
        vec![
            Choice::RecentlyViewed(RoomId::from("!new:x")),
            Choice::RecentlyViewed(RoomId::from("!old:x")),
            Choice::RecentSearch(RoomId::from("!searched:x")),
            Choice::SearchPublicSpaces,
            Choice::SearchPublicRooms,
            Choice::SearchPeople,
            Choice::Messages,
        ]
    );
}

#[test]
fn recently_viewed_is_capped_and_keeps_newest_first_order() {
    let mut state = State::default();
    let viewed: Vec<RoomSummary> = (0..12)
        .map(|i| room(&format!("!r{i}:x"), &format!("Room {i}")))
        .collect();
    state.set_recents(&viewed, &[]);
    state.open(&[], &[]);
    let shown: Vec<Choice> = state
        .rows()
        .map(|row| row.choice.clone())
        .filter(|choice| matches!(choice, Choice::RecentlyViewed(_)))
        .collect();
    assert_eq!(shown.len(), MAX_RECENTLY_VIEWED);
    assert_eq!(shown[0], Choice::RecentlyViewed(RoomId::from("!r0:x")));
}

#[test]
fn choosing_recents_opens_the_room() {
    let mut state = State::default();
    state.set_recents(
        &[room("!viewed:x", "Viewed")],
        &[room("!searched:x", "Searched")],
    );
    state.open(&[], &[]);
    let _ = state.update(Message::Activate(Choice::RecentlyViewed(RoomId::from(
        "!viewed:x",
    ))));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!viewed:x")))
    );

    let mut state = State::default();
    state.set_recents(&[], &[room("!searched:x", "Searched")]);
    let _ = state.update(Message::Activate(Choice::RecentSearch(RoomId::from(
        "!searched:x",
    ))));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::OpenRoom(RoomId::from("!searched:x")))
    );
}

#[test]
fn clearing_recent_searches_empties_them_and_tells_the_app() {
    let mut state = State::default();
    state.set_recents(&[], &[room("!searched:x", "Searched")]);
    state.open(&[], &[]);
    let _ = state.update(Message::ClearRecentSearches);
    assert!(state.recent_searches.is_empty());
    assert!(state.take_recent_searches_cleared());
    assert!(!state.take_recent_searches_cleared());
    assert!(
        state
            .rows()
            .all(|row| !matches!(row.choice, Choice::RecentSearch(_)))
    );
}

#[test]
fn search_for_entries_route_with_the_query() {
    // Choice::SearchPublicSpaces/Rooms and People carry the query; Messages does too.
    let mut state = typed(&[], "gael");
    let _ = state.update(Message::Activate(Choice::SearchPublicSpaces));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchSpaces("gael".to_owned()))
    );
    let mut state = typed(&[], "gael");
    let _ = state.update(Message::Activate(Choice::SearchPublicRooms));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchDirectory("gael".to_owned()))
    );
    let mut state = typed(&[], "gael");
    let _ = state.update(Message::Activate(Choice::SearchPeople));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchPeople("gael".to_owned()))
    );
    let mut state = typed(&[], "gael");
    let _ = state.update(Message::Activate(Choice::Messages));
    assert_eq!(
        state.take_outcome(),
        Some(Outcome::SearchMessages("gael".to_owned()))
    );
}

#[test]
fn keyboard_navigation_covers_recently_viewed_recent_searches_and_search_for() {
    let mut state = State::default();
    state.set_recents(
        &[room("!viewed:x", "Viewed")],
        &[room("!searched:x", "Searched")],
    );
    state.open(&[], &[]);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::RecentlyViewed(RoomId::from("!viewed:x")))
    );
    let _ = state.update(Message::MoveDown);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::RecentSearch(RoomId::from("!searched:x")))
    );
    let _ = state.update(Message::MoveDown);
    assert_eq!(state.highlighted(), Some(&Choice::SearchPublicSpaces));
    let _ = state.update(Message::MoveUp);
    assert_eq!(
        state.highlighted(),
        Some(&Choice::RecentSearch(RoomId::from("!searched:x")))
    );
}
