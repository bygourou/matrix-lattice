use lattice_core::api::{Area, ErrorKind};

use super::*;

fn alice() -> UserId {
    UserId::from("@alice:lattice.test")
}

fn bob() -> UserId {
    UserId::from("@bob:lattice.test")
}

fn room(id: &str) -> RoomId {
    RoomId::from(id)
}

/// The request of the single command of `out`, which must be a read of the list.
fn get_request(out: &[Command]) -> RequestId {
    match out {
        [Command::Rooms(RoomsCmd::GetIgnoredUsers { request })] => *request,
        other => panic!("expected GetIgnoredUsers, got {other:?}"),
    }
}

/// The request of the single command of `out`, which must be an unignore.
fn unignore_request(out: &[Command]) -> RequestId {
    match out {
        [Command::Rooms(RoomsCmd::UnignoreUser { request, .. })] => *request,
        other => panic!("expected UnignoreUser, got {other:?}"),
    }
}

/// The request of the single command of `out`, which must be a write of the setting.
fn set_request(out: &[Command]) -> RequestId {
    match out {
        [Command::Settings(SettingsCmd::Set { request, .. })] => *request,
        other => panic!("expected one Set, got {other:?}"),
    }
}

/// A tab whose list was read with `alice` and `bob` ignored.
fn listed_state() -> State {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    state.on_event(
        &Event::Rooms(RoomsEvt::IgnoredUsers {
            request,
            users: vec![alice(), bob()],
        }),
        &mut out,
    );
    state
}

/// A tab whose message search was read with the setting `enabled`, and whose index is
/// watched. Returns the tab, the request of the setting read and the request of the size.
fn searching(enabled: bool) -> (State, RequestId, RequestId) {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load_search(&mut out);
    let read = match out.as_slice() {
        [_, Command::Settings(SettingsCmd::Get { request, .. }), _] => *request,
        other => panic!("expected the setting read, got {other:?}"),
    };
    let stats = match out.as_slice() {
        [_, _, Command::Search(SearchCmd::GetIndexStats { request })] => *request,
        other => panic!("expected the size read, got {other:?}"),
    };
    state.on_event(
        &Event::Settings(SettingsEvt::Value {
            request: read,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(enabled)),
        }),
        &mut out,
    );
    (state, read, stats)
}

/// A tab whose invites are `rooms`.
fn inviting(rooms: &[&str]) -> State {
    let mut state = State::default();
    state.set_invites(rooms.iter().map(|id| room(id)).collect());
    state
}

fn rooms_error(request: RequestId) -> Event {
    Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::Network,
    }
}

#[test]
fn security_requests_list_on_load() {
    let mut state = State::default();
    let mut out = Vec::new();

    state.load(&mut out);

    let request = get_request(&out);
    assert!(matches!(state.status, Status::Loading { request: pending } if pending == request));
}

#[test]
fn security_lists_users_when_loaded() {
    let state = listed_state();

    assert!(matches!(&state.status, Status::Loaded(users) if users == &[alice(), bob()]));
}

#[test]
fn security_shows_empty_state_without_users() {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);

    state.on_event(
        &Event::Rooms(RoomsEvt::IgnoredUsers {
            request,
            users: Vec::new(),
        }),
        &mut out,
    );

    assert!(matches!(&state.status, Status::Loaded(users) if users.is_empty()));
}

#[test]
fn unignore_sends_command_unless_in_flight() {
    let mut state = listed_state();
    let mut out = Vec::new();

    state.update(Message::Unignore(alice()), &mut out);

    let request = unignore_request(&out);
    assert_eq!(state.pending.get(&request), Some(&alice()));
    out.clear();

    state.update(Message::Unignore(alice()), &mut out);
    assert!(out.is_empty(), "a second unignore waits for the first");
}

#[test]
fn unignore_removes_row_when_done() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Unignore(alice()), &mut out);
    let request = unignore_request(&out);
    out.clear();

    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }), &mut out);

    assert!(matches!(&state.status, Status::Loaded(users) if users == &[bob()]));
    let reread = get_request(&out);
    assert_eq!(state.reload, Some(reread));
    assert!(state.pending.is_empty());
}

