use lattice_core::api::{Area, ErrorKind};

use super::*;

fn room() -> RoomId {
    RoomId::from("!room:lattice.test")
}

fn alice() -> UserId {
    UserId::from("@alice:lattice.test")
}

fn settings(name: &str) -> RoomSettings {
    RoomSettings {
        room: room(),
        name: Some(name.to_owned()),
        topic: Some("Weekly".to_owned()),
        avatar: None,
        url_previews: false,
    }
}

fn aliases(local: &[&str], canonical: Option<&str>) -> RoomAliases {
    RoomAliases {
        room: room(),
        canonical: canonical.map(str::to_owned),
        published: Vec::new(),
        local: local.iter().map(|alias| (*alias).to_owned()).collect(),
    }
}

/// A tab whose two loads are answered with `aliases`.
fn loaded_with(own_user: Option<UserId>, aliases: RoomAliases) -> State {
    let mut state = State::new(room(), own_user, false);
    let mut out = Vec::new();
    state.load(&mut out);
    for command in out {
        let event = match command {
            Command::Rooms(RoomsCmd::GetRoomSettings { request, .. }) => RoomsEvt::RoomSettings {
                request,
                settings: settings("Design review"),
            },
            Command::Rooms(RoomsCmd::GetAliases { request, .. }) => RoomsEvt::Aliases {
                request,
                aliases: aliases.clone(),
            },
            other => panic!("unexpected {other:?}"),
        };
        state.on_event(&Event::Rooms(event), &mut Vec::new());
    }
    state
}

/// A tab with one main address, answered for `own_user`.
fn loaded_state(own_user: Option<UserId>) -> State {
    loaded_with(
        own_user,
        aliases(&["#design:lattice.test"], Some("#design:lattice.test")),
    )
}

/// The request and the command of the single command in `out`.
fn single(out: &[Command]) -> &Command {
    match out {
        [command] => command,
        other => panic!("expected one command, got {other:?}"),
    }
}

#[test]
fn avatar_preview_shows_the_new_picture_and_keeps_the_drafts() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.set_avatar("image/png".to_owned(), vec![1, 2, 3], &mut out);
    let upload = match single(&out) {
        Command::Rooms(RoomsCmd::SetRoomAvatar { request, .. }) => *request,
        other => panic!("expected SetRoomAvatar, got {other:?}"),
    };
    state.update(Message::Name("Typed meanwhile".to_owned()), &mut Vec::new());

    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: upload }),
        &mut Vec::new(),
    );
    let mut out = Vec::new();
    state.refresh_avatar(upload, &mut out);
    let read = match single(&out) {
        Command::Rooms(RoomsCmd::GetRoomSettings { request, .. }) => *request,
        other => panic!("expected GetRoomSettings, got {other:?}"),
    };
    let mut fresh = settings("Design review");
    fresh.avatar = Some(MxcUri::from("mxc://lattice.test/avatar"));
    state.on_event(
        &Event::Rooms(RoomsEvt::RoomSettings {
            request: read,
            settings: fresh,
        }),
        &mut Vec::new(),
    );

    let loaded = state.settings.loaded().expect("the settings are loaded");
    assert!(loaded.has_avatar);
    assert_eq!(
        loaded.avatar,
        Some(MxcUri::from("mxc://lattice.test/avatar"))
    );
    assert_eq!(state.name_draft, "Typed meanwhile");
}

/// The answer of the core to `request` when it failed.
fn failed(request: RequestId) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Forbidden,
    }
}

fn name_of(state: &State) -> Option<&str> {
    state.settings.loaded().and_then(|s| s.name.as_deref())
}

fn topic_of(state: &State) -> Option<&str> {
    state.settings.loaded().and_then(|s| s.topic.as_deref())
}

#[test]
fn load_queues_settings_and_aliases() {
    let mut state = State::new(room(), None, false);
    let mut out = Vec::new();

    state.load(&mut out);

    assert!(matches!(
        out.as_slice(),
        [
            Command::Rooms(RoomsCmd::GetRoomSettings { .. }),
            Command::Rooms(RoomsCmd::GetAliases { .. }),
        ]
    ));
}

#[test]
fn space_general_hides_url_previews() {
    assert!(!State::new(room(), None, true).shows_url_previews());
    assert!(State::new(room(), None, false).shows_url_previews());
}

