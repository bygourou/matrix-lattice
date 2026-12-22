use super::*;

/// Moves the form of `state` to its last step, from the details of a private space.
pub(super) fn to_rooms(state: &mut State) {
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateNext);
}

/// A state with the create form open on its last step and `name` typed in it (a private
/// space). The commands are taken.
pub(super) fn creating(name: &str) -> State {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName(name.to_owned()));
    to_rooms(&mut state);
    state.take_outbox();
    state
}

/// A `CreateSpace` command, as the form sent it.
pub(super) struct Sent {
    request: RequestId,
    name: String,
    topic: Option<String>,
    access: RoomAccess,
    alias: Option<String>,
    rooms: Vec<String>,
}

/// The `CreateSpace` commands in `commands`.
pub(super) fn create_requests(commands: &[Command]) -> Vec<Sent> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::CreateSpace {
                request,
                name,
                topic,
                access,
                alias,
                rooms,
            }) => Some(Sent {
                request: *request,
                name: name.clone(),
                topic: topic.clone(),
                access: *access,
                alias: alias.clone(),
                rooms: rooms.clone(),
            }),
            _ => None,
        })
        .collect()
}

#[test]
fn create_disabled_with_empty_name() {
    let mut state = creating("   ");
    let _ = state.update(Message::CreateConfirm);
    assert!(create_requests(&state.take_outbox()).is_empty());
    assert!(state.creating.is_none());
}

#[test]
fn create_confirm_sends_create_space_trimmed() {
    let mut state = creating("  Team  ");
    let _ = state.update(Message::CreateTopic("  ".to_owned()));
    let _ = state.update(Message::CreateConfirm);
    let requests = create_requests(&state.take_outbox());
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].name, "Team");
    assert_eq!(requests[0].topic, None);
    assert_eq!(requests[0].access, RoomAccess::Private);
    assert_eq!(requests[0].alias, None);
    assert_eq!(
        requests[0].rooms,
        vec![
            t!("w11-spaces-create-room-general"),
            t!("w11-spaces-create-room-random"),
        ]
    );
    // Nothing is sent again while the creation waits.
    let _ = state.update(Message::CreateConfirm);
    assert!(create_requests(&state.take_outbox()).is_empty());

    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    let _ = state.update(Message::CreateTopic(" Our space ".to_owned()));
    let _ = state.update(Message::CreateAccess(RoomAccess::Public));
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateAlias(" team ".to_owned()));
    to_rooms(&mut state);
    let _ = state.update(Message::CreateConfirm);
    let requests = create_requests(&state.take_outbox());
    assert_eq!(requests[0].topic.as_deref(), Some("Our space"));
    assert_eq!(requests[0].access, RoomAccess::Public);
    assert_eq!(requests[0].alias.as_deref(), Some("team"));
}

#[test]
fn wizard_starts_on_access_step() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Access)
    );
    // The name is not asked yet: Next goes to the details, and confirm does nothing here.
    let _ = state.update(Message::CreateConfirm);
    assert!(create_requests(&state.take_outbox()).is_empty());
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Details)
    );
}

#[test]
fn details_need_a_name() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateName("  ".to_owned()));
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Details)
    );
}

#[test]
fn public_requires_address() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    // The address follows the name, so the user clears it to have none.
    let _ = state.update(Message::CreateAlias(String::new()));
    let _ = state.update(Message::CreateAccess(RoomAccess::Public));
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Details)
    );
    let _ = state.update(Message::CreateAlias("  ".to_owned()));
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Details)
    );
    let _ = state.update(Message::CreateAlias("team".to_owned()));
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Rooms)
    );
}

#[test]
fn private_skips_address() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateNext);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Rooms)
    );
}

#[test]
fn back_keeps_values() {
    let mut state = creating("Team");
    let _ = state.update(Message::CreateRoom(0, "Lobby".to_owned()));
    let _ = state.update(Message::CreateBack);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Details)
    );
    let _ = state.update(Message::CreateBack);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Access)
    );
    let _ = state.update(Message::CreateBack);
    assert_eq!(
        state.create.as_ref().map(|create| create.step),
        Some(Step::Access)
    );
    to_rooms(&mut state);
    let create = state.create.as_ref().expect("the form stays open");
    assert_eq!(create.name, "Team");
    assert_eq!(create.rooms[0], "Lobby");
}