#[test]
fn unignore_marks_row_when_refused() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Unignore(alice()), &mut out);
    let request = unignore_request(&out);
    out.clear();

    state.on_event(&rooms_error(request), &mut out);

    assert!(state.failed.contains(&alice()));
    assert!(matches!(&state.status, Status::Loaded(users) if users.len() == 2));
    assert!(out.is_empty());
}

#[test]
fn load_retries_when_failed() {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    out.clear();

    state.on_event(&rooms_error(request), &mut out);
    assert!(matches!(state.status, Status::Failed));
    assert!(out.is_empty());

    state.update(Message::Retry, &mut out);

    let retry = get_request(&out);
    assert!(matches!(state.status, Status::Loading { request: pending } if pending == retry));
}

#[test]
fn unignore_survives_reload_until_done() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Unignore(alice()), &mut out);
    let unignore = unignore_request(&out);
    out.clear();
    state.load(&mut out);
    let load = get_request(&out);
    out.clear();

    assert!(state.pending.contains_key(&unignore));
    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: unignore }),
        &mut out,
    );

    assert!(state.pending.is_empty());
    let reread = get_request(&out);
    assert_eq!(state.reload, Some(reread));
    assert!(matches!(state.status, Status::Loading { request } if request == load));
}

#[test]
fn load_sends_watch_get_and_stats() {
    let mut state = State::default();
    let mut out = Vec::new();

    state.load_search(&mut out);

    let read = match out.as_slice() {
        [
            Command::Search(SearchCmd::WatchIndex),
            Command::Settings(SettingsCmd::Get {
                request,
                key,
                level: SettingLevel::Device,
            }),
            Command::Search(SearchCmd::GetIndexStats { .. }),
        ] if key == EVENT_INDEXING => *request,
        other => panic!("expected watch, device read and stats, got {other:?}"),
    };
    assert_eq!(state.search.read, Some(read));
    assert_eq!(state.search.enabled, None, "not read yet");
}

#[test]
fn index_idle_shows_stats() {
    let (mut state, _, stats) = searching(true);
    let mut out = Vec::new();

    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Idle)),
        &mut out,
    );
    assert!(out.is_empty(), "no crawl ended: nothing to read again");
    assert_eq!(search_view(true, state.search.index), SearchView::Idle);

    let sized = IndexStats {
        rooms: 3,
        size_bytes: 2048,
    };
    state.on_event(
        &Event::Search(SearchEvt::IndexStats {
            request: stats,
            stats: sized,
        }),
        &mut out,
    );
    assert_eq!(state.search.stats, Some(sized));
}

#[test]
fn idle_status_follows_the_rooms_indexed() {
    // An index with rooms is up to date: it is never "not indexing any room".
    assert_eq!(idle_key(4), "w11-search-index-idle");
    assert_eq!(crate::i18n::tr(idle_key(4)), "Local index up to date");
    assert_eq!(idle_key(0), "w11-security-search-idle");
    assert_eq!(
        crate::i18n::tr(idle_key(0)),
        "Not currently indexing messages for any room."
    );
}

#[test]
fn crawling_shows_progress() {
    let (mut state, _, stats) = searching(true);
    let mut out = Vec::new();
    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Crawling {
            rooms_done: 2,
            rooms_total: 5,
        })),
        &mut out,
    );
    assert_eq!(
        search_view(state.search.shown(), state.search.index),
        SearchView::Crawling { done: 2, total: 5 }
    );

    // The crawl ends: the size is read again, and the answer to the first read is stale.
    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Idle)),
        &mut out,
    );
    let reread = match out.as_slice() {
        [Command::Search(SearchCmd::GetIndexStats { request })] => *request,
        other => panic!("expected the size read again, got {other:?}"),
    };
    assert_ne!(reread, stats);
    assert_eq!(state.search.stats_request, Some(reread));
}

