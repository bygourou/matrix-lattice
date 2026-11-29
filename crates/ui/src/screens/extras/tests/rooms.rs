use super::*;

#[test]
fn init_queues_get_features() {
    let mut state = State::default();
    state.init();
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::GetFeatures { .. }),
            Command::Extras(ExtrasCmd::GetHiddenRooms { .. }),
            Command::Extras(ExtrasCmd::GetPinnedRooms { .. }),
            Command::Extras(ExtrasCmd::GetRoomListSections { .. }),
            Command::Extras(ExtrasCmd::GetSavedMessages { .. }),
            Command::Extras(ExtrasCmd::GetSubscriptions { .. }),
            Command::Extras(ExtrasCmd::GetGifSettings { .. }),
            Command::Extras(ExtrasCmd::GetDeletedMessages { .. }),
            Command::Extras(ExtrasCmd::GetLoggerLimits { .. }),
            Command::Extras(ExtrasCmd::GetStatusMode { .. }),
            Command::Extras(ExtrasCmd::GetChoices { .. }),
        ] => {}
        other => panic!(
            "expected GetFeatures, GetHiddenRooms, GetPinnedRooms, GetRoomListSections, \
             GetSavedMessages, GetSubscriptions, GetGifSettings, GetDeletedMessages, \
             GetLoggerLimits, GetStatusMode then GetChoices, got {other:?}"
        ),
    }
}

#[test]
fn toggle_updates_set_and_queues_set_feature() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::PinRooms, true));
    assert!(state.is_enabled(FeatureId::PinRooms));
    let (_, feature, enabled) = only_set(&mut state);
    assert_eq!((feature, enabled), (FeatureId::PinRooms, true));

    let _ = state.update(Message::Toggle(FeatureId::PinRooms, false));
    assert!(!state.is_enabled(FeatureId::PinRooms));
    let (_, feature, enabled) = only_set(&mut state);
    assert_eq!((feature, enabled), (FeatureId::PinRooms, false));
}

#[test]
fn features_event_replaces_set() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    state.on_event(&features(&[FeatureId::Themes]));
    assert!(state.is_enabled(FeatureId::Themes));
    assert!(!state.is_enabled(FeatureId::HideRoom));
}

#[test]
fn error_for_pending_request_sets_error_and_refetches() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (request, _, _) = only_set(&mut state);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.error);
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
        other => panic!("expected one GetFeatures, got {other:?}"),
    };
    // The refetch answer reverts the switch and keeps the error shown.
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(refetch),
        enabled: Vec::new(),
    }));
    assert!(!state.is_enabled(FeatureId::HideRoom));
    assert!(state.error);
}

#[test]
fn toggle_before_load_queues_nothing() {
    let mut state = State::default();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    assert!(!state.is_enabled(FeatureId::HideRoom));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn answer_releases_guard_for_later_reads() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (request, _, _) = only_set(&mut state);
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(request),
        enabled: vec![FeatureId::HideRoom],
    }));
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(RequestId(u64::MAX)),
        enabled: vec![FeatureId::Themes],
    }));
    assert!(state.is_enabled(FeatureId::Themes));
}

#[test]
fn failed_refetch_shows_switches_as_loading() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (request, _, _) = only_set(&mut state);
    let error = |request| Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    };
    state.on_event(&error(request));
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
        other => panic!("expected one GetFeatures, got {other:?}"),
    };
    state.on_event(&error(refetch));
    assert!(state.error);
    assert!(state.features.is_none());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn answer_to_older_toggle_is_ignored() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (first, _, _) = only_set(&mut state);
    let _ = state.update(Message::Toggle(FeatureId::Themes, true));
    // The Themes mod reads its list as soon as its switch is on, with the SetFeature.
    let _ = state.take_outbox();
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(first),
        enabled: vec![FeatureId::HideRoom],
    }));
    assert!(state.is_enabled(FeatureId::Themes));
}

#[test]
fn error_for_other_request_is_ignored() {
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let _ = only_set(&mut state);
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(RequestId(u64::MAX)),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(!state.error);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn is_enabled_false_while_not_loaded() {
    let state = State::default();
    for feature in FeatureId::ALL {
        assert!(!state.is_enabled(feature));
    }
}

pub(super) fn hidden(room: &str, name: &str) -> HiddenRoom {
    HiddenRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
    }
}

