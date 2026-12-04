use super::*;

#[test]
fn mark_all_read_queues_command_with_scope_and_privacy() {
    let mut state = joined_state();
    state.set_private_receipts(true);
    let _ = state.update(Message::MarkAllRead(None));
    let commands = state.take_outbox();
    let request = mark_all_request(&commands);
    let mut marks = marks_of(commands);
    // The run is answered: the next click starts another one.
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
    marks.extend(marks_of(state.take_outbox()));
    assert_eq!(
        marks,
        vec![
            (
                SpaceScope::Home {
                    show_all_rooms: true
                },
                true
            ),
            (SpaceScope::Space(RoomId::from("!a:x")), true),
        ]
    );
    // The scope is not changed: marking read does not navigate.
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: false
        }
    );
}

/// The request of the first "mark all as read" command.
pub(super) fn mark_all_request(commands: &[Command]) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::MarkAllRead { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a MarkAllRead command")
}

/// The scope and privacy of each "mark all as read" command of `commands`.
pub(super) fn marks_of(commands: Vec<Command>) -> Vec<(SpaceScope, bool)> {
    commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::MarkAllRead { scope, private, .. }) => Some((scope, private)),
            _ => None,
        })
        .collect()
}

/// How many "mark all as read" commands `commands` holds.
pub(super) fn mark_all_count(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|command| matches!(command, Command::Rooms(RoomsCmd::MarkAllRead { .. })))
        .count()
}

#[test]
fn mark_all_read_failure_is_reported() {
    let mut state = joined_state();
    state.take_outbox();
    let _ = state.update(Message::MarkAllRead(None));
    let request = mark_all_request(&state.take_outbox());
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(
        state.take_intents(),
        vec![Intent::Error(t!("w10-spaces-mark-all-failed"))]
    );
}

#[test]
fn mark_all_read_second_click_waits_for_the_run() {
    let mut state = joined_state();
    state.take_outbox();
    let _ = state.update(Message::MarkAllRead(None));
    let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
    let commands = state.take_outbox();
    assert_eq!(mark_all_count(&commands), 1, "the second click is ignored");
    let request = mark_all_request(&commands);
    // Once the run is answered, the next click starts a new one.
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    let _ = state.update(Message::MarkAllRead(Some(RoomId::from("!a:x"))));
    assert_eq!(mark_all_count(&state.take_outbox()), 1);
}

#[test]
fn select_sends_set_space_scope() {
    let mut state = joined_state();
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Space(RoomId::from("!a:x"))]
    );
    assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!a:x")));
}

#[test]
fn select_same_scope_sends_nothing() {
    let mut state = joined_state();
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    assert_eq!(scopes(state.take_outbox()).len(), 1);
    let _ = state.update(Message::SelectHome);
    let _ = state.update(Message::SelectHome);
    assert_eq!(scopes(state.take_outbox()).len(), 1);
}

#[test]
fn show_all_rooms_toggle_sends_home_scope() {
    let mut state = joined_state();
    state.take_outbox();
    let _ = state.update(Message::ToggleShowAll);
    let commands = state.take_outbox();
    assert!(matches!(
        settings_commands(&commands).as_slice(),
        [SettingsCmd::Set { key, value, .. }]
            if key == ALL_ROOMS_IN_HOME.key && value == &serde_json::json!(true)
    ));
    assert_eq!(
        scopes(commands),
        vec![SpaceScope::Home {
            show_all_rooms: true
        }]
    );
    let _ = state.update(Message::ToggleShowAll);
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: false
        }]
    );
}

/// The settings commands in `commands`.
pub(super) fn settings_commands(commands: &[Command]) -> Vec<SettingsCmd> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Settings(cmd) => Some(cmd.clone()),
            _ => None,
        })
        .collect()
}

/// The request of the `SettingsCmd::Set` in `commands`.
pub(super) fn set_request(commands: &[Command]) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Settings(SettingsCmd::Set { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a Set command")
}

/// The answer to a read of the account setting `key`, with `value`.
pub(super) fn value_event(key: &str, value: Option<serde_json::Value>) -> Event {
    Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: key.to_owned(),
        level: SettingLevel::Account,
        value,
    })
}

/// The change of the setting `key` at `level` to `value`.
pub(super) fn changed_event(
    key: &str,
    level: SettingLevel,
    value: Option<serde_json::Value>,
) -> Event {
    Event::Settings(SettingsEvt::Changed {
        key: key.to_owned(),
        level,
        value,
    })
}

