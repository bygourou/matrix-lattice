use super::*;

/// The explore page of `!a:x`, with its first page of children loaded.
pub(super) fn explored_page() -> State {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.take_outbox();
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![
            child("!a:x", true),
            child("!c:x", false),
            child("!d:x", true),
        ]),
    );
    state
}

#[test]
fn the_first_page_fills_the_explore_list() {
    let state = explored_page();
    let explored = state.explored.as_ref().expect("an explored space");
    assert!(explored.loaded);
    assert_eq!(explored.list.items().len(), 3);
    let visible: Vec<RoomId> = state
        .visible_children()
        .into_iter()
        .map(|child| child.room.clone())
        .collect();
    assert_eq!(visible, vec![RoomId::from("!c:x"), RoomId::from("!d:x")]);
}

#[test]
fn a_later_page_appends_to_the_explore_list() {
    let mut state = explored_page();
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Append(vec![child("!e:x", false)]),
    );
    let explored = state.explored.as_ref().expect("an explored space");
    assert_eq!(explored.list.items().len(), 4);
    assert_eq!(explored.list.items()[3].room, RoomId::from("!e:x"));
}

#[test]
fn a_refresh_empties_the_list_until_the_new_page_comes() {
    // Removing needs our power level: the page with it.
    let mut state = exploring();
    let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
    let (request, _) = remove_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    let explored = state.explored.as_ref().expect("an explored space");
    assert!(explored.list.items().is_empty());
    assert!(!explored.loaded);
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![child("!a:x", true), child("!d:x", true)]),
    );
    assert_eq!(state.visible_children().len(), 1);
}

#[test]
fn a_failed_page_keeps_the_rows_and_shows_the_failure() {
    let mut state = explored_page();
    state.on_event(&Event::Rooms(RoomsEvt::SpaceChildrenPage {
        space: RoomId::from("!a:x"),
        page: HierarchyPage::Failed(ErrorKind::Network),
    }));
    let explored = state.explored.as_ref().expect("an explored space");
    assert_eq!(explored.list.items().len(), 3);
    assert_eq!(state.footer(), Footer::Failed);
}

#[test]
fn remove_child_sends_command_and_refreshes_on_done() {
    let mut state = exploring();
    let (_, before) = state.explored_key().expect("an explored space");
    let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
    let removes = remove_requests(&state.take_outbox());
    assert_eq!(removes.len(), 1);
    let (request, child) = removes[0].clone();
    assert_eq!(child, RoomId::from("!c:x"));
    assert!(state.removing(&RoomId::from("!c:x")));
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    assert!(!state.removing(&RoomId::from("!c:x")));
    assert_eq!(
        state.explored_key(),
        Some((&RoomId::from("!a:x"), before + 1))
    );
    assert!(state.visible_children().is_empty());
}

#[test]
fn remove_child_failure_marks_row() {
    let mut state = exploring();
    let room = RoomId::from("!c:x");
    let _ = state.update(Message::RemoveChild(room.clone()));
    let (request, _) = remove_requests(&state.take_outbox())[0].clone();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.remove_failed.contains(&room));
    assert!(!state.removing(&room));
    let (_, generation) = state.explored_key().expect("an explored space");
    assert_eq!(generation, 0);
    let _ = state.update(Message::RemoveChild(room.clone()));
    assert!(!state.remove_failed.contains(&room));
    assert!(state.removing(&room));
}

#[test]
fn refresh_bumps_generation() {
    let mut state = exploring();
    let (_, before) = state.explored_key().expect("an explored space");
    state.refresh_explored();
    let (space, after) = state.explored_key().expect("an explored space");
    assert_eq!(space, &RoomId::from("!a:x"));
    assert_eq!(after, before + 1);
    assert!(state.visible_children().is_empty());
    assert!(
        state
            .explored
            .as_ref()
            .is_some_and(|explored| !explored.loaded && explored.page.is_none())
    );
}

#[test]
fn add_existing_asks_the_core_then_opens_the_picker() {
    let mut state = exploring();
    let _ = state.update(Message::AddExisting);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::SpaceCandidates { request, space })]
            if space == &RoomId::from("!a:x") =>
        {
            *request
        }
        other => panic!("expected one SpaceCandidates, got {other:?}"),
    };
    assert!(state.adding.is_none());

    // An answer to another request does not open the picker.
    state.on_event(&Event::Rooms(RoomsEvt::SpaceCandidates {
        request: RequestId::next(),
        space: RoomId::from("!a:x"),
        rooms: vec![room("!d:x", "D", false)],
    }));
    assert!(state.adding.is_none());

    state.on_event(&Event::Rooms(RoomsEvt::SpaceCandidates {
        request,
        space: RoomId::from("!a:x"),
        rooms: vec![room("!d:x", "D", false)],
    }));
    let adding = state.adding.as_ref().expect("the picker is open");
    assert_eq!(adding.candidates.len(), 1);
}