#[test]
fn save_name_is_optimistic_and_reverts_on_error() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::Name("Renamed".to_owned()), &mut out);
    state.update(Message::SaveName, &mut out);

    let request = match single(&out) {
        Command::Rooms(RoomsCmd::SetRoomName {
            request,
            room: target,
            name,
        }) => {
            assert_eq!(target, &room());
            assert_eq!(name, "Renamed");
            *request
        }
        other => panic!("expected SetRoomName, got {other:?}"),
    };
    assert_eq!(name_of(&state), Some("Renamed"));

    state.on_event(&failed(request), &mut Vec::new());

    assert_eq!(name_of(&state), Some("Design review"));
    assert_eq!(state.name_draft, "Renamed", "the draft stays as typed");
    assert!(state.failed);
}

#[test]
fn save_name_is_off_while_the_name_is_saved() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    assert!(!state.name_changed());
    state.update(Message::SaveName, &mut out);
    assert!(out.is_empty(), "an unchanged name sent {out:?}");

    state.update(Message::Name("Design review ".to_owned()), &mut out);
    assert!(!state.name_changed(), "spaces around the same name");
    state.update(Message::SaveName, &mut out);
    assert!(out.is_empty(), "a name only trimmed sent {out:?}");
}

#[test]
fn save_name_is_on_once_the_name_is_edited() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.update(Message::Name("Renamed".to_owned()), &mut out);
    assert!(state.name_changed());
    state.update(Message::SaveName, &mut out);

    assert!(matches!(
        single(&out),
        Command::Rooms(RoomsCmd::SetRoomName { name, .. }) if name == "Renamed"
    ));
}

#[test]
fn save_name_is_refused_for_an_empty_name() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.update(Message::Name("   ".to_owned()), &mut out);
    assert!(!state.name_changed(), "a blank name is not offered");
    state.update(Message::SaveName, &mut out);

    assert!(out.is_empty(), "a blank name was sent: {out:?}");
}

#[test]
fn save_name_is_off_again_once_saved() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::Name("Renamed".to_owned()), &mut out);
    state.update(Message::SaveName, &mut out);

    assert!(!state.name_changed(), "the saved name is the one shown");
    state.update(Message::SaveName, &mut out);
    assert_eq!(out.len(), 1, "a second save sent {out:?}");
}

#[test]
fn save_topic_follows_the_topic_only() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.update(Message::Name("Renamed".to_owned()), &mut out);
    assert!(state.name_changed());
    assert!(!state.topic_changed(), "the name does not change the topic");
    state.update(Message::SaveTopic, &mut out);
    assert!(out.is_empty());

    state.update(Message::Topic("Daily".to_owned()), &mut out);
    assert!(state.topic_changed());
    state.update(Message::SaveTopic, &mut out);
    assert!(matches!(
        single(&out),
        Command::Rooms(RoomsCmd::SetRoomTopic { topic, .. }) if topic == "Daily"
    ));
}

#[test]
fn save_is_off_before_the_settings_load() {
    let state = State::new(room(), None, false);

    assert!(!state.name_changed());
    assert!(!state.topic_changed());
}

#[test]
fn two_changes_first_fails_keeps_second() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::Name("Renamed".to_owned()), &mut out);
    state.update(Message::SaveName, &mut out);
    state.update(Message::Topic("Daily".to_owned()), &mut out);
    state.update(Message::SaveTopic, &mut out);
    let (name, topic) = match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::SetRoomName { request: name, .. }),
            Command::Rooms(RoomsCmd::SetRoomTopic { request: topic, .. }),
        ] => (*name, *topic),
        other => panic!("expected a name and a topic, got {other:?}"),
    };

    state.on_event(&failed(name), &mut Vec::new());

    assert_eq!(name_of(&state), Some("Design review"));
    assert_eq!(topic_of(&state), Some("Daily"));

    state.on_event(&failed(topic), &mut Vec::new());

    assert_eq!(topic_of(&state), Some("Weekly"));
}

#[test]
fn two_names_first_fails_keeps_second() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::Name("First".to_owned()), &mut out);
    state.update(Message::SaveName, &mut out);
    state.update(Message::Name("Second".to_owned()), &mut out);
    state.update(Message::SaveName, &mut out);
    let (first, second) = match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::SetRoomName { request: first, .. }),
            Command::Rooms(RoomsCmd::SetRoomName {
                request: second, ..
            }),
        ] => (*first, *second),
        other => panic!("expected two names, got {other:?}"),
    };

    state.on_event(&failed(first), &mut Vec::new());
    assert_eq!(name_of(&state), Some("Second"));

    state.on_event(&failed(second), &mut Vec::new());
    assert_eq!(name_of(&state), Some("Design review"));
}