#[test]
fn start_sends_all_rooms_setting_get() {
    let mut state = State::default();
    state.on_spaces(ListDiff::Reset(Vec::new()));
    let commands = settings_commands(&state.take_outbox());
    assert!(matches!(
        commands.as_slice(),
        [SettingsCmd::Get { key, level: SettingLevel::Account, .. }] if key == ALL_ROOMS_IN_HOME.key
    ));
    // Asked once per session: a later list does not ask again.
    state.on_spaces(ListDiff::Reset(Vec::new()));
    assert!(settings_commands(&state.take_outbox()).is_empty());
}

#[test]
fn setting_value_sets_show_all_and_home_scope() {
    let mut state = joined_state();
    state.take_outbox();
    state.on_event(&value_event(
        ALL_ROOMS_IN_HOME.key,
        Some(serde_json::json!(true)),
    ));
    assert!(state.show_all_rooms);
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: true
        }]
    );
    // An absent value is the default, false.
    state.on_event(&value_event(ALL_ROOMS_IN_HOME.key, None));
    assert!(!state.show_all_rooms);
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: false
        }]
    );
    // In a space, the choice is kept for the home and no scope is sent.
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    state.take_outbox();
    state.on_event(&value_event(
        ALL_ROOMS_IN_HOME.key,
        Some(serde_json::json!(true)),
    ));
    assert!(state.show_all_rooms);
    assert!(scopes(state.take_outbox()).is_empty());
}

#[test]
fn setting_changed_elsewhere_updates_scope() {
    let mut state = joined_state();
    state.take_outbox();
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Account,
        Some(serde_json::json!(true)),
    ));
    assert!(state.show_all_rooms);
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: true
        }
    );
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: true
        }]
    );
    // The same value again changes nothing.
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Account,
        Some(serde_json::json!(true)),
    ));
    assert!(scopes(state.take_outbox()).is_empty());
}

#[test]
fn toggle_writes_account_setting() {
    let mut state = joined_state();
    state.take_outbox();
    let _ = state.update(Message::ToggleShowAll);
    let commands = state.take_outbox();
    assert!(matches!(
        settings_commands(&commands).as_slice(),
        [SettingsCmd::Set { key, level: SettingLevel::Account, value, .. }]
            if key == ALL_ROOMS_IN_HOME.key && value == &serde_json::json!(true)
    ));
    // The server echoes the change, then the answer: the choice stays on.
    let request = set_request(&commands);
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Account,
        Some(serde_json::json!(true)),
    ));
    state.on_event(&Event::Settings(SettingsEvt::Done { request }));
    assert!(state.show_all_rooms);
    assert!(state.show_all_writes.is_empty());

    let _ = state.update(Message::ToggleShowAll);
    assert!(matches!(
        settings_commands(&state.take_outbox()).as_slice(),
        [SettingsCmd::Set { value, .. }] if value == &serde_json::json!(false)
    ));
}

#[test]
fn refused_toggle_reverts() {
    let mut state = joined_state();
    state.take_outbox();
    let _ = state.update(Message::ToggleShowAll);
    let request = set_request(&state.take_outbox());
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(!state.show_all_rooms);
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: false
        }]
    );
}

#[test]
fn refused_toggle_in_space_reverts_without_scope() {
    let mut state = joined_state();
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    state.take_outbox();
    let _ = state.update(Message::ToggleShowAll);
    let request = set_request(&state.take_outbox());
    state.on_event(&Event::Error {
        area: Area::Settings,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(!state.show_all_rooms);
    assert!(scopes(state.take_outbox()).is_empty());
    assert_eq!(state.scope(), &SpaceScope::Space(RoomId::from("!a:x")));
}

#[test]
fn echo_of_older_write_keeps_newer_choice() {
    let mut state = joined_state();
    state.take_outbox();
    // T1 turns the choice on, T2 turns it off before T1 is answered.
    let _ = state.update(Message::ToggleShowAll);
    let t1 = set_request(&state.take_outbox());
    let _ = state.update(Message::ToggleShowAll);
    let t2 = set_request(&state.take_outbox());
    assert!(!state.show_all_rooms);
    // The echo of T1 arrives: the confirmed value is on, but the last write is off.
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Account,
        Some(serde_json::json!(true)),
    ));
    assert!(!state.show_all_rooms);
    assert!(scopes(state.take_outbox()).is_empty());
    state.on_event(&Event::Settings(SettingsEvt::Done { request: t1 }));
    assert!(!state.show_all_rooms);
    assert!(scopes(state.take_outbox()).is_empty());
    // The echo of T2 and its answer: the choice stays off, nothing is sent again.
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Account,
        Some(serde_json::json!(false)),
    ));
    state.on_event(&Event::Settings(SettingsEvt::Done { request: t2 }));
    assert!(!state.show_all_rooms);
    assert!(state.show_all_writes.is_empty());
    assert!(scopes(state.take_outbox()).is_empty());
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: false
        }
    );
}