#[test]
fn create_sends_rooms_and_alias() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    let _ = state.update(Message::CreateAccess(RoomAccess::Public));
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateAlias("team".to_owned()));
    to_rooms(&mut state);
    let _ = state.update(Message::CreateRoom(0, "Lobby".to_owned()));
    let _ = state.update(Message::CreateRoom(1, "  ".to_owned()));
    let _ = state.update(Message::CreateRoom(2, " Music ".to_owned()));
    let _ = state.update(Message::CreateConfirm);
    let requests = create_requests(&state.take_outbox());
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].access, RoomAccess::Public);
    assert_eq!(requests[0].alias.as_deref(), Some("team"));
    assert_eq!(
        requests[0].rooms,
        vec!["Lobby".to_owned(), "Music".to_owned()]
    );
}

#[test]
fn private_sends_no_alias() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    let _ = state.update(Message::CreateAlias("team".to_owned()));
    to_rooms(&mut state);
    let _ = state.update(Message::CreateConfirm);
    let requests = create_requests(&state.take_outbox());
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].alias, None);
}

#[test]
fn confirm_only_on_last_step() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateConfirm);
    assert!(create_requests(&state.take_outbox()).is_empty());
    assert!(state.creating.is_none());
}

#[test]
fn create_error_keeps_form() {
    let mut state = creating("Team");
    let _ = state.update(Message::CreateConfirm);
    let request = create_requests(&state.take_outbox())[0].request;
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    let create = state.create.as_ref().expect("the form stays open");
    assert!(create.failed);
    assert_eq!(create.step, Step::Details);
    assert!(state.creating.is_none());
    assert_eq!(create.name, "Team");
}

#[test]
fn create_success_selects_space_when_listed() {
    let mut state = creating("Team");
    let _ = state.update(Message::CreateConfirm);
    let request = create_requests(&state.take_outbox())[0].request;
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    assert!(state.create.is_none());
    // Not in the list yet: nothing is selected.
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: false
        }
    );
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &[]),
        space("!new:x", &[]),
    ]));
    assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!new:x")));
    assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
    assert!(state.select_when_joined.is_none());
    assert!(
        state
            .take_intents()
            .contains(&Intent::Explore(RoomId::from("!new:x")))
    );
}

#[test]
fn failed_first_room_is_reported_after_the_space() {
    let mut state = creating("Team");
    let _ = state.update(Message::CreateConfirm);
    let request = create_requests(&state.take_outbox())[0].request;
    for name in ["Random", "Support"] {
        state.on_event(&Event::Rooms(RoomsEvt::SpaceRoomFailed {
            request,
            name: name.to_owned(),
            kind: ErrorKind::Forbidden,
        }));
    }
    assert!(state.take_intents().is_empty(), "reported with the answer");
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    let intents = state.take_intents();
    assert_eq!(
        intents
            .iter()
            .filter(|intent| matches!(intent, Intent::Error(_)))
            .collect::<Vec<_>>(),
        vec![&Intent::Error(t!(
            "w11-space-rooms-failed",
            names = "Random, Support"
        ))]
    );
    assert!(state.create.is_none(), "the form closes with the space");
    assert!(state.failed_rooms.is_empty());
}

#[test]
fn create_success_already_listed_selects_at_once() {
    let mut state = joined_state();
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &[]),
        space("!new:x", &[]),
    ]));
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    to_rooms(&mut state);
    let _ = state.update(Message::CreateConfirm);
    let request = create_requests(&state.take_outbox())[0].request;
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
    assert!(state.select_when_joined.is_none());
}

#[test]
fn unknown_create_answer_is_ignored() {
    let mut state = creating("Team");
    let _ = state.update(Message::CreateConfirm);
    state.take_outbox();
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request: RequestId::next(),
        room: RoomId::from("!new:x"),
    }));
    assert!(state.creating.is_some());
    assert!(state.select_when_joined.is_none());
}

#[test]
fn open_create_closes_explore() {
    let mut state = exploring();
    let _ = state.update(Message::OpenCreateSpace);
    assert!(state.explored().is_none());
    assert!(state.create.is_some());
    assert!(state.main_page_open());
    assert!(state.take_intents().contains(&Intent::CloseExplore));
}

/// The request of a form sent with `Message::CreateConfirm` from `state`.
pub(super) fn confirm(state: &mut State) -> RequestId {
    let _ = state.update(Message::CreateConfirm);
    create_requests(&state.take_outbox())[0].request
}

#[test]
fn create_cancel_while_sending_is_ignored() {
    let mut state = creating("Team");
    confirm(&mut state);
    let _ = state.update(Message::CreateCancel);
    assert!(state.create.is_some());
    assert!(state.creating.is_some());
}

#[test]
fn create_edit_while_sending_is_ignored() {
    let mut state = creating("Team");
    confirm(&mut state);
    let _ = state.update(Message::CreateName("Other".to_owned()));
    let _ = state.update(Message::CreateAccess(RoomAccess::Public));
    let create = state.create.as_ref().expect("the form stays open");
    assert_eq!(create.name, "Team");
    assert_eq!(create.access, RoomAccess::Private);
}