#[test]
fn search_is_off_when_the_switch_is_off() {
    assert_eq!(
        search_view(
            false,
            Some(IndexState::Crawling {
                rooms_done: 1,
                rooms_total: 2,
            })
        ),
        SearchView::Off
    );
    assert_eq!(
        search_view(true, Some(IndexState::Disabled)),
        SearchView::Unknown
    );
}

#[test]
fn index_becoming_idle_reads_stats_again() {
    let (mut state, _, _) = searching(true);
    let mut out = Vec::new();
    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Disabled)),
        &mut out,
    );
    assert!(out.is_empty());

    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Idle)),
        &mut out,
    );
    assert!(
        matches!(
            out.as_slice(),
            [Command::Search(SearchCmd::GetIndexStats { .. })]
        ),
        "{out:?}"
    );
}

#[test]
fn absent_setting_shows_search_on() {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load_search(&mut out);
    let read = match out.as_slice() {
        [_, Command::Settings(SettingsCmd::Get { request, .. }), _] => *request,
        other => panic!("expected the setting read, got {other:?}"),
    };
    state.on_event(
        &Event::Settings(SettingsEvt::Value {
            request: read,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: None,
        }),
        &mut out,
    );
    assert!(state.search.shown());
}

#[test]
fn changes_at_other_levels_are_ignored() {
    let (mut state, _, _) = searching(true);
    let mut out = Vec::new();
    state.on_event(
        &Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Account,
            value: Some(json!(false)),
        }),
        &mut out,
    );
    state.on_event(
        &Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Room(room("!a:lattice.test")),
            value: Some(json!(false)),
        }),
        &mut out,
    );
    assert!(state.search.shown());
}

#[test]
fn successful_toggle_keeps_the_value() {
    let (mut state, _, _) = searching(true);
    let mut out = Vec::new();
    state.update(Message::SetSearch(false), &mut out);
    let write = set_request(&out);
    out.clear();

    // The core may announce the change before it answers the write.
    state.on_event(
        &Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(false)),
        }),
        &mut out,
    );
    state.on_event(
        &Event::Settings(SettingsEvt::Done { request: write }),
        &mut out,
    );

    assert!(state.search.write.is_none());
    assert!(!state.search.shown());
    assert!(!state.search.save_failed);
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn second_bulk_click_while_busy_is_ignored() {
    let mut state = inviting(&["!a:lattice.test", "!b:lattice.test"]);
    let mut out = Vec::new();
    state.update(Message::Bulk(BulkAction::Accept), &mut out);
    assert_eq!(out.len(), 2);

    state.update(Message::Bulk(BulkAction::Decline), &mut out);
    state.update(Message::Bulk(BulkAction::Accept), &mut out);
    assert_eq!(out.len(), 2, "{out:?}");
}

#[test]
fn invites_are_not_replaced_while_busy() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();
    state.update(Message::Bulk(BulkAction::Accept), &mut out);

    state.set_invites(vec![room("!c:lattice.test")]);

    assert_eq!(state.invites, vec![room("!a:lattice.test")]);
}

#[test]
fn unreadable_offers_reset_sends_delete() {
    let (mut state, _, _) = searching(true);
    let mut out = Vec::new();
    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Unreadable)),
        &mut out,
    );
    assert_eq!(
        search_view(true, state.search.index),
        SearchView::Unreadable
    );

    state.update(Message::ResetIndex, &mut out);

    let delete = match out.as_slice() {
        [Command::Search(SearchCmd::DeleteIndex { request })] => *request,
        other => panic!("expected DeleteIndex, got {other:?}"),
    };
    out.clear();
    state.on_event(
        &Event::Search(SearchEvt::IndexDeleted {
            request: delete,
            restart_required: true,
        }),
        &mut out,
    );
    assert!(state.search.restart_required);
    assert!(state.search.reset.is_none());

    // Only an unreadable index can be reset.
    let (mut healthy, _, _) = searching(true);
    healthy.update(Message::ResetIndex, &mut out);
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn toggle_sends_device_setting_and_reverts_on_error() {
    let (mut state, _, _) = searching(false);
    let mut out = Vec::new();

    state.update(Message::SetSearch(true), &mut out);

    let request = set_request(&out);
    match out.as_slice() {
        [
            Command::Settings(SettingsCmd::Set {
                key, level, value, ..
            }),
        ] => {
            assert_eq!(key, EVENT_INDEXING);
            assert_eq!(*level, SettingLevel::Device);
            assert_eq!(*value, json!(true));
        }
        other => panic!("expected Set, got {other:?}"),
    }
    assert!(state.search.shown(), "optimistic");
    out.clear();

    state.on_event(
        &Event::Error {
            area: Area::Settings,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        },
        &mut out,
    );

    assert!(!state.search.shown(), "the stored value again");
    assert!(state.search.save_failed);
    assert!(state.search.write.is_none());
}

