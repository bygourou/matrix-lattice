use super::*;

#[test]
fn set_room_other_room_resets_page_and_members() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::Filter("bo".to_owned()));
    let _ = state.update(Message::OpenMember(UserId::from("@bob:lattice.test")));
    assert_eq!(state.page, Page::Member(UserId::from("@bob:lattice.test")));

    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );

    assert_eq!(state.page, Page::Summary);
    assert!(state.filter.is_empty());
    assert!(state.members().is_empty());
}

#[test]
fn set_room_same_id_keeps_page_and_filter_and_updates_summary() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::Filter("bo".to_owned()));

    let mut renamed = room("!a:lattice.test");
    renamed.name = "Renamed".to_owned();
    state.set_room(Some(RoomId::from("!a:lattice.test")), Some(renamed));

    assert_eq!(state.page, Page::People);
    assert_eq!(state.filter, "bo");
    assert_eq!(state.members().len(), 4);
    assert_eq!(
        state.summary().map(|summary| summary.name.as_str()),
        Some("Renamed")
    );
}

#[test]
fn set_room_without_summary_keeps_members_and_the_id() {
    let mut state = panel(sample());

    state.set_room(Some(RoomId::from("!a:lattice.test")), None);

    assert_eq!(state.members().len(), 4);
    assert!(state.summary().is_none());
    assert_eq!(state.room(), Some(&RoomId::from("!a:lattice.test")));
}

#[test]
fn error_of_a_tracked_request_is_shown() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
    let _ = state.update(Message::ConfirmAction);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::KickUser { request, .. })] => *request,
        other => panic!("expected one KickUser, got {other:?}"),
    };

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.failed);
}

#[test]
fn error_of_an_untracked_request_is_not_shown() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let _ = state.update(Message::AskKick(UserId::from("@carol:lattice.test")));
    let _ = state.update(Message::ConfirmAction);
    let _ = state.take_outbox();

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(RequestId::next()),
        kind: ErrorKind::Network,
    });
    assert!(!state.failed);

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: None,
        kind: ErrorKind::Network,
    });
    assert!(!state.failed);
}

#[test]
fn moderate_refuses_a_member_who_left() {
    let mut members = sample();
    members.push(member(
        "@dan:lattice.test",
        Some("Dan"),
        0,
        MemberState::Left,
    ));
    let mut state = panel(members);
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let dan = UserId::from("@dan:lattice.test");

    let _ = state.update(Message::AskKick(dan.clone()));
    let _ = state.update(Message::AskBan(dan));
    let _ = state.update(Message::ConfirmAction);

    assert!(state.take_outbox().is_empty());
}

#[test]
fn people_list_applies_member_diffs() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    assert_eq!(
        people_ids(&state),
        [
            "@alice:lattice.test",
            "@bob:lattice.test",
            "@carol:lattice.test",
            "@dave:lattice.test",
        ]
    );

    // Carol leaves the room: her row goes, the rest keep their order.
    state.on_members(ListDiff::Remove { index: 2 });
    assert_eq!(
        people_ids(&state),
        [
            "@alice:lattice.test",
            "@bob:lattice.test",
            "@dave:lattice.test",
        ]
    );

    // Eve joins: a joined member lands before the invited section.
    state.on_members(ListDiff::Insert {
        index: 3,
        value: member("@eve:lattice.test", Some("Eve"), 0, MemberState::Joined),
    });
    assert_eq!(
        people_ids(&state),
        [
            "@alice:lattice.test",
            "@bob:lattice.test",
            "@eve:lattice.test",
            "@dave:lattice.test",
        ]
    );
    let sections: Vec<MemberState> = state
        .people
        .state()
        .items()
        .iter()
        .filter_map(|row| match row {
            crate::screens::right_panel::people::Row::Section(section) => Some(*section),
            crate::screens::right_panel::people::Row::Member(_) => None,
        })
        .collect();
    assert_eq!(sections, [MemberState::Joined, MemberState::Invited]);
}