#[test]
fn explore_drops_create_form() {
    let mut state = creating("Team");
    let request = confirm(&mut state);
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    assert!(state.create.is_none());
    // The creation still waits: its answer is not lost.
    assert_eq!(state.creating, Some(request));
}

#[test]
fn create_answer_after_form_closed_still_selects_space() {
    let mut state = creating("Team");
    let request = confirm(&mut state);
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    assert!(state.creating.is_none());
    assert_eq!(state.select_when_joined, Some(RoomId::from("!new:x")));
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!new:x", &[]),
    ]));
    assert_eq!(state.explored(), Some(&RoomId::from("!new:x")));
    assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!new:x")));
}

#[test]
fn create_error_after_form_closed_is_dropped() {
    let mut state = creating("Team");
    let request = confirm(&mut state);
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.creating.is_none());
    assert!(state.create.is_none());
    assert!(state.select_when_joined.is_none());
}

#[test]
fn reset_clears_create_state() {
    // A creation waits, with its form open.
    let mut state = creating("Team");
    confirm(&mut state);
    state.reset();
    assert!(state.create.is_none());
    assert!(state.creating.is_none());

    // A space was created and waits for the list: the selection is forgotten too.
    let mut state = creating("Team");
    let request = confirm(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    assert!(state.select_when_joined.is_some());
    state.reset();
    assert!(state.select_when_joined.is_none());
}

#[test]
fn navigation_clears_pending_selection() {
    let mut state = creating("Team");
    let request = confirm(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::RoomCreated {
        request,
        room: RoomId::from("!new:x"),
    }));
    // The user goes Home before the space shows up in the list: it is not selected later.
    let _ = state.update(Message::SelectHome);
    assert!(state.select_when_joined.is_none());
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!new:x", &[]),
    ]));
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: false
        }
    );
    assert!(state.explored().is_none());
}

#[test]
fn refused_move_raises_error_intent() {
    let mut state = three_roots();
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    let (request, _, _) = move_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(
        state.take_intents(),
        vec![Intent::Error(t!("w11-space-move-failed"))]
    );
}

#[test]
fn address_follows_name_until_edited() {
    let mut state = State::default();
    state.set_own_user(Some(&UserId::from("@me:example.org")));
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateAccess(RoomAccess::Public));
    let _ = state.update(Message::CreateName("Team Ops!".to_owned()));
    assert_eq!(address_of(&state), "#team-ops:example.org");
    let _ = state.update(Message::CreateName("Team Ops 2".to_owned()));
    assert_eq!(address_of(&state), "#team-ops-2:example.org");

    // Once edited by hand, the name no longer changes the address.
    let _ = state.update(Message::CreateAlias("#my-own:example.org".to_owned()));
    let _ = state.update(Message::CreateName("Other".to_owned()));
    assert_eq!(address_of(&state), "#my-own:example.org");
    // The local part is what is sent.
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateConfirm);
    let requests = create_requests(&state.take_outbox());
    assert_eq!(requests[0].alias.as_deref(), Some("my-own"));
}

#[test]
fn address_shows_server_suffix() {
    assert_eq!(address("team", Some("example.org")), "#team:example.org");
    assert_eq!(address("team", None), "#team");
    assert_eq!(address("", Some("example.org")), "");
    assert_eq!(address_local("#team:example.org"), "team");
    assert_eq!(address_local(" team "), "team");
    assert_eq!(address_from_name("Ünïcode & Co."), "ncode--co.");

    let mut state = State::default();
    state.set_own_user(Some(&UserId::from("@me:example.org")));
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateName("Team".to_owned()));
    assert_eq!(address_of(&state), "#team:example.org");
}

/// The address shown in the create form (empty when there is no form).
pub(super) fn address_of(state: &State) -> String {
    state
        .create
        .as_ref()
        .map(|create| create.alias.clone())
        .unwrap_or_default()
}

#[test]
fn next_with_an_empty_name_asks_for_one_and_clears_when_typed() {
    let mut state = joined_state();
    let _ = state.update(Message::OpenCreateSpace);
    let _ = state.update(Message::CreateNext);
    let _ = state.update(Message::CreateNext);
    let create = state.create.as_ref().expect("the form is open");
    assert_eq!(create.step, Step::Details, "an empty name keeps the step");
    assert!(create.name_missing, "the name field asks for a name");

    let _ = state.update(Message::CreateName("Team".to_owned()));
    let create = state.create.as_ref().expect("the form is open");
    assert!(!create.name_missing, "typing a name clears the message");
    let _ = state.update(Message::CreateNext);
    assert_eq!(state.create.as_ref().map(|c| c.step), Some(Step::Rooms));
}