/// The single queued extras command, a hidden rooms one.
pub(super) fn only_hidden(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

#[test]
fn hide_room_queues_command_with_empty_name() {
    let mut state = loaded();
    let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
    match only_hidden(&mut state) {
        ExtrasCmd::HideRoom { room, name, .. } => {
            assert_eq!(room, RoomId::from("!a:example.org"));
            assert!(name.is_empty());
        }
        other => panic!("expected HideRoom, got {other:?}"),
    }
}

#[test]
fn unhide_removes_optimistically_and_queues() {
    let mut state = loaded();
    state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
        request: None,
        rooms: vec![hidden("!a:example.org", "A"), hidden("!b:example.org", "B")],
    }));
    let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
    assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
    assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
    match only_hidden(&mut state) {
        ExtrasCmd::UnhideRoom { room, .. } => {
            assert_eq!(room, RoomId::from("!a:example.org"));
        }
        other => panic!("expected UnhideRoom, got {other:?}"),
    }
}

#[test]
fn hidden_rooms_event_replaces_list() {
    let mut state = loaded();
    state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
        request: None,
        rooms: vec![hidden("!a:example.org", "A")],
    }));
    state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
        request: None,
        rooms: vec![hidden("!b:example.org", "B")],
    }));
    assert!(!state.is_room_hidden(&RoomId::from("!a:example.org")));
    assert!(state.is_room_hidden(&RoomId::from("!b:example.org")));
    assert_eq!(state.hidden_rooms, vec![hidden("!b:example.org", "B")]);
}

#[test]
fn hidden_error_for_pending_request_sets_error() {
    let mut state = loaded();
    let _ = state.update(Message::HideRoom(RoomId::from("!a:example.org")));
    let request = match only_hidden(&mut state) {
        ExtrasCmd::HideRoom { request, .. } => request,
        other => panic!("expected HideRoom, got {other:?}"),
    };
    state.on_event(&Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    });
    assert!(state.hidden_error);
    // The stored list is read again, once; its answer keeps the error shown.
    let refetch = match only_hidden(&mut state) {
        ExtrasCmd::GetHiddenRooms { request } => request,
        other => panic!("expected GetHiddenRooms, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
        request: Some(refetch),
        rooms: Vec::new(),
    }));
    assert!(state.hidden_error);
    assert!(state.hidden_loaded());
}

#[test]
fn failed_refetch_of_hidden_rooms_is_not_retried() {
    let mut state = loaded();
    let _ = state.update(Message::UnhideRoom(RoomId::from("!a:example.org")));
    let error = |request| Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    };
    let ExtrasCmd::UnhideRoom { request, .. } = only_hidden(&mut state) else {
        panic!("expected UnhideRoom");
    };
    state.on_event(&error(request));
    let ExtrasCmd::GetHiddenRooms { request: refetch } = only_hidden(&mut state) else {
        panic!("expected GetHiddenRooms");
    };
    state.on_event(&error(refetch));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn turning_hide_room_off_leaves_hidden_rooms_page() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::HideRoom]));
    let _ = state.update(Message::SelectPage(SettingsPage::HiddenRooms));
    state.on_event(&features(&[]));
    assert_eq!(state.page, SettingsPage::Features);
}

#[test]
fn init_queues_get_hidden_rooms() {
    let mut state = State::default();
    state.hidden_rooms.push(hidden("!a:example.org", "A"));
    state.init();
    let commands = state.take_outbox();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, Command::Extras(ExtrasCmd::GetHiddenRooms { .. }))),
        "{commands:?}"
    );
    assert!(state.hidden_rooms.is_empty());
}

#[test]
fn hidden_rooms_page_only_when_feature_on() {
    let mut state = loaded();
    assert_eq!(
        state.settings_pages(),
        vec![SettingsPage::Features, SettingsPage::BlurMedia]
    );
    state.on_event(&features(&[FeatureId::HideRoom]));
    assert_eq!(
        state.settings_pages(),
        vec![
            SettingsPage::Features,
            SettingsPage::BlurMedia,
            SettingsPage::HiddenRooms
        ]
    );
}