#[test]
fn people_rebuild_with_equal_rows_keeps_generation() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let generation = state.people.list.generation();

    state.refresh_people();
    state.on_members(ListDiff::Set {
        index: 0,
        value: sample()[0].clone(),
    });
    assert_eq!(state.people.list.generation(), generation);

    // A real change does go through.
    state.on_members(ListDiff::Remove { index: 0 });
    assert_ne!(state.people.list.generation(), generation);
}

#[test]
fn people_offset_is_zero_after_room_or_filter_change() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let generation = state.people.list.generation();
    let _ = state.people.list.update(virtual_list::Message::Measured {
        generation,
        index: 0,
        height: 40.0,
    });
    let _ = state.people.list.scroll_to(2);
    assert!(state.people.list.offset() > 0.0);

    let _ = state.update(Message::Filter("a".to_owned()));
    assert_eq!(state.people.list.offset(), 0.0);

    let _ = state.people.list.scroll_to(2);
    assert!(state.people.list.offset() > 0.0);
    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );
    assert_eq!(state.people.list.offset(), 0.0);
}

#[test]
fn filter_matches_name_and_id() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);

    let _ = state.update(Message::Filter("ALI".to_owned()));
    assert_eq!(people_ids(&state), ["@alice:lattice.test"]);

    let _ = state.update(Message::Filter("bob:latt".to_owned()));
    assert_eq!(people_ids(&state), ["@bob:lattice.test"]);

    // A member without a display name matches on the user ID.
    let _ = state.update(Message::Filter("CAROL".to_owned()));
    assert_eq!(people_ids(&state), ["@carol:lattice.test"]);

    let _ = state.update(Message::Filter(String::new()));
    assert_eq!(people_ids(&state).len(), 4);
}

#[test]
fn people_hides_banned_and_left() {
    let state_members = vec![
        member("@zed:lattice.test", Some("Zed"), 0, MemberState::Invited),
        member("@bob:lattice.test", Some("Bob"), 50, MemberState::Joined),
        member("@carol:lattice.test", Some("Carol"), 0, MemberState::Banned),
        member("@dan:lattice.test", Some("Dan"), 0, MemberState::Left),
        member("@erin:lattice.test", Some("Erin"), 0, MemberState::Knocking),
        member(
            "@alice:lattice.test",
            Some("Alice"),
            100,
            MemberState::Joined,
        ),
    ];
    let mut state = panel(state_members);
    let _ = state.update(Message::OpenPeople);

    // Joined first, then invited; banned, left and knocking members are not listed.
    assert_eq!(
        people_ids(&state),
        [
            "@bob:lattice.test",
            "@alice:lattice.test",
            "@zed:lattice.test"
        ]
    );
}

#[test]
fn start_dm_pushes_create_dm() {
    let mut state = panel(sample());
    let bob = UserId::from("@bob:lattice.test");

    let _ = state.update(Message::StartDm(bob.clone()));

    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { user, .. })] => assert_eq!(user, &bob),
        other => panic!("expected one CreateDm, got {other:?}"),
    }
}

#[test]
fn share_link_asks_the_app_to_copy_the_user_link() {
    let mut state = panel(sample());
    let bob = UserId::from("@bob:lattice.test");

    let _ = state.update(Message::ShareLink(bob.clone()));

    match state.take_intents().as_slice() {
        [Intent::CopyUserLink(user)] => assert_eq!(user, &bob),
        other => panic!("expected one CopyUserLink, got {other:?}"),
    }
}

/// Sends "Send message" to bob and returns the request of the `CreateDm` it queued.
fn send_message_to_bob(state: &mut State) -> RequestId {
    let _ = state.update(Message::StartDm(UserId::from("@bob:lattice.test")));
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::CreateDm { request, .. })] => *request,
        other => panic!("expected one CreateDm, got {other:?}"),
    }
}

/// The rooms the panel asked the app to open, in order.
fn opened_rooms(state: &mut State) -> Vec<String> {
    state
        .take_intents()
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::OpenRoom(room) => Some(room.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn send_message_opens_the_existing_direct_message() {
    let mut state = panel(sample());
    let request = send_message_to_bob(&mut state);

    // The core answers with the DM it found (no room is created): it opens.
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: true,
    }));

    assert_eq!(opened_rooms(&mut state), ["!dm:lattice.test"]);
    assert!(state.take_outbox().is_empty(), "nothing else is asked");
}

