use lattice_core::api::rooms::{EventPowerLevel, PowerDefaults};
use lattice_core::api::{Area, ErrorKind};

use super::*;

fn room() -> RoomId {
    RoomId::from("!room:lattice.test")
}

fn alice() -> UserId {
    UserId::from("@alice:lattice.test")
}

fn bob() -> UserId {
    UserId::from("@bob:lattice.test")
}

fn defaults() -> PowerDefaults {
    PowerDefaults {
        users_default: 0,
        events_default: 0,
        state_default: 50,
        ban: 50,
        kick: 50,
        invite: 0,
        redact: 50,
    }
}

/// Alice (100) and Bob (50) are privileged; changing the power levels needs 100.
fn permissions(own_level: i64) -> Permissions {
    Permissions {
        room: room(),
        defaults: defaults(),
        events: vec![
            EventPowerLevel {
                event_type: "m.room.name".to_owned(),
                level: 50,
            },
            EventPowerLevel {
                event_type: "m.room.power_levels".to_owned(),
                level: 100,
            },
        ],
        users: vec![
            UserPowerLevel {
                user: alice(),
                level: 100,
            },
            UserPowerLevel {
                user: bob(),
                level: 50,
            },
        ],
        own_level,
    }
}

/// A tab whose load was answered with `permissions`.
fn loaded_state(permissions: Permissions) -> State {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    let request = sent_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::Permissions {
        request,
        permissions,
    }));
    state
}

/// The request of the first request command in `out` (the load, a change or an unban).
fn sent_request(out: &[Command]) -> RequestId {
    let found = out.iter().find_map(|command| match command {
        Command::Rooms(
            RoomsCmd::GetPermissions { request, .. }
            | RoomsCmd::GetBanned { request, .. }
            | RoomsCmd::UnbanUser { request, .. }
            | RoomsCmd::SetUserPowerLevel { request, .. }
            | RoomsCmd::SetEventPowerLevel { request, .. }
            | RoomsCmd::SetPowerDefaults { request, .. },
        ) => Some(*request),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("expected a request, got {out:?}"))
}

/// The request of the `GetBanned` command in `out`.
fn banned_request(out: &[Command]) -> RequestId {
    let found = out.iter().find_map(|command| match command {
        Command::Rooms(RoomsCmd::GetBanned { request, .. }) => Some(*request),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("expected GetBanned, got {out:?}"))
}

/// A tab whose load was answered with `permissions`, and whose banned users were answered
/// with `banned`, `can_unban`.
fn loaded_with_banned(
    permissions: Permissions,
    banned: Vec<BannedMember>,
    can_unban: bool,
) -> State {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    let request = sent_request(&out);
    let banned_answer = banned_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::Permissions {
        request,
        permissions,
    }));
    state.on_event(&Event::Rooms(RoomsEvt::Banned {
        request: banned_answer,
        room: room(),
        banned,
        can_unban,
    }));
    state
}

fn spammer() -> BannedMember {
    BannedMember {
        user: UserId::from("@spam:lattice.test"),
        display_name: Some("Spam".to_owned()),
        reason: Some("Spam links".to_owned()),
        banned_by: alice(),
    }
}

fn level_of_user(state: &State, user: &UserId) -> Option<i64> {
    state
        .permissions()?
        .users
        .iter()
        .find(|entry| entry.user == *user)
        .map(|entry| entry.level)
}

#[test]
fn banned_names_and_reasons_are_masked_in_streamer_mode() {
    use crate::widgets::avatar::set_streamer_mode;
    set_streamer_mode(false);
    assert_eq!(shown_name("@spam:lattice.test"), "@spam:lattice.test");
    assert_eq!(shown_reason("Spam links"), "Spam links");
    set_streamer_mode(true);
    assert_eq!(shown_name("@spam:lattice.test"), streamer::MASK);
    assert_eq!(
        shown_reason("Spam links"),
        streamer::preview("Spam links").into_owned()
    );
    set_streamer_mode(false);
}

#[test]
fn load_queues_get_permissions_and_banned() {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::GetPermissions { room: target, .. }),
            Command::Rooms(RoomsCmd::GetBanned {
                room: banned_room, ..
            }),
        ] => {
            assert_eq!(target, &room());
            assert_eq!(banned_room, &room());
        }
        other => panic!("expected GetPermissions then GetBanned, got {other:?}"),
    }
    assert!(state.permissions().is_none());
}

#[test]
fn permissions_answer_for_other_request_ignored() {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    state.on_event(&Event::Rooms(RoomsEvt::Permissions {
        request: RequestId::next(),
        permissions: permissions(100),
    }));
    assert!(state.permissions().is_none());
}

#[test]
fn load_error_fails_the_tab() {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    let request = sent_request(&out);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(matches!(state.status, Status::Failed));
    assert!(state.permissions().is_none());
}