#[test]
fn other_setting_keys_ignored() {
    let mut state = joined_state();
    state.take_outbox();
    state.on_event(&value_event(
        "ctrlFForSearch",
        Some(serde_json::json!(true)),
    ));
    state.on_event(&changed_event(
        "ctrlFForSearch",
        SettingLevel::Account,
        Some(serde_json::json!(true)),
    ));
    state.on_event(&changed_event(
        ALL_ROOMS_IN_HOME.key,
        SettingLevel::Device,
        Some(serde_json::json!(true)),
    ));
    state.on_event(&Event::Settings(SettingsEvt::Value {
        request: RequestId::next(),
        key: ALL_ROOMS_IN_HOME.key.to_owned(),
        level: SettingLevel::Device,
        value: Some(serde_json::json!(true)),
    }));
    assert!(!state.show_all_rooms);
    assert!(scopes(state.take_outbox()).is_empty());
}

#[test]
fn selected_space_removed_goes_home() {
    let mut state = joined_state();
    let _ = state.update(Message::ToggleShowAll);
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    state.take_outbox();
    state.on_spaces(ListDiff::Reset(vec![space("!b:x", &[])]));
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: true
        }]
    );
    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: true
        }
    );
}

#[test]
fn explore_skips_space_itself() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![
            child("!a:x", true),
            child("!room:x", false),
            child("!sub:x", true),
        ]),
    );
    let visible: Vec<RoomId> = state
        .visible_children()
        .into_iter()
        .map(|child| child.room.clone())
        .collect();
    assert_eq!(
        visible,
        vec![RoomId::from("!room:x"), RoomId::from("!sub:x")]
    );
}

#[test]
fn children_for_other_space_ignored() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.on_children(
        &RoomId::from("!b:x"),
        ListDiff::Reset(vec![child("!r:x", false)]),
    );
    assert!(state.visible_children().is_empty());
    assert!(
        !state
            .explored
            .as_ref()
            .is_some_and(|explored| explored.loaded)
    );
    state.on_children(
        &RoomId::from("!a:x"),
        ListDiff::Reset(vec![child("!r:x", false)]),
    );
    assert_eq!(state.visible_children().len(), 1);
}

#[test]
fn join_sends_join_room_and_tracks() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.take_outbox();
    state.take_intents();
    let room = RoomId::from("!room:x");
    let _ = state.update(Message::Join(room.clone()));
    let _ = state.update(Message::Join(room.clone()));
    let commands = state.take_outbox();
    assert_eq!(commands.len(), 1);
    match &commands[0] {
        Command::Rooms(RoomsCmd::JoinRoom { target, via, .. }) => {
            assert_eq!(target, "!room:x");
            assert_eq!(via, &vec!["x".to_owned()]);
        }
        other => panic!("unexpected command {other:?}"),
    }
    assert!(state.joining(&room));
}

#[test]
fn join_error_shows_failure() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    let room = RoomId::from("!room:x");
    let _ = state.update(Message::Join(room.clone()));
    let request = join_request(&state.take_outbox()).expect("a join request");
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.join_failed(&room));
    assert!(!state.joining(&room));
}

#[test]
fn load_more_sends_command() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.take_outbox();
    let _ = state.update(Message::LoadMore);
    let commands = state.take_outbox();
    assert!(matches!(
        commands.as_slice(),
        [Command::Rooms(RoomsCmd::LoadMoreSpaceChildren { space })] if space == &RoomId::from("!a:x")
    ));
}