pub(super) fn pinned(room: &str, name: &str) -> PinnedRoom {
    PinnedRoom {
        room: RoomId::from(room),
        name: name.to_owned(),
        avatar: None,
        unread_count: 0,
        highlight_count: 0,
    }
}

/// The single queued extras command, a pinned rooms one.
pub(super) fn only_pinned(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

pub(super) fn pinned_event(request: Option<RequestId>, rooms: Vec<PinnedRoom>) -> Event {
    Event::Extras(ExtrasEvt::PinnedRooms { request, rooms })
}

#[test]
fn pin_queues_command_and_answer_fills_list() {
    let mut state = loaded();
    let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
    let request = match only_pinned(&mut state) {
        ExtrasCmd::PinRoom { request, room } => {
            assert_eq!(room, RoomId::from("!a:example.org"));
            request
        }
        other => panic!("expected PinRoom, got {other:?}"),
    };
    assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
    state.on_event(&pinned_event(
        Some(request),
        vec![pinned("!a:example.org", "A")],
    ));
    assert!(state.is_room_pinned(&RoomId::from("!a:example.org")));
    assert_eq!(state.pinned_rooms(), [pinned("!a:example.org", "A")]);
}

#[test]
fn unpin_removes_at_once_and_queues() {
    let mut state = loaded();
    state.on_event(&pinned_event(
        None,
        vec![pinned("!a:example.org", "A"), pinned("!b:example.org", "B")],
    ));
    let _ = state.update(Message::UnpinRoom(RoomId::from("!a:example.org")));
    assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
    assert!(state.is_room_pinned(&RoomId::from("!b:example.org")));
    match only_pinned(&mut state) {
        ExtrasCmd::UnpinRoom { room, .. } => {
            assert_eq!(room, RoomId::from("!a:example.org"));
        }
        other => panic!("expected UnpinRoom, got {other:?}"),
    }
}

pub(super) fn timed_mutes_event(mutes: Vec<TimedMute>) -> Event {
    Event::Extras(ExtrasEvt::TimedMutes {
        request: None,
        mutes,
    })
}

#[test]
fn mute_queues_nothing_while_the_feature_is_off() {
    let mut state = loaded();
    let _ = state.update(Message::MuteRoom(
        RoomId::from("!a:example.org"),
        MuteDuration::OneHour,
    ));
    let _ = state.update(Message::UnmuteRoom(RoomId::from("!a:example.org")));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn mute_and_unmute_queue_commands_when_the_feature_is_on() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::TimedMute]));
    let _ = state.update(Message::MuteRoom(
        RoomId::from("!a:example.org"),
        MuteDuration::EightHours,
    ));
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::MuteRoom { room, duration, .. })] => {
            assert_eq!(room, &RoomId::from("!a:example.org"));
            assert_eq!(*duration, MuteDuration::EightHours);
        }
        other => panic!("expected MuteRoom, got {other:?}"),
    }
    let _ = state.update(Message::UnmuteRoom(RoomId::from("!a:example.org")));
    match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::UnmuteRoom { room, .. })] => {
            assert_eq!(room, &RoomId::from("!a:example.org"));
        }
        other => panic!("expected UnmuteRoom, got {other:?}"),
    }
}

#[test]
fn stale_timed_mute_answer_is_ignored() {
    let mut state = loaded();
    let room = RoomId::from("!a:example.org");
    state.on_event(&features(&[FeatureId::TimedMute]));
    let _ = state.update(Message::MuteRoom(room.clone(), MuteDuration::OneHour));
    let muted = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::MuteRoom { request, .. })] => *request,
        other => panic!("expected MuteRoom, got {other:?}"),
    };
    let _ = state.update(Message::UnmuteRoom(room.clone()));
    let unmuted = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::UnmuteRoom { request, .. })] => *request,
        other => panic!("expected UnmuteRoom, got {other:?}"),
    };
    let muted_list = vec![TimedMute {
        room: room.clone(),
        until_ms: Some(5),
    }];

    // The answer to the mute is older than the unmute still in flight: it must not apply.
    state.on_event(&Event::Extras(ExtrasEvt::TimedMutes {
        request: Some(muted),
        mutes: muted_list.clone(),
    }));
    assert!(!state.is_timed_muted(&room));

    state.on_event(&Event::Extras(ExtrasEvt::TimedMutes {
        request: Some(unmuted),
        mutes: muted_list,
    }));
    assert!(state.is_timed_muted(&room));
}

