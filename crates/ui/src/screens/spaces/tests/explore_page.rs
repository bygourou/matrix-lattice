use super::*;

pub(super) fn room(id: &str, name: &str, is_space: bool) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: name.to_owned(),
        avatar: None,
        last_message: None,
        timestamp_ms: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        is_dm: false,
        is_encrypted: false,
        is_favourite: false,
        is_low_priority: false,
        is_space,
        member_count: 2,
        membership: Membership::Joined,
        topic: None,
    }
}

/// A state exploring `!a:x`, whose hierarchy holds the space and the room `!c:x`, with our
/// power level high enough to change it. The commands and intents of the exploring are taken.
pub(super) fn exploring() -> State {
    exploring_with(100, None)
}

/// A state exploring `!a:x` whose power levels were read as `own_level`, with `child_level`
/// as the level of `m.space.child` (none: the room has no such entry). The commands and
/// intents of the exploring are taken.
pub(super) fn exploring_with(own_level: i64, child_level: Option<i64>) -> State {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let request = permissions_request(&state.take_outbox());
    state.on_event(&permissions_event(request, "!a:x", own_level, child_level));
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
    );
    state.take_outbox();
    state.take_intents();
    state
}

/// The request of the `GetPermissions` in `commands`.
pub(super) fn permissions_request(commands: &[Command]) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetPermissions { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a GetPermissions command")
}

/// The answer to a `GetPermissions` of `request` for `space`: our level is `own_level`, and
/// adding children needs `child_level` when the room sets it.
pub(super) fn permissions_event(
    request: RequestId,
    space: &str,
    own_level: i64,
    child_level: Option<i64>,
) -> Event {
    Event::Rooms(RoomsEvt::Permissions {
        request,
        permissions: lattice_core::api::rooms::Permissions {
            room: RoomId::from(space),
            defaults: lattice_core::api::rooms::PowerDefaults {
                users_default: 0,
                events_default: 0,
                state_default: 50,
                ban: 50,
                kick: 50,
                invite: 0,
                redact: 50,
            },
            events: child_level
                .map(|level| lattice_core::api::rooms::EventPowerLevel {
                    event_type: "m.space.child".to_owned(),
                    level,
                })
                .into_iter()
                .collect(),
            users: Vec::new(),
            own_level,
        },
    })
}

pub(super) fn page_event(space: &str, page: HierarchyPage) -> Event {
    Event::Rooms(RoomsEvt::SpaceChildrenPage {
        space: RoomId::from(space),
        page,
    })
}

/// The request and the child of the `RemoveSpaceChild` commands in `commands`.
pub(super) fn remove_requests(commands: &[Command]) -> Vec<(RequestId, RoomId)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::RemoveSpaceChild { request, child, .. }) => {
                Some((*request, child.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The request, the child and the `suggested` flag of the `AddSpaceChild` commands.
pub(super) fn add_requests(commands: &[Command]) -> Vec<(RequestId, RoomId, bool)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::AddSpaceChild {
                request,
                child,
                suggested,
                ..
            }) => Some((*request, child.clone(), *suggested)),
            _ => None,
        })
        .collect()
}

pub(super) fn request_for(requests: &[(RequestId, RoomId, bool)], room: &str) -> RequestId {
    requests
        .iter()
        .find(|(_, child, _)| child == &RoomId::from(room))
        .map(|(request, _, _)| *request)
        .expect("a request for the room")
}

#[test]
fn page_end_hides_load_more() {
    let mut state = exploring();
    assert_eq!(state.footer(), Footer::LoadMore);
    state.on_event(&page_event("!a:x", HierarchyPage::End));
    assert_eq!(state.footer(), Footer::Nothing);
}

#[test]
fn page_loading_disables_load_more() {
    let mut state = exploring();
    state.on_event(&page_event("!a:x", HierarchyPage::Loading));
    assert_eq!(state.footer(), Footer::Loading);
}

#[test]
fn page_failed_shows_retry() {
    let mut state = exploring();
    state.on_event(&page_event(
        "!a:x",
        HierarchyPage::Failed(ErrorKind::Network),
    ));
    assert_eq!(state.footer(), Footer::Failed);
    let _ = state.update(Message::LoadMore);
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Rooms(RoomsCmd::LoadMoreSpaceChildren { space })] if space == &RoomId::from("!a:x")
    ));
}

#[test]
fn page_event_for_other_space_is_ignored() {
    let mut state = exploring();
    state.on_event(&page_event("!b:x", HierarchyPage::End));
    assert_eq!(state.footer(), Footer::LoadMore);
    assert!(
        state
            .explored
            .as_ref()
            .is_some_and(|explored| explored.page.is_none())
    );
}