pub(super) fn leave_commands(commands: &[Command]) -> Vec<(RequestId, RoomId)> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::Leave { request, room }) => Some((*request, room.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn diff_error_with_selected_space_goes_home() {
    let mut state = joined_state();
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    state.take_outbox();
    // A set past the end does not apply: the list is emptied, so the selected space is gone
    // and the core goes back to the home. The explore page is not touched.
    state.on_spaces(ListDiff::Set {
        index: 9,
        value: space("!z:x", &[]),
    });
    assert!(state.spaces().is_empty());
    assert_eq!(
        scopes(state.take_outbox()),
        vec![SpaceScope::Home {
            show_all_rooms: false
        }]
    );
}

#[test]
fn leaving_explored_space_closes_explore() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.take_intents();
    state.on_spaces(ListDiff::Reset(vec![space("!b:x", &[])]));
    assert!(state.explored().is_none());
    assert_eq!(state.take_intents(), vec![Intent::CloseExplore]);
}

#[test]
fn failed_diff_keeps_explore_open() {
    let mut state = joined_state();
    let _ = state.update(Message::Explore(RoomId::from("!a:x")));
    state.take_intents();
    state.on_spaces(ListDiff::Set {
        index: 9,
        value: space("!z:x", &[]),
    });
    assert_eq!(state.explored(), Some(&RoomId::from("!a:x")));
    assert!(state.take_intents().is_empty());
}

#[test]
fn leave_asks_confirm_before_sending() {
    let mut state = joined_state();
    let _ = state.update(Message::Leave(RoomId::from("!a:x")));
    assert!(leave_commands(&state.take_outbox()).is_empty());
    assert_eq!(state.confirm_leave, Some(RoomId::from("!a:x")));
    let _ = state.update(Message::CancelLeave);
    assert!(state.confirm_leave.is_none());
    assert!(leave_commands(&state.take_outbox()).is_empty());
}

#[test]
fn leave_confirm_is_a_dialog_until_answered() {
    let mut state = joined_state();
    assert!(state.leave_dialog().is_none());
    let _ = state.update(Message::Leave(RoomId::from("!a:x")));
    let labels = state
        .leave_dialog()
        .expect("the leave dialog")
        .button_labels()
        .len();
    assert_eq!(labels, 2);
    let _ = state.update(Message::CancelLeave);
    assert!(state.leave_dialog().is_none());
}

#[test]
fn confirm_leave_sends_leave() {
    let mut state = joined_state();
    let _ = state.update(Message::Leave(RoomId::from("!a:x")));
    let _ = state.update(Message::ConfirmLeave);
    let commands = leave_commands(&state.take_outbox());
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].1, RoomId::from("!a:x"));
    assert!(state.confirm_leave.is_none());
    assert!(state.menu.is_none());
}

#[test]
fn leave_error_shows_failure() {
    let mut state = joined_state();
    let _ = state.update(Message::Leave(RoomId::from("!a:x")));
    let _ = state.update(Message::ConfirmLeave);
    let (request, _) = leave_commands(&state.take_outbox())[0].clone();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.leave_failed);
    let _ = state.update(Message::SelectHome);
    assert!(!state.leave_failed);
}

#[test]
fn expand_recomputes_rows() {
    let mut state = State::default();
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &["!a:x"]),
    ]));
    assert_eq!(state.rows.len(), 1);
    let _ = state.update(Message::ToggleExpand(RoomId::from("!a:x")));
    let ids: Vec<RoomId> = state.rows.iter().map(|row| row.id.clone()).collect();
    assert_eq!(ids, vec![RoomId::from("!a:x"), RoomId::from("!b:x")]);
    assert!(state.rows[0].expanded);
    assert_eq!(state.index.get(&RoomId::from("!b:x")), Some(&1));
}

#[test]
fn bar_rows_carry_places() {
    // Top-level spaces are numbered from 0; a child carries the place of its top-level space.
    let mut state = State::default();
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &["!a:x"]),
        space("!c:x", &[]),
    ]));
    let _ = state.update(Message::ToggleExpand(RoomId::from("!a:x")));
    let places: Vec<(RoomId, usize)> = state
        .rows
        .iter()
        .map(|row| (row.id.clone(), row.place))
        .collect();
    assert_eq!(
        places,
        vec![
            (RoomId::from("!a:x"), 0),
            (RoomId::from("!b:x"), 0),
            (RoomId::from("!c:x"), 1),
        ]
    );
}

#[test]
fn refresh_rows_resets_bar_list() {
    let mut state = three_roots();
    assert_eq!(state.bar_list.items(), state.rows.as_slice());

    // A move recomputes the rows: the list gets the new rows at once.
    let _ = state.update(Message::Move(RoomId::from("!a:x"), 2));
    assert_eq!(state.bar_list.items(), state.rows.as_slice());
    let ids: Vec<RoomId> = state
        .bar_list
        .items()
        .iter()
        .map(|row| row.id.clone())
        .collect();
    assert_eq!(
        ids,
        vec![
            RoomId::from("!b:x"),
            RoomId::from("!c:x"),
            RoomId::from("!a:x")
        ]
    );
}

#[test]
fn server_name_is_after_the_colon() {
    assert_eq!(
        server_name(&RoomId::from("!a:example.org")),
        Some("example.org".to_owned())
    );
    assert_eq!(server_name(&RoomId::from("!nocolon")), None);
}

#[test]
fn selecting_an_invited_space_goes_home_and_opens_the_invite() {
    let mut state = joined_state();
    let mut invite = space("!inv:x", &[]);
    invite.invited = true;
    state.on_spaces(ListDiff::Reset(vec![space("!a:x", &[]), invite]));
    let _ = state.update(Message::SelectSpace(RoomId::from("!a:x")));
    let _ = state.take_outbox();

    let _ = state.update(Message::SelectSpace(RoomId::from("!inv:x")));

    assert_eq!(
        state.scope(),
        &SpaceScope::Home {
            show_all_rooms: false
        }
    );
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenRoom(RoomId::from("!inv:x"))]
    );
}