#[test]
fn send_message_opens_the_new_direct_message() {
    let mut state = panel(sample());
    let request = send_message_to_bob(&mut state);

    // No DM with bob yet: the core created one, and the panel opens it once it is ready.
    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!new:lattice.test"),
        existed: false,
    }));

    assert_eq!(opened_rooms(&mut state), ["!new:lattice.test"]);
}

#[test]
fn send_message_answer_opens_the_room_once() {
    let mut state = panel(sample());
    let request = send_message_to_bob(&mut state);
    let ready = Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: true,
    });

    state.on_event(&ready);
    state.on_event(&ready);

    assert_eq!(opened_rooms(&mut state), ["!dm:lattice.test"]);
}

#[test]
fn direct_message_answer_of_another_request_opens_nothing() {
    let mut state = panel(sample());
    let _ = send_message_to_bob(&mut state);

    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request: RequestId::next(),
        room: RoomId::from("!dm:lattice.test"),
        existed: true,
    }));

    assert!(opened_rooms(&mut state).is_empty());
}

#[test]
fn send_message_error_opens_nothing_and_shows_on_the_panel() {
    let mut state = panel(sample());
    let request = send_message_to_bob(&mut state);

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(opened_rooms(&mut state).is_empty());
    assert!(state.failed, "the failure is shown on the member page");
}

#[test]
fn send_message_answer_after_switching_rooms_opens_nothing() {
    let mut state = panel(sample());
    let request = send_message_to_bob(&mut state);
    state.set_room(
        Some(RoomId::from("!b:lattice.test")),
        Some(room("!b:lattice.test")),
    );

    state.on_event(&Event::Rooms(RoomsEvt::DmReady {
        request,
        room: RoomId::from("!dm:lattice.test"),
        existed: true,
    }));

    assert!(opened_rooms(&mut state).is_empty());
}

#[test]
fn may_moderate_false_without_power() {
    let mut state = panel(sample());
    let bob = sample()[1].clone();

    // Carol has power 0: no kick or ban, and nothing is sent.
    state.set_own_user(Some(UserId::from("@carol:lattice.test")));
    assert!(!state.can_moderate(&bob));
    let _ = state.update(Message::AskKick(bob.id.clone()));
    let _ = state.update(Message::AskBan(bob.id.clone()));
    let _ = state.update(Message::ConfirmAction);
    assert!(state.take_outbox().is_empty());
    assert!(state.confirm.is_none());

    // Until the app tells us who we are, nothing is allowed either.
    state.set_own_user(None);
    assert!(!state.can_moderate(&sample()[2]));
}

#[test]
fn may_moderate_true_with_higher_power() {
    let mut state = panel(sample());
    let alice = sample()[0].clone();
    let bob = sample()[1].clone();
    let carol = sample()[2].clone();
    state.set_own_user(Some(bob.id.clone()));

    // Bob (50) may act on Carol (0), not on Alice (100), nor on himself.
    assert!(state.can_moderate(&carol));
    assert!(!state.can_moderate(&alice));
    assert!(!state.can_moderate(&bob));

    let _ = state.update(Message::AskKick(carol.id.clone()));
    assert!(state.take_outbox().is_empty());
    let _ = state.update(Message::ConfirmAction);
    match state.take_outbox().as_slice() {
        [
            Command::Rooms(RoomsCmd::KickUser {
                room, user, reason, ..
            }),
        ] => {
            assert_eq!(room, &RoomId::from("!a:lattice.test"));
            assert_eq!(user, &carol.id);
            assert!(reason.is_none());
        }
        other => panic!("expected one KickUser, got {other:?}"),
    }

    let _ = state.update(Message::AskBan(carol.id.clone()));
    let _ = state.update(Message::ConfirmAction);
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::BanUser { user, .. })] => assert_eq!(user, &carol.id),
        other => panic!("expected one BanUser, got {other:?}"),
    }
}