#[test]
fn add_existing_failure_says_so_and_keeps_the_page() {
    let mut state = exploring();
    let _ = state.update(Message::AddExisting);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::SpaceCandidates { request, .. })] => *request,
        other => panic!("expected one SpaceCandidates, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(state.adding.is_none());
    assert!(matches!(
        state.take_intents().as_slice(),
        [Intent::Error(_)]
    ));
}

#[test]
fn add_existing_excludes_space_and_current_children() {
    let mut state = exploring();
    state.open_add_existing(&[
        room("!a:x", "Work", true),
        room("!c:x", "Current", false),
        room("!d:x", "Zeta", false),
        room("!s:x", "alpha", true),
    ]);
    let adding = state.adding.as_ref().expect("the picker is open");
    let ids: Vec<RoomId> = adding
        .candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    assert_eq!(ids, vec![RoomId::from("!s:x"), RoomId::from("!d:x")]);
    assert!(adding.candidates[0].is_space);
}

#[test]
fn add_existing_filter_is_case_insensitive() {
    let mut state = exploring();
    state.open_add_existing(&[
        room("!d:x", "Design sync", false),
        room("!e:x", "Engineering", false),
    ]);
    let _ = state.update(Message::AddFilter("DESIGN".to_owned()));
    let names: Vec<String> = state
        .adding
        .as_ref()
        .expect("the picker is open")
        .matching()
        .map(|candidate| candidate.name.clone())
        .collect();
    assert_eq!(names, vec!["Design sync".to_owned()]);
}

#[test]
fn add_confirm_sends_one_command_per_selected() {
    let mut state = exploring();
    state.open_add_existing(&[
        room("!d:x", "D", false),
        room("!e:x", "E", false),
        room("!f:x", "F", false),
    ]);
    let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
    let _ = state.update(Message::AddToggle(RoomId::from("!f:x")));
    let _ = state.update(Message::AddConfirm);
    let adds = add_requests(&state.take_outbox());
    let mut rooms: Vec<RoomId> = adds.iter().map(|(_, child, _)| child.clone()).collect();
    rooms.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    assert_eq!(rooms, vec![RoomId::from("!d:x"), RoomId::from("!f:x")]);
    assert!(adds.iter().all(|(_, _, suggested)| !suggested));
    // Nothing is sent again while the adds wait.
    let _ = state.update(Message::AddConfirm);
    assert!(add_requests(&state.take_outbox()).is_empty());
}

#[test]
fn add_partial_failure_keeps_failed_selected() {
    let mut state = exploring();
    state.open_add_existing(&[room("!d:x", "D", false), room("!f:x", "F", false)]);
    let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
    let _ = state.update(Message::AddToggle(RoomId::from("!f:x")));
    let _ = state.update(Message::AddConfirm);
    let adds = add_requests(&state.take_outbox());
    let (_, before) = state.explored_key().expect("an explored space");
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone {
        request: request_for(&adds, "!d:x"),
    }));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request_for(&adds, "!f:x")),
        kind: ErrorKind::Forbidden,
    });
    let adding = state.adding.as_ref().expect("the picker stays open");
    assert!(adding.failed);
    assert_eq!(adding.selected, HashSet::from([RoomId::from("!f:x")]));
    assert!(adding.sending.is_empty());
    let (_, after) = state.explored_key().expect("an explored space");
    assert_eq!(after, before + 1);
}

#[test]
fn add_all_done_closes_picker() {
    let mut state = exploring();
    state.open_add_existing(&[room("!d:x", "D", false)]);
    let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
    let _ = state.update(Message::AddConfirm);
    let adds = add_requests(&state.take_outbox());
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone {
        request: request_for(&adds, "!d:x"),
    }));
    assert!(state.adding.is_none());
    assert_eq!(
        state.explored_key().map(|(_, generation)| generation),
        Some(1)
    );
}

#[test]
fn add_cancel_while_sending_is_ignored() {
    let mut state = exploring();
    state.open_add_existing(&[room("!d:x", "D", false)]);
    let _ = state.update(Message::AddToggle(RoomId::from("!d:x")));
    let _ = state.update(Message::AddConfirm);
    state.take_outbox();
    let _ = state.update(Message::AddCancel);
    assert!(
        state
            .adding
            .as_ref()
            .is_some_and(|adding| adding.sending.len() == 1)
    );
}

#[test]
fn add_existing_keeps_direct_messages_apart_from_rooms() {
    let mut state = exploring();
    let mut dm = room("!m:x", "Alice", false);
    dm.is_dm = true;
    state.open_add_existing(&[dm, room("!d:x", "Zeta", false)]);
    let adding = state.adding.as_ref().expect("the picker is open");
    let flags: Vec<(String, bool)> = adding
        .candidates
        .iter()
        .map(|candidate| (candidate.name.clone(), candidate.is_dm))
        .collect();
    assert_eq!(
        flags,
        vec![("Alice".to_owned(), true), ("Zeta".to_owned(), false)]
    );
}