#[test]
fn explore_requests_permissions_on_open() {
    let mut state = joined_state();

    let _ = state.update(Message::Explore(RoomId::from("!a:x")));

    assert!(state.take_outbox().iter().any(|command| matches!(
        command,
        Command::Rooms(RoomsCmd::GetPermissions { room, .. }) if room == &RoomId::from("!a:x")
    )));
}

#[test]
fn explore_hides_add_remove_without_power() {
    let mut state = exploring_with(0, None);
    assert!(!state.can_manage());

    let _ = state.update(Message::AddExisting);
    let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));

    assert!(state.take_intents().is_empty());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn explore_shows_add_remove_with_power() {
    let mut state = exploring_with(100, None);
    assert!(state.can_manage());

    let _ = state.update(Message::AddExisting);
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Rooms(RoomsCmd::SpaceCandidates { .. })]
    ));
    let _ = state.update(Message::RemoveChild(RoomId::from("!c:x")));
    assert_eq!(remove_requests(&state.take_outbox()).len(), 1);
}

#[test]
fn explore_invite_is_offered_once_levels_are_read() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    assert!(!state.can_invite());
    let request = permissions_request(&state.take_outbox());
    state.on_event(&permissions_event(request, "!a:x", 0, None));
    assert!(state.can_invite());
}

#[test]
fn invite_message_asks_for_the_space_invite() {
    let mut state = exploring();
    let _ = state.update(Message::Invite(RoomId::from("!a:x")));
    assert_eq!(
        state.take_intents(),
        vec![Intent::Invite(RoomId::from("!a:x"))]
    );
}

#[test]
fn explore_permissions_retried_on_next_core_event_when_hierarchy_is_empty() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let request = permissions_request(&state.take_outbox());
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    // The failure is not retried at once.
    assert!(state.take_outbox().is_empty());

    // An empty hierarchy sends no diff: the next core event reads the levels again.
    state.on_event(&Event::Rooms(RoomsEvt::RoomListLoaded));
    let retry = permissions_request(&state.take_outbox());
    assert_ne!(retry, request);
    state.on_event(&permissions_event(retry, "!a:x", 100, None));
    assert!(state.can_manage());
}

#[test]
fn create_room_button_asks_for_a_room_in_the_space() {
    let mut state = exploring();
    let _ = state.update(Message::NewRoom(RoomId::from("!a:x")));
    assert_eq!(
        state.take_intents(),
        vec![Intent::NewRoom(RoomId::from("!a:x"))]
    );
}

#[test]
fn explore_uses_state_default_without_child_level() {
    assert!(exploring_with(50, None).can_manage());
    assert!(!exploring_with(49, None).can_manage());
    // The room's own level for children wins over the default.
    assert!(exploring_with(10, Some(10)).can_manage());
    assert!(!exploring_with(10, Some(20)).can_manage());
}

#[test]
fn explore_permissions_for_other_space_ignored() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let request = permissions_request(&state.take_outbox());

    state.on_event(&permissions_event(request, "!b:x", 100, None));
    assert!(!state.can_manage());

    state.on_event(&permissions_event(RequestId::next(), "!a:x", 100, None));
    assert!(!state.can_manage());

    state.on_event(&permissions_event(request, "!a:x", 100, None));
    assert!(state.can_manage());
}

#[test]
fn explore_permissions_error_hides_manage() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let request = permissions_request(&state.take_outbox());
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
    );
    let children = state.visible_children().len();

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(!state.can_manage());
    assert_eq!(state.visible_children().len(), children);
    assert_eq!(
        state
            .explored_key()
            .map(|(space, _)| space.as_str().to_owned()),
        Some("!a:x".to_owned())
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn explore_permissions_retried_on_next_diff_after_error() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let request = permissions_request(&state.take_outbox());
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![child("!a:x", true), child("!c:x", false)]),
    );
    let retry = permissions_request(&state.take_outbox());
    assert_ne!(retry, request);
    state.on_event(&permissions_event(retry, "!a:x", 100, None));
    assert!(state.can_manage());

    state.on_children(&RoomId::from("!a:x"), ListDiff::Reset(Vec::new()));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn explore_space_change_resets_manage() {
    let mut state = exploring();
    assert!(state.can_manage());

    let _ = state.update(Message::Explore(RoomId::from("!b:x")));
    assert!(!state.can_manage());

    let request = permissions_request(&state.take_outbox());
    state.on_event(&permissions_event(request, "!b:x", 0, None));
    assert!(!state.can_manage());
}