#[test]
fn action_done_forgets_the_change() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::Topic("Daily".to_owned()), &mut out);
    state.update(Message::SaveTopic, &mut out);
    let request = match single(&out) {
        Command::Rooms(RoomsCmd::SetRoomTopic { request, .. }) => *request,
        other => panic!("expected SetRoomTopic, got {other:?}"),
    };

    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request }),
        &mut Vec::new(),
    );
    state.on_event(&failed(request), &mut Vec::new());

    assert_eq!(topic_of(&state), Some("Daily"));
    assert!(!state.failed);
}

#[test]
fn url_previews_sends_the_new_value() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.update(Message::UrlPreviews(true), &mut out);

    assert!(matches!(
        single(&out),
        Command::Rooms(RoomsCmd::SetUrlPreviews { enabled: true, .. })
    ));
    assert!(state.settings.loaded().is_some_and(|s| s.url_previews));
}

#[test]
fn avatar_upload_marks_the_room_and_sends_the_picture() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.set_avatar("image/png".to_owned(), vec![1, 2], &mut out);

    match single(&out) {
        Command::Rooms(RoomsCmd::SetRoomAvatar { mime, data, .. }) => {
            assert_eq!(mime, "image/png");
            assert_eq!(data, &[1, 2]);
        }
        other => panic!("expected SetRoomAvatar, got {other:?}"),
    }
    assert!(state.settings.loaded().is_some_and(|s| s.has_avatar));
}

#[test]
fn add_alias_uses_own_server_for_a_bare_name() {
    let mut state = loaded_state(Some(alice()));
    let mut out = Vec::new();
    state.update(Message::AliasDraft("team".to_owned()), &mut out);

    state.update(Message::AddAlias, &mut out);

    match single(&out) {
        Command::Rooms(RoomsCmd::AddLocalAlias { alias, .. }) => {
            assert_eq!(alias, "#team:lattice.test");
        }
        other => panic!("expected AddLocalAlias, got {other:?}"),
    }
    assert!(state.alias_draft.is_empty(), "cleared once queued");
}

#[test]
fn add_alias_without_server_sends_nothing() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(Message::AliasDraft("team".to_owned()), &mut out);

    state.update(Message::AddAlias, &mut out);

    assert!(out.is_empty());
    assert_eq!(state.alias_draft, "team", "the draft stays as typed");
    assert_eq!(state.alias_error, Some(AliasError::NoServer));
}

#[test]
fn alias_rejects_empty_whitespace_and_colon() {
    for typed in ["", "   ", "te am", "team:", ":team", "te:am:x", "#"] {
        let mut state = loaded_state(Some(alice()));
        let mut out = Vec::new();
        state.update(Message::AliasDraft(typed.to_owned()), &mut out);

        state.update(Message::AddAlias, &mut out);

        assert!(out.is_empty(), "{typed:?} sent {out:?}");
        assert_eq!(state.alias_draft, typed, "the draft stays as typed");
        assert_eq!(state.alias_error, Some(AliasError::Invalid), "{typed:?}");
    }
}

#[test]
fn full_alias_keeps_a_complete_address() {
    let alice = alice();
    assert_eq!(
        full_alias("#other:matrix.test", Some(&alice)),
        Ok("#other:matrix.test".to_owned())
    );
    assert_eq!(
        full_alias("other:matrix.test", Some(&alice)),
        Ok("#other:matrix.test".to_owned())
    );
    assert_eq!(full_alias("  ", Some(&alice)), Err(AliasError::Invalid));
}

#[test]
fn set_main_and_publish_send_alias_commands() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();

    state.update(
        Message::SetMain(Some("#design:lattice.test".to_owned())),
        &mut out,
    );
    state.update(
        Message::Publish("#design:lattice.test".to_owned(), true),
        &mut out,
    );

    assert!(matches!(
        out.as_slice(),
        [
            Command::Rooms(RoomsCmd::SetCanonicalAlias { alias: Some(_), .. }),
            Command::Rooms(RoomsCmd::SetAliasPublished {
                published: true,
                ..
            }),
        ]
    ));
}