#[test]
fn timed_mutes_replace_the_list_and_logout_clears_it() {
    let mut state = loaded();
    let room = RoomId::from("!a:example.org");
    state.on_event(&timed_mutes_event(vec![TimedMute {
        room: room.clone(),
        until_ms: Some(5),
    }]));
    assert!(state.is_timed_muted(&room));
    state.on_event(&timed_mutes_event(Vec::new()));
    assert!(!state.is_timed_muted(&room));

    state.on_event(&timed_mutes_event(vec![TimedMute {
        room: room.clone(),
        until_ms: None,
    }]));
    assert!(state.is_timed_muted(&room));
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert!(!state.is_timed_muted(&room));
}

#[test]
fn older_pinned_answer_is_ignored_while_later_request_pending() {
    let mut state = loaded();
    let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
    let first = match only_pinned(&mut state) {
        ExtrasCmd::PinRoom { request, .. } => request,
        other => panic!("expected PinRoom, got {other:?}"),
    };
    let _ = state.update(Message::PinRoom(RoomId::from("!b:example.org")));
    let _ = only_pinned(&mut state);
    state.on_event(&pinned_event(
        Some(first),
        vec![pinned("!a:example.org", "A")],
    ));
    assert!(state.pinned_rooms().is_empty());
}

#[test]
fn push_ignored_while_pending_applied_when_idle() {
    let mut state = loaded();
    let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
    let request = match only_pinned(&mut state) {
        ExtrasCmd::PinRoom { request, .. } => request,
        other => panic!("expected PinRoom, got {other:?}"),
    };
    state.on_event(&pinned_event(None, vec![pinned("!b:example.org", "B")]));
    assert!(state.pinned_rooms().is_empty());

    state.on_event(&pinned_event(
        Some(request),
        vec![pinned("!a:example.org", "A")],
    ));
    state.on_event(&pinned_event(None, vec![pinned("!b:example.org", "B")]));
    assert!(state.is_room_pinned(&RoomId::from("!b:example.org")));
    assert!(!state.is_room_pinned(&RoomId::from("!a:example.org")));
}

#[test]
fn empty_push_applies_while_pending() {
    let mut state = loaded();
    state.on_event(&pinned_event(None, vec![pinned("!a:example.org", "A")]));
    let _ = state.update(Message::PinRoom(RoomId::from("!b:example.org")));
    let _ = state.take_outbox();

    // The logout push: the request in flight will fail, the old rooms must go now.
    state.on_event(&pinned_event(None, Vec::new()));

    assert!(state.pinned_rooms().is_empty());
}

#[test]
fn error_on_latest_pin_queues_one_refetch_and_failing_refetch_queues_none() {
    let mut state = loaded();
    let _ = state.update(Message::PinRoom(RoomId::from("!a:example.org")));
    let request = match only_pinned(&mut state) {
        ExtrasCmd::PinRoom { request, .. } => request,
        other => panic!("expected PinRoom, got {other:?}"),
    };
    let error = |request| Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    };
    state.on_event(&error(request));
    let refetch = match only_pinned(&mut state) {
        ExtrasCmd::GetPinnedRooms { request } => request,
        other => panic!("expected GetPinnedRooms, got {other:?}"),
    };
    state.on_event(&error(refetch));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn open_pinned_room_pushes_open_room_intent() {
    let mut state = loaded();
    let _ = state.update(Message::OpenPinnedRoom(RoomId::from("!a:example.org")));
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenRoom(RoomId::from("!a:example.org"))]
    );
}

pub(super) fn sections_event(request: Option<RequestId>, hidden: &[RoomListSection]) -> Event {
    Event::Extras(ExtrasEvt::RoomListSections {
        request,
        hidden: hidden.to_vec(),
    })
}