#[test]
fn bulk_accept_sends_one_per_room() {
    let mut state = listed_state();
    state.set_invites(vec![room("!a:lattice.test"), room("!b:lattice.test")]);
    let mut out = Vec::new();

    state.update(Message::Bulk(BulkAction::Accept), &mut out);

    assert_eq!(out.len(), 2, "{out:?}");
    let rooms: Vec<&RoomId> = out
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::AcceptInvite { room, .. }) => Some(room),
            _ => None,
        })
        .collect();
    assert_eq!(rooms, [&room("!a:lattice.test"), &room("!b:lattice.test")]);
    assert_eq!(state.bulk_waiting.len(), 2);
}

#[test]
fn bulk_decline_keeps_inviters() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();

    state.update(Message::Bulk(BulkAction::Decline), &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Rooms(RoomsCmd::DeclineInvite {
            ignore_inviter: false,
            ..
        })]
    ));
}

#[test]
fn bulk_done_clears_busy_and_counts_failures() {
    let mut state = inviting(&["!a:lattice.test", "!b:lattice.test"]);
    let mut out = Vec::new();
    state.update(Message::Bulk(BulkAction::Accept), &mut out);
    let requests: Vec<RequestId> = out
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::AcceptInvite { request, .. }) => Some(*request),
            _ => None,
        })
        .collect();
    let [done, refused] = requests.as_slice() else {
        panic!("two accepts expected, got {out:?}");
    };
    let (done, refused) = (*done, *refused);
    out.clear();

    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: done }),
        &mut out,
    );
    state.on_event(&rooms_error(refused), &mut out);

    assert!(state.bulk_waiting.is_empty(), "no longer busy");
    assert_eq!(state.bulk_failed, 1);
    assert_eq!(
        state.invites,
        [room("!b:lattice.test")],
        "the refused one stays"
    );
    assert!(out.is_empty());
}

#[test]
fn bulk_hidden_without_invites() {
    let state = State::default();
    assert!(!state.bulk_shown());

    let state = inviting(&["!a:lattice.test"]);
    assert!(state.bulk_shown());
}

/// A tab whose index is unreadable.
fn unreadable() -> State {
    let (mut state, _, _) = searching(true);
    state.on_event(
        &Event::Search(SearchEvt::IndexStatus(IndexState::Unreadable)),
        &mut Vec::new(),
    );
    state
}

#[test]
fn reset_waits_for_confirmation() {
    let mut state = unreadable();
    let mut out = Vec::new();

    state.update(Message::AskResetIndex, &mut out);
    assert!(state.search.reset_confirming);
    assert!(out.is_empty(), "{out:?}");

    state.update(Message::CancelResetIndex, &mut out);
    assert!(!state.search.reset_confirming);
    assert!(out.is_empty(), "{out:?}");

    state.update(Message::AskResetIndex, &mut out);
    state.update(Message::ResetIndex, &mut out);
    assert!(!state.search.reset_confirming);
    assert!(matches!(
        out.as_slice(),
        [Command::Search(SearchCmd::DeleteIndex { .. })]
    ));
}