#[test]
fn kick_asks_confirm_before_sending() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::AskKick(carol.clone()));

    assert!(state.take_outbox().is_empty());
    assert_eq!(state.confirm, Some(Confirm::Kick(carol)));
}

#[test]
fn kick_confirm_sends_trimmed_reason() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::AskKick(carol.clone()));
    let _ = state.update(Message::Reason("  spam  ".to_owned()));
    let _ = state.update(Message::ConfirmAction);

    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::KickUser { user, reason, .. })] => {
            assert_eq!(user, &carol);
            assert_eq!(reason.as_deref(), Some("spam"));
        }
        other => panic!("expected one KickUser, got {other:?}"),
    }
    assert!(state.confirm.is_none());
}

#[test]
fn ban_confirm_empty_reason_is_none() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::AskBan(carol.clone()));
    let _ = state.update(Message::Reason("   ".to_owned()));
    let _ = state.update(Message::ConfirmAction);

    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::BanUser { user, reason, .. })] => {
            assert_eq!(user, &carol);
            assert!(reason.is_none());
        }
        other => panic!("expected one BanUser, got {other:?}"),
    }
}

#[test]
fn back_cancels_confirm() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::OpenMember(carol.clone()));
    // The member page also asks the ignored users: not what this test is about.
    let _ = state.take_outbox();
    let _ = state.update(Message::AskKick(carol));
    let _ = state.update(Message::Reason("spam".to_owned()));

    let _ = state.update(Message::Back);
    let _ = state.update(Message::ConfirmAction);

    assert_eq!(state.page, Page::People);
    assert!(state.confirm.is_none());
    assert!(state.reason.is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn power_change_sends_set_user_power_level() {
    let mut state = panel(sample());
    state.set_own_user(Some(UserId::from("@alice:lattice.test")));
    let carol = UserId::from("@carol:lattice.test");
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::OpenMember(carol.clone()));
    // The member page also asks the ignored users: not what this test is about.
    let _ = state.take_outbox();

    let _ = state.update(Message::SetPower(carol.clone(), 50));

    match state.take_outbox().as_slice() {
        [
            Command::Rooms(RoomsCmd::SetUserPowerLevel {
                room, user, level, ..
            }),
        ] => {
            assert_eq!(room, &RoomId::from("!a:lattice.test"));
            assert_eq!(user, &carol);
            assert_eq!(*level, 50);
        }
        other => panic!("expected one SetUserPowerLevel, got {other:?}"),
    }
}

#[test]
fn power_editor_only_for_members_below_us() {
    let mut members = sample();
    members[2].power_level = 50;
    let mut state = panel(members.clone());
    state.set_own_user(Some(UserId::from("@bob:lattice.test")));
    let carol = members[2].clone();

    // Carol is at our level: no dropdown.
    assert!(state.power_editor(&carol).is_none());
    // We are not editing ourselves either.
    assert!(state.power_editor(&members[1]).is_none());

    // Below us: the dropdown is there, with our level as the ceiling.
    let mut low = carol.clone();
    low.power_level = 0;
    assert_eq!(state.power_editor(&low), Some(50));
}

#[test]
fn member_page_has_back() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::OpenMember(UserId::from("@bob:lattice.test")));

    assert!(state.has_back());
    assert_eq!(state.page_title(), "Bob");
}

#[test]
fn member_removed_falls_back_to_people() {
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let bob = UserId::from("@bob:lattice.test");
    let _ = state.update(Message::OpenMember(bob.clone()));
    assert_eq!(state.page, Page::Member(bob.clone()));

    // Bob is at index 1 of the member list.
    state.on_members(ListDiff::Remove { index: 1 });
    assert_eq!(state.page, Page::People);

    // A member who leaves (state change, still in the list) also falls back.
    let mut state = panel(sample());
    let _ = state.update(Message::OpenPeople);
    let _ = state.update(Message::OpenMember(bob.clone()));
    state.on_members(ListDiff::Set {
        index: 1,
        value: member("@bob:lattice.test", Some("Bob"), 50, MemberState::Left),
    });
    assert_eq!(state.page, Page::People);
}