/// The single queued extras command, a room list sections one.
pub(super) fn only_sections(state: &mut State) -> ExtrasCmd {
    match state.take_outbox().as_slice() {
        [Command::Extras(command)] => command.clone(),
        other => panic!("expected one extras command, got {other:?}"),
    }
}

pub(super) fn section_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }
}

#[test]
fn toggle_off_queues_set_section_and_updates_at_once() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    assert!(!state.is_section_visible(RoomListSection::People));
    match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection {
            section, visible, ..
        } => assert_eq!((section, visible), (RoomListSection::People, false)),
        other => panic!("expected SetRoomListSection, got {other:?}"),
    }
}

#[test]
fn toggle_before_sections_load_queues_nothing() {
    let mut state = loaded();
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    assert!(state.take_outbox().is_empty());
    assert!(state.is_section_visible(RoomListSection::People));
}

#[test]
fn older_sections_answer_ignored_while_later_toggle_pending() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let first = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };
    let _ = state.update(Message::ToggleSection(RoomListSection::Latest, false));
    let _ = only_sections(&mut state);
    state.on_event(&sections_event(Some(first), &[]));
    assert!(!state.is_section_visible(RoomListSection::People));
    assert!(!state.is_section_visible(RoomListSection::Latest));
}

#[test]
fn older_sections_answer_ignored_after_later_answer() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let first = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };
    let _ = state.update(Message::ToggleSection(RoomListSection::People, true));
    let second = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };

    // The core ran the second change first: its answer comes before the first one's.
    state.on_event(&sections_event(Some(second), &[]));
    state.on_event(&sections_event(Some(first), &[RoomListSection::People]));

    assert!(state.is_section_visible(RoomListSection::People));
}

#[test]
fn sections_push_applied_only_when_idle() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let request = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };
    state.on_event(&sections_event(None, &[RoomListSection::Rooms]));
    assert!(!state.is_section_visible(RoomListSection::People));
    assert!(state.is_section_visible(RoomListSection::Rooms));

    state.on_event(&sections_event(Some(request), &[RoomListSection::People]));
    state.on_event(&sections_event(None, &[RoomListSection::Rooms]));
    assert!(state.is_section_visible(RoomListSection::People));
    assert!(!state.is_section_visible(RoomListSection::Rooms));
}

#[test]
fn section_error_reverts_via_one_refetch() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let request = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };
    state.on_event(&section_error(request));
    assert!(state.sections_error);
    let refetch = match only_sections(&mut state) {
        ExtrasCmd::GetRoomListSections { request } => request,
        other => panic!("expected GetRoomListSections, got {other:?}"),
    };
    state.on_event(&sections_event(Some(refetch), &[]));
    assert!(state.is_section_visible(RoomListSection::People));
    assert!(state.sections_error);
}

#[test]
fn failed_sections_refetch_shows_chips_as_loading() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let request = match only_sections(&mut state) {
        ExtrasCmd::SetRoomListSection { request, .. } => request,
        other => panic!("expected SetRoomListSection, got {other:?}"),
    };
    state.on_event(&section_error(request));
    let refetch = match only_sections(&mut state) {
        ExtrasCmd::GetRoomListSections { request } => request,
        other => panic!("expected GetRoomListSections, got {other:?}"),
    };
    state.on_event(&section_error(refetch));
    assert!(state.sections_error);
    assert!(state.hidden_sections.is_none());
    assert!(state.sections_pending.is_none());
    assert!(state.take_outbox().is_empty());
}