#[test]
fn banned_list_shown_with_unban_when_allowed() {
    let state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let banned = state.banned.loaded().expect("banned loaded");
    assert_eq!(banned.members, vec![spammer()]);
    assert!(banned.can_unban);
}

#[test]
fn banned_load_error_shows_the_failed_line() {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    let permissions_request = sent_request(&out);
    let banned_answer = banned_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::Permissions {
        request: permissions_request,
        permissions: permissions(100),
    }));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(banned_answer),
        kind: ErrorKind::Forbidden,
    });
    assert!(matches!(state.banned, Load::Failed));
    assert!(!state.shows_banned());
    assert!(state.permissions().is_some());
}

#[test]
fn reload_keeps_the_shown_members() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.load(&mut out);
    assert!(matches!(state.banned, Load::Loaded(_)));
    assert!(state.shows_banned());
    // The answer of the reload replaces the list.
    let answer = banned_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::Banned {
        request: answer,
        room: room(),
        banned: Vec::new(),
        can_unban: true,
    }));
    assert!(!state.shows_banned());
}

#[test]
fn first_load_shows_no_banned_section() {
    let mut state = State::new(room());
    let mut out = Vec::new();
    state.load(&mut out);
    assert!(matches!(state.banned, Load::Idle));
    assert!(!state.shows_banned());
}

#[test]
fn unban_sends_unban_user_when_allowed() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.update(Message::Unban(spammer().user), &mut out);
    match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::UnbanUser {
                room: target,
                user,
                reason: None,
                ..
            }),
        ] => {
            assert_eq!(target, &room());
            assert_eq!(user, &spammer().user);
        }
        other => panic!("expected one UnbanUser, got {other:?}"),
    }
}

#[test]
fn unban_refused_without_can_unban() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], false);
    let mut out = Vec::new();
    state.update(Message::Unban(spammer().user), &mut out);
    assert!(out.is_empty());
}

#[test]
fn unban_refused_for_a_user_not_banned() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.update(Message::Unban(bob()), &mut out);
    assert!(out.is_empty());
}

#[test]
fn confirmed_unban_removes_the_row_without_reading_again() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.update(Message::Unban(spammer().user), &mut out);
    let request = sent_request(&out);
    out.clear();
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    assert!(!state.shows_banned());
    assert!(
        state
            .banned
            .loaded()
            .is_some_and(|banned| banned.members.is_empty())
    );
    assert!(state.unbans.is_empty());
    // No GetBanned is queued: the list is changed in place.
    assert!(out.is_empty());
}

#[test]
fn second_unban_of_the_same_user_in_flight_is_refused() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.update(Message::Unban(spammer().user), &mut out);
    state.update(Message::Unban(spammer().user), &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(state.unbans.len(), 1);
}

#[test]
fn unban_error_shows_failed_flag() {
    let mut state = loaded_with_banned(permissions(100), vec![spammer()], true);
    let mut out = Vec::new();
    state.update(Message::Unban(spammer().user), &mut out);
    let request = sent_request(&out);
    out.clear();
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert!(state.unban_failed);
    assert!(state.unbans.is_empty());
    assert!(out.is_empty());
    assert!(state.shows_banned());
}

#[test]
fn empty_banned_list_is_hidden() {
    let state = loaded_with_banned(permissions(100), Vec::new(), true);
    assert!(!state.shows_banned());
    let filled = loaded_with_banned(permissions(100), vec![spammer()], true);
    assert!(filled.shows_banned());
}

#[test]
fn user_level_change_sends_set_user_power_level() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 100), &mut out);
    let sent = std::mem::take(&mut out);
    match sent.as_slice() {
        [
            Command::Rooms(RoomsCmd::SetUserPowerLevel {
                room: target,
                user,
                level,
                ..
            }),
        ] => {
            assert_eq!(target, &room());
            assert_eq!(user, &bob());
            assert_eq!(*level, 100);
        }
        other => panic!("expected one SetUserPowerLevel, got {other:?}"),
    }
    assert_eq!(level_of_user(&state, &bob()), Some(100));
}

#[test]
fn user_row_not_editable_when_level_not_below_own() {
    let own = permissions(100);
    assert!(!user_editable(&own, 100));
    assert!(user_editable(&own, 50));

    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::User(alice(), 0), &mut out);
    assert!(out.is_empty());
    assert_eq!(level_of_user(&state, &alice()), Some(100));
}

#[test]
fn options_capped_at_own_level() {
    assert_eq!(role_options(50, 0), vec![Role(0), Role(50)]);
    assert_eq!(role_options(100, 0), vec![Role(0), Role(50), Role(100)]);
    // A custom current level shows, between the roles around it.
    assert_eq!(
        role_options(100, 75),
        vec![Role(0), Role(50), Role(75), Role(100)]
    );
}

#[test]
fn custom_level_shows_custom_role() {
    assert_eq!(role_label(75), "Custom (75)");
    assert_eq!(role_label(50), "Moderator");
    assert_eq!(role_label(100), "Admin");
    assert_eq!(role_label(0), "Default");
    let shown: Vec<String> = role_options(100, 75)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(shown.contains(&"Custom (75)".to_owned()), "{shown:?}");
}