#[test]
fn reset_is_not_offered_for_a_healthy_index() {
    let (mut state, _, _) = searching(true);
    let mut out = Vec::new();

    state.update(Message::AskResetIndex, &mut out);

    assert!(!state.search.reset_confirming);
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn decline_waits_for_confirmation() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();

    state.update(Message::AskDecline, &mut out);
    assert!(state.decline_confirming);
    assert!(out.is_empty(), "{out:?}");

    state.update(Message::CancelDecline, &mut out);
    assert!(!state.decline_confirming);
    assert!(out.is_empty(), "{out:?}");

    state.update(Message::AskDecline, &mut out);
    state.update(Message::Bulk(BulkAction::Decline), &mut out);
    assert!(!state.decline_confirming);
    assert!(matches!(
        out.as_slice(),
        [Command::Rooms(RoomsCmd::DeclineInvite {
            ignore_inviter: false,
            ..
        })]
    ));
}

#[test]
fn accept_is_one_click() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();

    state.update(Message::Bulk(BulkAction::Accept), &mut out);

    assert!(!state.decline_confirming);
    assert!(matches!(
        out.as_slice(),
        [Command::Rooms(RoomsCmd::AcceptInvite { .. })]
    ));
}

#[test]
fn accepting_closes_the_decline_confirmation() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();
    state.update(Message::AskDecline, &mut out);

    state.update(Message::Bulk(BulkAction::Accept), &mut out);

    assert!(!state.decline_confirming);
}

#[test]
fn decline_is_not_asked_while_busy_or_without_invites() {
    let mut state = inviting(&["!a:lattice.test"]);
    let mut out = Vec::new();
    state.update(Message::Bulk(BulkAction::Accept), &mut out);
    state.update(Message::AskDecline, &mut out);
    assert!(!state.decline_confirming);

    let mut empty = inviting(&[]);
    empty.update(Message::AskDecline, &mut out);
    assert!(!empty.decline_confirming);
    assert_eq!(out.len(), 1, "{out:?}");
}

#[test]
fn foreign_answers_ignored() {
    let (mut state, read, stats) = searching(false);
    let mut out = Vec::new();
    state.set_invites(vec![room("!a:lattice.test")]);
    let stranger = RequestId::next();

    // Answers to other requests change nothing in the message search.
    state.on_event(
        &Event::Settings(SettingsEvt::Value {
            request: stranger,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }),
        &mut out,
    );
    state.on_event(
        &Event::Search(SearchEvt::IndexStats {
            request: stranger,
            stats: IndexStats {
                rooms: 1,
                size_bytes: 1,
            },
        }),
        &mut out,
    );
    state.on_event(
        &Event::Search(SearchEvt::IndexDeleted {
            request: stranger,
            restart_required: true,
        }),
        &mut out,
    );
    state.on_event(
        &Event::Settings(SettingsEvt::Done { request: stranger }),
        &mut out,
    );
    state.on_event(&rooms_error(stranger), &mut out);
    assert!(!state.search.shown());
    assert!(state.search.stats.is_none());
    assert!(!state.search.restart_required);
    assert!(state.search.write.is_none());

    // An answer to another request does not change the bulk answers either.
    state.on_event(
        &Event::Rooms(RoomsEvt::ActionDone { request: stranger }),
        &mut out,
    );
    assert!(out.is_empty());
    assert_eq!(state.invites, [room("!a:lattice.test")]);
    assert_eq!(state.bulk_failed, 0);

    // The helper already took the answer to the read: a repeat of it is foreign now.
    state.on_event(
        &Event::Settings(SettingsEvt::Value {
            request: read,
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }),
        &mut out,
    );
    assert!(!state.search.shown());

    // The tab's own answers still land: a change of the setting, and the size.
    state.on_event(
        &Event::Settings(SettingsEvt::Changed {
            key: EVENT_INDEXING.to_owned(),
            level: SettingLevel::Device,
            value: Some(json!(true)),
        }),
        &mut out,
    );
    state.on_event(
        &Event::Search(SearchEvt::IndexStats {
            request: stats,
            stats: IndexStats {
                rooms: 1,
                size_bytes: 1,
            },
        }),
        &mut out,
    );
    assert!(state.search.shown());
    assert!(state.search.stats.is_some());
}