#[test]
fn sections_error_for_other_request_is_ignored() {
    let mut state = loaded();
    state.on_event(&sections_event(None, &[]));
    let _ = state.update(Message::ToggleSection(RoomListSection::People, false));
    let _ = only_sections(&mut state);
    state.on_event(&section_error(RequestId(u64::MAX)));
    assert!(!state.sections_error);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn room_list_sections_page_only_when_feature_on() {
    let mut state = loaded();
    assert!(
        !state
            .settings_pages()
            .contains(&SettingsPage::RoomListSections)
    );
    state.on_event(&features(&[FeatureId::RoomListSections]));
    assert_eq!(
        state.settings_pages(),
        vec![
            SettingsPage::Features,
            SettingsPage::BlurMedia,
            SettingsPage::RoomListSections
        ]
    );
}

#[test]
fn hidden_room_filters_empty_when_off_and_mapped_when_on() {
    let mut state = loaded();
    state.on_event(&sections_event(
        None,
        &[RoomListSection::People, RoomListSection::Latest],
    ));
    assert!(state.hidden_room_filters().is_empty());
    state.on_event(&features(&[FeatureId::RoomListSections]));
    assert_eq!(state.hidden_room_filters(), vec![RoomListFilter::People]);
}

#[test]
fn shows_latest_chip_needs_feature_on_and_latest_not_hidden() {
    let mut state = loaded();
    assert!(!state.shows_latest_chip());
    state.on_event(&features(&[FeatureId::RoomListSections]));
    assert!(state.shows_latest_chip());
    state.on_event(&sections_event(None, &[RoomListSection::Latest]));
    assert!(!state.shows_latest_chip());
    state.on_event(&sections_event(None, &[]));
    assert!(state.shows_latest_chip());
    state.on_event(&features(&[]));
    assert!(!state.shows_latest_chip());
}

/// A user theme that paints the canvas, `enabled` or not.
fn stored_theme(enabled: bool) -> lattice_core::api::extras::StoredTheme {
    lattice_core::api::extras::StoredTheme {
        id: "user-a".to_owned(),
        name: "Mine".to_owned(),
        enabled,
        bundled: false,
        json: lattice_core::api::extras::ThemeText(
            r##"{"id":"user-a","name":"Mine","overrides":[{"token":"cpd-color-bg-canvas-default","value":"#111"}]}"##
                .to_owned(),
        ),
        background: None,
    }
}

/// Regression: the Themes switch applied at once, so the core's answer found the set already
/// changed, the Themes mod was never told, and no theme applied until the next start.
#[test]
fn themes_switched_on_live_apply_their_themes() {
    let light = crate::theme::Tokens::light();
    let mut state = loaded();
    let _ = state.update(Message::Toggle(FeatureId::Themes, true));
    // The mod reads its list at once; the core answers it, and the answer to the switch follows.
    let request = match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetFeature { request, .. }),
            Command::Extras(ExtrasCmd::GetThemes { .. }),
        ] => *request,
        other => panic!("expected SetFeature then GetThemes, got {other:?}"),
    };
    state.on_event(&Event::Extras(ExtrasEvt::Features {
        request: Some(request),
        enabled: vec![FeatureId::Themes],
    }));
    state.on_event(&Event::Extras(ExtrasEvt::Themes {
        request: None,
        themes: vec![stored_theme(true)],
    }));
    assert!(state.themed(light.clone()) != light);
    assert!(state.take_intents().contains(&Intent::ThemeChanged));

    // Switching the feature off drops the applied themes at once.
    let _ = state.update(Message::Toggle(FeatureId::Themes, false));
    assert_eq!(state.themed(light.clone()), light);
    assert!(state.take_intents().contains(&Intent::ThemeChanged));
}

/// A switch whose revert fails leaves the set unknown: the applied themes stop.
#[test]
fn themes_stop_when_the_features_become_unknown() {
    let light = crate::theme::Tokens::light();
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::Themes]));
    state.on_event(&Event::Extras(ExtrasEvt::Themes {
        request: None,
        themes: vec![stored_theme(true)],
    }));
    assert!(state.themed(light.clone()) != light);
    let _ = state.take_outbox();
    let _ = state.update(Message::Toggle(FeatureId::HideRoom, true));
    let (request, _, _) = only_set(&mut state);
    let error = |request| Event::Error {
        area: Area::Extras,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    };
    state.on_event(&error(request));
    let refetch = match state.take_outbox().as_slice() {
        [Command::Extras(ExtrasCmd::GetFeatures { request })] => *request,
        other => panic!("expected one GetFeatures, got {other:?}"),
    };
    state.on_event(&error(refetch));
    assert!(state.features.is_none());
    assert_eq!(state.themed(light.clone()), light);
}