#[test]
fn alias_error_restores_the_addresses() {
    let mut state = loaded_state(None);
    let mut out = Vec::new();
    state.update(
        Message::RemoveAlias("#design:lattice.test".to_owned()),
        &mut out,
    );
    let request = match single(&out) {
        Command::Rooms(RoomsCmd::RemoveLocalAlias { request, .. }) => *request,
        other => panic!("expected RemoveLocalAlias, got {other:?}"),
    };

    state.on_event(&failed(request), &mut Vec::new());

    assert_eq!(state.aliases.loaded().map(|a| a.local.len()), Some(1));
    assert_eq!(
        state.aliases.loaded().and_then(|a| a.canonical.clone()),
        Some("#design:lattice.test".to_owned())
    );
}

#[test]
fn alias_error_keeps_the_other_addresses_changes() {
    let mut state = loaded_with(None, aliases(&["#a:lattice.test", "#b:lattice.test"], None));
    let mut out = Vec::new();
    state.update(
        Message::Publish("#a:lattice.test".to_owned(), true),
        &mut out,
    );
    state.update(Message::RemoveAlias("#b:lattice.test".to_owned()), &mut out);
    let remove = match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::SetAliasPublished { .. }),
            Command::Rooms(RoomsCmd::RemoveLocalAlias { request, .. }),
        ] => *request,
        other => panic!("expected publish and remove, got {other:?}"),
    };

    state.on_event(&failed(remove), &mut Vec::new());

    let shown = state.aliases.loaded();
    assert_eq!(
        shown.map(|a| a.local.clone()),
        Some(vec![
            "#a:lattice.test".to_owned(),
            "#b:lattice.test".to_owned()
        ])
    );
    assert_eq!(
        shown.map(|a| a.published.clone()),
        Some(vec!["#a:lattice.test".to_owned()])
    );
}

#[test]
fn removed_address_is_sent_in_full_and_the_list_is_read_again_once_answered() {
    let mut state = loaded_with(None, aliases(&["#a:lattice.test", "#b:lattice.test"], None));
    let mut out = Vec::new();
    state.update(Message::RemoveAlias("#b:lattice.test".to_owned()), &mut out);
    let request = match single(&out) {
        Command::Rooms(RoomsCmd::RemoveLocalAlias { request, alias, .. }) => {
            assert_eq!(alias, "#b:lattice.test");
            *request
        }
        other => panic!("expected RemoveLocalAlias, got {other:?}"),
    };

    let mut after = Vec::new();
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }), &mut after);
    let refresh = match single(&after) {
        Command::Rooms(RoomsCmd::GetAliases { request, .. }) => *request,
        other => panic!("expected GetAliases, got {other:?}"),
    };
    // The server answers with its own list, which the tab shows in place of the optimistic one.
    state.on_event(
        &Event::Rooms(RoomsEvt::Aliases {
            request: refresh,
            aliases: aliases(&["#a:lattice.test"], None),
        }),
        &mut Vec::new(),
    );
    assert_eq!(
        state.aliases.loaded().map(|a| a.local.clone()),
        Some(vec!["#a:lattice.test".to_owned()])
    );
}

#[test]
fn address_refresh_waits_until_no_other_address_change_is_in_flight() {
    let mut state = loaded_with(None, aliases(&["#a:lattice.test", "#b:lattice.test"], None));
    let mut out = Vec::new();
    state.update(
        Message::Publish("#a:lattice.test".to_owned(), true),
        &mut out,
    );
    state.update(Message::RemoveAlias("#b:lattice.test".to_owned()), &mut out);
    let (publish, remove) = match out.as_slice() {
        [
            Command::Rooms(RoomsCmd::SetAliasPublished {
                request: publish, ..
            }),
            Command::Rooms(RoomsCmd::RemoveLocalAlias {
                request: remove, ..
            }),
        ] => (*publish, *remove),
        other => panic!("expected two address commands, got {other:?}"),
    };

    let mut after = Vec::new();
    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: publish }),
        &mut after,
    );
    assert!(after.is_empty(), "the remove still waits: {after:?}");
    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: remove }),
        &mut after,
    );
    assert!(
        matches!(single(&after), Command::Rooms(RoomsCmd::GetAliases { .. })),
        "{after:?}"
    );
}