#[test]
fn defaults_change_sends_whole_struct() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::Defaults(DefaultField::Ban, 100), &mut out);
    let sent = std::mem::take(&mut out);
    match sent.as_slice() {
        [Command::Rooms(RoomsCmd::SetPowerDefaults { defaults: sent, .. })] => {
            assert_eq!(
                *sent,
                PowerDefaults {
                    ban: 100,
                    ..defaults()
                }
            );
        }
        other => panic!("expected one SetPowerDefaults, got {other:?}"),
    }
    assert_eq!(state.permissions().map(|p| p.defaults.ban), Some(100));
}

#[test]
fn event_change_sends_set_event_power_level() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::Event("m.room.name".to_owned(), 100), &mut out);
    match std::mem::take(&mut out).as_slice() {
        [
            Command::Rooms(RoomsCmd::SetEventPowerLevel {
                event_type, level, ..
            }),
        ] => {
            assert_eq!(event_type, "m.room.name");
            assert_eq!(*level, 100);
        }
        other => panic!("expected one SetEventPowerLevel, got {other:?}"),
    }
}

#[test]
fn error_restores_previous_level() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 100), &mut out);
    let request = sent_request(&out);
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(level_of_user(&state, &bob()), Some(50));
    assert!(state.failed);
}

#[test]
fn action_done_forgets_the_change() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 100), &mut out);
    let request = sent_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(level_of_user(&state, &bob()), Some(100));
    assert!(!state.failed);
}

#[test]
fn change_above_own_level_sends_nothing() {
    let mut state = loaded_state(permissions(50));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 100), &mut out);
    assert!(out.is_empty());
    assert_eq!(level_of_user(&state, &bob()), Some(50));
}

#[test]
fn event_row_needs_power_levels_level() {
    // Our level is 50, below the 100 needed to change the power levels.
    let mut state = loaded_state(permissions(50));
    let mut out = Vec::new();
    state.update(Message::Event("m.room.name".to_owned(), 0), &mut out);
    assert!(out.is_empty());
}

#[test]
fn user_row_text_without_power_levels_power() {
    // Our level is 50 and the power levels need 100: Bob (50) is shown as text, so the
    // dropdown gate used by `user_row` refuses him too, as `change` does.
    let own = permissions(50);
    assert!(!user_editable(&own, 50));
    assert!(!user_editable(&own, 0));

    let mut state = loaded_state(permissions(50));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 0), &mut out);
    assert!(out.is_empty());
    assert_eq!(level_of_user(&state, &bob()), Some(50));
}

#[test]
fn two_user_changes_first_fails_keeps_second() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::User(bob(), 75), &mut out);
    let first = sent_request(&out);
    out.clear();
    state.update(Message::User(bob(), 0), &mut out);
    let second = sent_request(&out);

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(first),
        kind: ErrorKind::Forbidden,
    });
    // The first change failed, the shown level stays at the second change.
    assert_eq!(level_of_user(&state, &bob()), Some(0));
    assert!(state.failed);

    // When the second one fails too, Bob goes back to his level before both.
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(second),
        kind: ErrorKind::Forbidden,
    });
    assert_eq!(level_of_user(&state, &bob()), Some(50));
}

#[test]
fn defaults_second_change_refused_while_pending() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::Defaults(DefaultField::Ban, 100), &mut out);
    assert_eq!(out.len(), 1);
    out.clear();
    state.update(Message::Defaults(DefaultField::Kick, 100), &mut out);
    assert!(out.is_empty());
    let shown = state.permissions().map(|p| p.defaults);
    assert_eq!(shown.map(|d| d.ban), Some(100));
    assert_eq!(shown.map(|d| d.kick), Some(50));
}

#[test]
fn defaults_built_from_confirmed_values() {
    let mut state = loaded_state(permissions(100));
    let mut out = Vec::new();
    state.update(Message::Defaults(DefaultField::Ban, 100), &mut out);
    let first = sent_request(&out);
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: first }));
    out.clear();

    // The next change carries the confirmed ban (100) and the new kick (0).
    state.update(Message::Defaults(DefaultField::Kick, 0), &mut out);
    match out.as_slice() {
        [Command::Rooms(RoomsCmd::SetPowerDefaults { defaults: sent, .. })] => {
            assert_eq!(
                *sent,
                PowerDefaults {
                    ban: 100,
                    kick: 0,
                    ..defaults()
                }
            );
        }
        other => panic!("expected one SetPowerDefaults, got {other:?}"),
    }
}

#[test]
fn no_privileged_copy_names_the_space_for_a_space() {
    assert_eq!(
        no_privileged_copy(true),
        "No users have specific privileges in this space"
    );
    assert_eq!(
        no_privileged_copy(false),
        "No users have specific privileges in this room"
    );
}
