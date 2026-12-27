use core_api::rooms::Membership;

use super::*;
use crate::model::extensions::Extension;
use crate::screens::extras;
use crate::widgets::menu::{Item, Menu};

/// The labels of the actions of `menu`, in order (separators are skipped).
fn labels(menu: &Menu<Message>) -> Vec<String> {
    menu.items()
        .iter()
        .filter_map(|item| match item {
            Item::Action { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect()
}

/// A joined room with the given ID.
fn room(id: &str) -> RoomSummary {
    RoomSummary {
        id: RoomId::from(id),
        name: id.to_owned(),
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

/// A state holding the rooms `ids`, in that order.
fn with_rooms(ids: &[&str]) -> State {
    let mut state = State::default();
    let rooms = ids.iter().map(|id| room(id)).collect();
    let _task = state.on_diff(ListDiff::Reset(rooms));
    state
}

/// The ID of the selected room, as text.
fn selected(state: &State) -> Option<&str> {
    state.selected.as_ref().map(RoomId::as_str)
}

fn sync_state(status: SyncStatus) -> Event {
    Event::Rooms(RoomsEvt::SyncState(status))
}

#[test]
fn connecting_marks_the_list_syncing_until_the_first_response() {
    let mut state = State::default();
    assert!(!state.syncing);
    state.on_event(&sync_state(SyncStatus::Connecting));
    assert!(state.syncing);
    // Trouble does not end the wait; a response does.
    state.on_event(&sync_state(SyncStatus::Stalled));
    state.on_event(&sync_state(SyncStatus::Error {
        message: "boom".to_owned(),
        retry_in_ms: None,
    }));
    assert!(state.syncing);
    state.on_event(&sync_state(SyncStatus::Running));
    assert!(!state.syncing);
}

#[test]
fn logout_and_idle_end_the_syncing_mark() {
    let mut state = State::default();
    state.on_event(&sync_state(SyncStatus::Connecting));
    state.on_event(&sync_state(SyncStatus::Idle));
    assert!(!state.syncing);
    state.on_event(&sync_state(SyncStatus::Connecting));
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert!(!state.syncing);
}

#[test]
fn init_queues_the_room_list_query() {
    let mut state = State::default();
    state.init();
    let outbox = state.take_outbox();
    assert_eq!(
        outbox,
        [Command::Rooms(RoomsCmd::SetRoomListQuery(
            RoomListQuery::default()
        ))]
    );
    assert!(state.take_outbox().is_empty());
}

#[test]
fn diffs_fill_the_list_in_order() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.on_diff(ListDiff::PushBack(room("!c:x")));
    let ids: Vec<&str> = state.list.items().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["!a:x", "!b:x", "!c:x"]);
}

#[test]
fn select_next_from_nothing_selects_the_first_row() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectNext);
    assert_eq!(selected(&state), Some("!a:x"));
}

#[test]
fn select_previous_from_nothing_selects_the_first_row() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectPrevious);
    assert_eq!(selected(&state), Some("!a:x"));
}

#[test]
fn selection_moves_down_and_stops_at_the_last_row() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectNext);
    assert_eq!(selected(&state), Some("!b:x"));
    let _task = state.update(Message::SelectNext);
    assert_eq!(selected(&state), Some("!b:x"));
}

#[test]
fn selection_moves_up_and_stops_at_the_first_row() {
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectPrevious);
    assert_eq!(selected(&state), Some("!b:x"));
    let _task = state.update(Message::SelectPrevious);
    let _task = state.update(Message::SelectPrevious);
    assert_eq!(selected(&state), Some("!a:x"));
}

#[test]
fn selection_on_an_empty_list_stays_empty() {
    let mut state = State::default();
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectPrevious);
    assert_eq!(selected(&state), None);
}

#[test]
fn selection_follows_its_room_through_a_diff() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectNext);
    let _task = state.update(Message::SelectNext);
    // A room arrives above the selected one: the selection stays on "!b:x".
    let _task = state.on_diff(ListDiff::Insert {
        index: 0,
        value: room("!new:x"),
    });
    assert_eq!(selected(&state), Some("!b:x"));
    assert_eq!(state.selected_index(), Some(2));
}

#[test]
fn selection_of_a_room_that_left_the_list_is_none() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectNext);
    let _task = state.on_diff(ListDiff::Clear);
    assert_eq!(state.selected_index(), None);
    let _task = state.on_diff(ListDiff::Append(vec![room("!c:x")]));
    let _task = state.update(Message::SelectNext);
    assert_eq!(selected(&state), Some("!c:x"));
}

#[test]
fn open_sets_selected() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::Open(RoomId::from("!b:x")));
    assert_eq!(selected(&state), Some("!b:x"));
}

#[test]
fn load_more_queued_once_near_end() {
    assert!(wants_more(3, 3, None));
    assert!(wants_more(1, 21, None));
    assert!(!wants_more(0, 100, None));
    assert!(!wants_more(3, 3, Some(3)));
    assert!(wants_more(3, 3, Some(2)));
    assert!(!wants_more(3, 0, None));

    // A short list: every row is visible, so the first pass asks and the next one does not.
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    state.request_more_if_near_end();
    state.request_more_if_near_end();
    let outbox = state.take_outbox();
    assert_eq!(outbox, [Command::Rooms(RoomsCmd::LoadMoreRooms)]);

    // Once the list has grown, the next request is allowed.
    let _task = state.on_diff(ListDiff::Append(vec![room("!d:x")]));
    state.request_more_if_near_end();
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::LoadMoreRooms)]
    );
}

#[test]
fn init_clears_selection_and_load_more() {
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    let _task = state.update(Message::SelectNext);
    state.request_more_if_near_end();
    let _ = state.take_outbox();
    state.init();
    assert_eq!(selected(&state), None);
    assert_eq!(state.load_more_len, None);
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::SetRoomListQuery(
            RoomListQuery::default()
        ))]
    );
}

#[test]
fn reset_diff_allows_load_more_again() {
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    state.request_more_if_near_end();
    let _ = state.take_outbox();
    state.request_more_if_near_end();
    assert!(state.take_outbox().is_empty());
    let _task = state.on_diff(ListDiff::Reset(vec![
        room("!a:x"),
        room("!b:x"),
        room("!c:x"),
    ]));
    state.request_more_if_near_end();
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::LoadMoreRooms)]
    );
}

#[test]
fn alt_arrows_are_the_list_shortcuts() {
    let alt = Modifiers::ALT;
    assert!(matches!(
        shortcut_message(&Key::Named(Named::ArrowUp), alt),
        Some(Message::SelectPrevious)
    ));
    assert!(matches!(
        shortcut_message(&Key::Named(Named::ArrowDown), alt),
        Some(Message::SelectNext)
    ));
    assert!(shortcut_message(&Key::Named(Named::ArrowDown), Modifiers::empty()).is_none());
    assert!(shortcut_message(&Key::Named(Named::Enter), alt).is_none());
    assert!(
        shortcut_message(
            &Key::Named(Named::ArrowDown),
            Modifiers::ALT | Modifiers::SHIFT
        )
        .is_none()
    );
}

#[test]
fn escape_closes_the_leave_dialog_first() {
    let mut state = with_rooms(&["!a:x"]);
    state.leave = Some((RoomId::from("!a:x"), "A".to_owned()));
    state.filters_expanded = true;
    let _task = state.update(Message::Escape);
    assert!(state.leave.is_none());
    assert!(state.filters_expanded, "one Escape closes one thing");
}

#[test]
fn escape_collapses_the_expanded_filter_row() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::FiltersExpanded(true));
    let _task = state.update(Message::Escape);
    assert!(!state.filters_expanded);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn escape_key_is_the_escape_message() {
    assert!(matches!(
        shortcut_message(&Key::Named(Named::Escape), Modifiers::empty()),
        Some(Message::Escape)
    ));
}

#[test]
fn chip_click_queues_query_with_filter() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
            filter: RoomListFilter::Unread,
            ..RoomListQuery::default()
        }))]
    );
}

#[test]
fn chevron_toggles_the_chip_row_without_a_query() {
    let mut state = with_rooms(&["!a:x"]);
    let _ = state.take_outbox();
    assert!(!state.filters_expanded);
    let _task = state.update(Message::FiltersExpanded(true));
    assert!(state.filters_expanded);
    let _task = state.update(Message::FiltersExpanded(false));
    assert!(!state.filters_expanded);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn selected_chip_click_resets_to_all() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    assert_eq!(state.query.filter, RoomListFilter::All);
    let outbox = state.take_outbox();
    assert_eq!(
        outbox.last(),
        Some(&Command::Rooms(RoomsCmd::SetRoomListQuery(
            RoomListQuery::default()
        )))
    );
}

#[test]
fn show_latest_resets_filter_sort_and_text() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::Filter(RoomListFilter::Mentions));
    let _task = state.update(Message::Sort(RoomSort::Name));
    state.query.text = "lattice".to_owned();
    state.sort_menu_open = true;
    let _ = state.take_outbox();
    let _task = state.update(Message::ShowLatest);
    assert_eq!(state.query, RoomListQuery::default());
    assert!(!state.sort_menu_open);
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::SetRoomListQuery(
            RoomListQuery::default()
        ))]
    );
}

#[test]
fn show_latest_on_the_default_query_queues_nothing() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::ShowLatest);
    assert!(state.take_outbox().is_empty());
    assert_eq!(state.query, RoomListQuery::default());
}

#[test]
fn sort_change_queues_query() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::Sort(RoomSort::Name));
    assert_eq!(
        state.take_outbox(),
        [Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
            sort: RoomSort::Name,
            ..RoomListQuery::default()
        }))]
    );
}

#[test]
fn bell_queues_open_notifications() {
    let mut state = State::default();
    let _task = state.update(Message::OpenNotifications);
    assert_eq!(state.take_intents(), [Intent::OpenNotifications]);
}

#[test]
fn compose_entries_queue_intents() {
    let mut state = State::default();
    let _task = state.update(Message::Compose(Intent::StartChat));
    let _task = state.update(Message::Compose(Intent::NewRoom));
    let _task = state.update(Message::Compose(Intent::ExploreRooms));
    assert_eq!(
        state.take_intents(),
        [Intent::StartChat, Intent::NewRoom, Intent::ExploreRooms]
    );
    assert!(state.take_intents().is_empty());
}

/// A room with one unread thread, as the `UnreadThreads` list carries it.
fn unread_thread(id: &str) -> UnreadThreadRoom {
    UnreadThreadRoom {
        room: RoomId::from(id),
        name: id.to_owned(),
        avatar: None,
        level: core_api::rooms::ThreadLevel::Activity,
        unread_threads: 1,
    }
}

#[test]
fn any_unread_counts_badges_mentions_marks_and_threads() {
    assert!(!any_unread(&[], &[]));
    assert!(!any_unread(&[room("!a:x"), room("!b:x")], &[]));
    let unread = RoomSummary {
        unread_count: 1,
        ..room("!c:x")
    };
    assert!(any_unread(&[room("!a:x"), unread], &[]));
    let mention = RoomSummary {
        highlight_count: 1,
        ..room("!d:x")
    };
    assert!(any_unread(&[mention], &[]));
    let marked = RoomSummary {
        marked_unread: true,
        ..room("!e:x")
    };
    assert!(any_unread(&[marked], &[]));
    assert!(any_unread(&[room("!f:x")], &[unread_thread("!f:x")]));
}

#[test]
fn context_menu_unread_room_offers_mark_as_read() {
    let unread = RoomSummary {
        unread_count: 2,
        ..room("!a:x")
    };
    let read = room("!b:x");
    let unread_labels = labels(&context_menu::items(&unread, false, None).expect("a menu"));
    assert!(
        unread_labels.contains(&"Mark as read".to_owned()),
        "{unread_labels:?}"
    );
    assert!(!unread_labels.contains(&"Mark as unread".to_owned()));
    let read_labels = labels(&context_menu::items(&read, false, None).expect("a menu"));
    assert!(
        read_labels.contains(&"Mark as unread".to_owned()),
        "{read_labels:?}"
    );
    assert!(read_labels.contains(&"Leave".to_owned()));
}

#[test]
fn context_menu_thread_only_unread_offers_mark_as_read() {
    let room = room("!threads:x");
    let labels =
        labels(&context_menu::items_with_threads(&room, true, false, None).expect("a menu"));
    assert!(labels.contains(&"Mark as read".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"Mark as unread".to_owned()), "{labels:?}");
}

#[test]
fn favourite_toggle_queues_set_favourite() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetFavourite(true),
    ));
    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [Command::Rooms(RoomsCmd::SetFavourite { room, value: true, .. })]
            if room.as_str() == "!a:x"
    ));
}

#[test]
fn context_menu_offers_settings() {
    let labels = labels(&context_menu::items(&room("!a:x"), false, None).expect("a menu"));
    let settings = labels
        .iter()
        .position(|label| label == "Settings")
        .expect("a Settings entry");
    // Settings, then Report room, then (after a separator) Leave.
    assert_eq!(labels.last().map(String::as_str), Some("Leave"));
    assert_eq!(
        labels.get(settings + 1).map(String::as_str),
        Some("Report room")
    );
    assert_eq!(labels.get(settings + 2).map(String::as_str), Some("Leave"));
}

#[test]
fn report_action_emits_report_room() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!a:x"),
        Point::new(10.0, 20.0),
    ));
    // Opening the menu queues the read of the notification mode: not what these tests check.
    let _ = state.take_outbox();
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::Report,
    ));
    assert!(
        !state.context_menu.is_open(),
        "choosing an entry closes the menu"
    );
    assert!(state.take_outbox().is_empty());
    assert_eq!(
        state.take_intents(),
        vec![Intent::ReportRoom(RoomId::from("!a:x"))]
    );
}

#[test]
fn settings_action_emits_open_settings() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!a:x"),
        Point::new(10.0, 20.0),
    ));
    // Opening the menu queues the read of the notification mode: not what these tests check.
    let _ = state.take_outbox();
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::Settings,
    ));
    assert!(
        !state.context_menu.is_open(),
        "choosing an entry closes the menu"
    );
    assert!(state.take_outbox().is_empty());
    assert_eq!(
        state.take_intents(),
        vec![Intent::OpenSettings(RoomId::from("!a:x"))]
    );
}

#[test]
fn copy_link_action_emits_copy_link() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!a:x"),
        Point::new(10.0, 20.0),
    ));
    // Opening the menu queues the read of the notification mode: not what these tests check.
    let _ = state.take_outbox();
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::CopyLink,
    ));
    assert!(
        !state.context_menu.is_open(),
        "choosing an entry closes the menu"
    );
    assert!(state.take_outbox().is_empty());
    assert_eq!(
        state.take_intents(),
        vec![Intent::CopyLink(RoomId::from("!a:x"))]
    );
}

#[test]
fn leave_needs_confirmation() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!a:x"),
        Point::new(10.0, 20.0),
    ));
    // Opening the menu queues the read of the notification mode: not what these tests check.
    let _ = state.take_outbox();
    let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
    assert!(state.take_outbox().is_empty());
    let _task = state.update(Message::ConfirmLeave);
    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [Command::Rooms(RoomsCmd::Leave { room, .. })] if room.as_str() == "!a:x"
    ));
}

#[test]
fn cancel_leave_queues_nothing() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
    let _task = state.update(Message::CancelLeave);
    let _task = state.update(Message::ConfirmLeave);
    assert!(state.take_outbox().is_empty());
}

#[test]
fn leave_can_forget_the_room_as_well() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
    let _task = state.update(Message::ToggleLeaveForget(true));
    let _task = state.update(Message::ConfirmLeave);
    let request = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::Leave { request, room })] if room.as_str() == "!a:x" => *request,
        other => panic!("expected one leave, got {} commands", other.len()),
    };
    assert_eq!(
        state.take_intents(),
        vec![Intent::ForgetAfterLeave {
            request,
            room: RoomId::from("!a:x"),
        }]
    );
}

#[test]
fn leave_without_the_box_asks_for_no_forget() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
    let _task = state.update(Message::ConfirmLeave);
    assert_eq!(state.take_outbox().len(), 1);
    assert!(state.take_intents().is_empty());
}

#[test]
fn invite_row_has_no_context_menu() {
    let invite = RoomSummary {
        membership: Membership::Invited,
        ..room("!i:x")
    };
    assert!(context_menu::items(&invite, false, None).is_none());
    let mut state = State::default();
    let _task = state.on_diff(ListDiff::Reset(vec![invite]));
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!i:x"),
        Point::new(1.0, 1.0),
    ));
    assert_eq!(state.context_room, None);
    assert!(!state.context_menu.is_open());
}

#[test]
fn only_joined_rooms_have_a_context_menu() {
    let with_membership = |membership| RoomSummary {
        membership,
        ..room("!m:x")
    };
    assert!(context_menu::items(&with_membership(Membership::Joined), false, None).is_some());
    for membership in [
        Membership::Invited,
        Membership::Knocked,
        Membership::Left,
        Membership::Banned,
    ] {
        let room = with_membership(membership);
        assert!(
            context_menu::items(&room, false, None).is_none(),
            "{membership:?}"
        );
        assert!(!context_menu::offers_menu(&room), "{membership:?}");
    }
}

#[test]
fn leave_dialog_labels_resolve() {
    let dialog = leave_dialog("Team Lattice", false);
    let labels = dialog.button_labels();
    assert!(labels.contains(&"Leave"), "{labels:?}");
    assert!(labels.contains(&"Cancel"), "{labels:?}");
}

#[test]
fn filter_change_resets_selection_and_load_more() {
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    let _task = state.update(Message::SelectNext);
    state.request_more_if_near_end();
    let _ = state.take_outbox();
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    assert_eq!(selected(&state), None);
    assert_eq!(state.load_more_len, None);
    // The load-more mark is gone, so the next pass asks again.
    state.request_more_if_near_end();
    assert_eq!(
        state.take_outbox(),
        [
            Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
                filter: RoomListFilter::Unread,
                ..RoomListQuery::default()
            })),
            Command::Rooms(RoomsCmd::LoadMoreRooms),
        ]
    );
}

#[test]
fn sort_change_resets_selection_and_load_more() {
    let mut state = with_rooms(&["!a:x", "!b:x", "!c:x"]);
    let _task = state.update(Message::SelectNext);
    state.request_more_if_near_end();
    let _ = state.take_outbox();
    let _task = state.update(Message::Sort(RoomSort::Name));
    assert_eq!(selected(&state), None);
    assert_eq!(state.load_more_len, None);
    state.request_more_if_near_end();
    assert_eq!(
        state.take_outbox().last(),
        Some(&Command::Rooms(RoomsCmd::LoadMoreRooms))
    );
}

#[test]
fn choosing_the_current_sort_queues_nothing() {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    let _task = state.update(Message::SelectNext);
    let current = state.query.sort;
    let _task = state.update(Message::Sort(current));
    assert!(state.take_outbox().is_empty());
    assert_eq!(selected(&state), Some("!a:x"));
}

#[test]
fn set_unread_queues_both_values() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetUnread(true),
    ));
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetUnread(false),
    ));
    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [
            Command::Rooms(RoomsCmd::SetUnread { room: first, unread: true, .. }),
            Command::Rooms(RoomsCmd::SetUnread { room: second, unread: false, .. }),
        ] if first.as_str() == "!a:x" && second.as_str() == "!a:x"
    ));
}

#[test]
fn mark_read_is_private_when_receipts_are_private() {
    let mut state = with_rooms(&["!a:x"]);
    state.set_private_receipts(true);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetUnread(false),
    ));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Rooms(RoomsCmd::SetUnread {
            unread: false,
            private: true,
            ..
        })]
    ));
}

#[test]
fn mark_read_is_public_when_the_setting_allows() {
    let mut state = with_rooms(&["!a:x"]);
    state.set_private_receipts(false);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetUnread(false),
    ));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Rooms(RoomsCmd::SetUnread {
            unread: false,
            private: false,
            ..
        })]
    ));
}

#[test]
fn set_low_priority_queues_its_value() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetLowPriority(true),
    ));
    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [Command::Rooms(RoomsCmd::SetLowPriority { room, value: true, .. })]
            if room.as_str() == "!a:x"
    ));
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetLowPriority(false),
    ));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Rooms(RoomsCmd::SetLowPriority {
            value: false,
            ..
        })]
    ));
}

#[test]
fn filter_or_reset_closes_the_context_menu() {
    let mut state = with_rooms(&["!a:x"]);
    let open = |state: &mut State| {
        let _task = state.update(Message::OpenMenu(
            RoomId::from("!a:x"),
            Point::new(5.0, 5.0),
        ));
        assert!(state.context_menu.is_open());
    };
    let closed = |state: &State| {
        assert!(!state.context_menu.is_open());
        assert_eq!(state.context_room, None);
    };

    open(&mut state);
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    closed(&state);

    // A second click on the chip clears the filter; that closes the menu too.
    open(&mut state);
    let _task = state.update(Message::Filter(RoomListFilter::Unread));
    closed(&state);

    open(&mut state);
    let _task = state.update(Message::Sort(RoomSort::Name));
    closed(&state);

    open(&mut state);
    let _task = state.on_diff(ListDiff::Reset(vec![room("!a:x")]));
    closed(&state);

    open(&mut state);
    let _task = state.on_diff(ListDiff::Clear);
    closed(&state);
}

#[test]
fn choosing_an_entry_closes_the_context_menu() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(
        RoomId::from("!a:x"),
        Point::new(5.0, 5.0),
    ));
    let _task = state.update(Message::MenuAction(RoomId::from("!a:x"), RoomAction::Leave));
    assert!(!state.context_menu.is_open());
    assert_eq!(state.context_room, None);
    assert!(state.leave.is_some());
}

/// A room menu extension with one entry, as a host registers it.
struct TestRoomMenu;

impl Extension<RoomTarget> for TestRoomMenu {
    fn key(&self) -> &'static str {
        "test.room_menu"
    }

    fn menu_items(
        &self,
        _ctx: &ExtCtx<'_>,
        _target: &RoomTarget,
    ) -> Vec<crate::model::extensions::MenuItem> {
        vec![Item::Action {
            label: "Extra".to_owned(),
            icon: None,
            on_select: None,
            destructive: false,
        }]
    }
}

/// The labels of `items`, separators as `---`.
fn entry_labels(items: &[MenuItem]) -> Vec<String> {
    items
        .iter()
        .map(|item| match item {
            Item::Action { label, .. } => label.clone(),
            Item::Account { label, .. } => label.clone(),
            Item::Separator => "---".to_owned(),
            Item::Header(label) => label.clone(),
            Item::UserId(label) => label.clone(),
        })
        .collect()
}

#[test]
fn room_list_menu_appends_extension_items_after_separator() {
    let mut ext = Extensions::default();
    ext.room_menu.register(Box::new(TestRoomMenu));
    let extras = extras::State::default();
    let ctx = ExtCtx::new(&extras);
    let target = room("!a:x");
    let own = context_menu::items(&target, false, None)
        .map(context_menu::to_app)
        .unwrap_or_default();
    let mut expected = entry_labels(&own);
    expected.extend(["---".to_owned(), "Extra".to_owned()]);
    assert_eq!(
        entry_labels(&menu_entries(&target, false, false, None, &ext, &ctx)),
        expected
    );
}

#[test]
fn room_list_menu_without_extension_items_has_no_separator() {
    let ext = Extensions::default();
    let extras = extras::State::default();
    let ctx = ExtCtx::new(&extras);
    let target = room("!a:x");
    let own = context_menu::items(&target, false, None)
        .map(context_menu::to_app)
        .unwrap_or_default();
    let entries = menu_entries(&target, false, false, None, &ext, &ctx);
    assert_eq!(entry_labels(&entries), entry_labels(&own));
    assert!(!matches!(entries.last(), Some(Item::Separator)));
}

#[test]
fn developer_tools_entry_is_listed_only_in_developer_mode() {
    let target = room("!a:x");
    let off = labels(&context_menu::items(&target, false, None).expect("a menu"));
    assert!(!off.contains(&"Developer tools".to_owned()), "{off:?}");

    let on = labels(&context_menu::items(&target, true, None).expect("a menu"));
    assert!(on.contains(&"Developer tools".to_owned()), "{on:?}");
    assert_eq!(on.last().map(String::as_str), Some("Leave"));

    let mut state = with_rooms(&["!a:x"]);
    state.set_developer_mode(true);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::DevTools,
    ));
    assert_eq!(
        state.take_intents(),
        [Intent::OpenDevtools(RoomId::from("!a:x"))]
    );
}

/// A state holding the rooms `ids`; the rooms in `unread` have an unread message.
fn with_unread(ids: &[&str], unread: &[&str]) -> State {
    let mut state = State::default();
    let rooms = ids
        .iter()
        .map(|id| {
            let mut summary = room(id);
            summary.unread_count = u64::from(unread.contains(id));
            summary
        })
        .collect();
    let _task = state.on_diff(ListDiff::Reset(rooms));
    state
}

#[test]
fn unread_neighbour_wraps_forward() {
    let mut state = with_unread(&["!a", "!b", "!c", "!d"], &["!a", "!c"]);

    // From the selected room "!c", the search goes on to "!d", then wraps to "!a".
    state.selected = Some(RoomId::from("!c"));
    assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!a")));

    // From "!b" the next unread room is "!c".
    state.selected = Some(RoomId::from("!b"));
    assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!c")));

    // With nothing selected, forward starts at the top.
    state.selected = None;
    assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!a")));
}

#[test]
fn unread_threads_mark_their_room_only() {
    let mut state = State::default();
    state.on_unread_threads(ListDiff::Reset(vec![unread_thread("!qa:lattice.test")]));
    assert!(state.has_unread_threads(&RoomId::from("!qa:lattice.test")));
    assert!(!state.has_unread_threads(&RoomId::from("!other:lattice.test")));
    state.on_unread_threads(ListDiff::Clear);
    assert!(!state.has_unread_threads(&RoomId::from("!qa:lattice.test")));
}

#[test]
fn unread_threads_count_as_any_unread_and_next_unread() {
    let mut state = with_rooms(&["!a", "!b"]);
    assert!(!state.any_unread());
    state.on_unread_threads(ListDiff::Reset(vec![unread_thread("!b")]));
    assert!(state.any_unread(), "a thread-only room is unread");
    state.selected = Some(RoomId::from("!a"));
    assert_eq!(state.unread_neighbour(true), Some(RoomId::from("!b")));
    assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!b")));
}

#[test]
fn unread_neighbour_goes_backward() {
    let mut state = with_unread(&["!a", "!b", "!c", "!d"], &["!a", "!c"]);

    // From "!c" the previous unread room is "!a", skipping "!c" itself.
    state.selected = Some(RoomId::from("!c"));
    assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!a")));

    // From "!a" the search wraps to the bottom and finds "!c".
    state.selected = Some(RoomId::from("!a"));
    assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!c")));

    // With nothing selected, backward starts at the bottom.
    state.selected = None;
    assert_eq!(state.unread_neighbour(false), Some(RoomId::from("!c")));
}

#[test]
fn unread_neighbour_none_without_unread() {
    let mut state = with_unread(&["!a", "!b"], &[]);
    state.selected = Some(RoomId::from("!a"));
    assert_eq!(state.unread_neighbour(true), None);
    assert_eq!(state.unread_neighbour(false), None);

    // The selected room is the only unread one: it is not its own neighbour.
    let mut only = with_unread(&["!a", "!b"], &["!a"]);
    only.selected = Some(RoomId::from("!a"));
    assert_eq!(only.unread_neighbour(true), None);
    assert_eq!(only.unread_neighbour(false), None);

    assert_eq!(State::default().unread_neighbour(true), None);
}

/// A joined space, as the `SpaceTargets` answer lists it.
fn space(id: &str) -> core_api::rooms::SpaceSummary {
    core_api::rooms::SpaceSummary {
        id: RoomId::from(id),
        name: id.to_owned(),
        avatar: None,
        topic: None,
        parents: Vec::new(),
        children_count: 0,
        unread_count: 0,
        highlight_count: 0,
        order: None,
        invited: false,
    }
}

/// The request of the single `SpaceTargets` command in the outbox.
fn targets_request(state: &mut State) -> RequestId {
    match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::SpaceTargets { request, .. })] => *request,
        other => panic!("expected one SpaceTargets, got {other:?}"),
    }
}

/// The only command in the outbox, owned.
fn only_command(state: &mut State) -> Command {
    let mut outbox = state.take_outbox();
    assert_eq!(outbox.len(), 1, "{outbox:?}");
    outbox.remove(0)
}

#[test]
fn context_menu_offers_add_and_move_to_space() {
    let labels = labels(&context_menu::items(&room("!a:x"), false, None).expect("a menu"));
    assert!(labels.contains(&t!("w16-space-menu-add")), "{labels:?}");
    assert!(labels.contains(&t!("w16-space-menu-move")), "{labels:?}");
}

#[test]
fn add_to_space_asks_for_targets_then_adds_the_chosen_space() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::AddToSpace,
    ));
    let request = targets_request(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
        request,
        room: RoomId::from("!a:x"),
        current: None,
        spaces: vec![space("!s:x")],
    }));
    let _task = state.update(Message::PickSpace(0));
    let _task = state.update(Message::ConfirmSpacePicker);
    let Command::Rooms(RoomsCmd::MoveToSpace { room, to, from, .. }) = only_command(&mut state)
    else {
        panic!("expected one MoveToSpace");
    };
    assert_eq!(
        (room, to, from),
        (RoomId::from("!a:x"), RoomId::from("!s:x"), None)
    );
}

#[test]
fn move_to_space_leaves_the_list_space_and_never_offers_it() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::MoveToSpace,
    ));
    let request = targets_request(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
        request,
        room: RoomId::from("!a:x"),
        current: Some(RoomId::from("!cur:x")),
        spaces: vec![space("!cur:x"), space("!other:x")],
    }));
    let _task = state.update(Message::PickSpace(0));
    let _task = state.update(Message::ConfirmSpacePicker);
    let Command::Rooms(RoomsCmd::MoveToSpace { to, from, .. }) = only_command(&mut state) else {
        panic!("expected one MoveToSpace");
    };
    assert_eq!(
        (to, from),
        (RoomId::from("!other:x"), Some(RoomId::from("!cur:x")))
    );
}

#[test]
fn space_picker_failure_keeps_it_open_and_success_closes_it() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::AddToSpace,
    ));
    let request = targets_request(&mut state);
    state.on_event(&Event::Rooms(RoomsEvt::SpaceTargets {
        request,
        room: RoomId::from("!a:x"),
        current: None,
        spaces: vec![space("!s:x")],
    }));
    let _task = state.update(Message::PickSpace(0));
    let _task = state.update(Message::ConfirmSpacePicker);
    let Command::Rooms(RoomsCmd::MoveToSpace { request, .. }) = only_command(&mut state) else {
        panic!("expected one MoveToSpace");
    };
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: core_api::ErrorKind::Forbidden,
    });
    assert!(
        state
            .space_picker
            .as_ref()
            .is_some_and(|picker| picker.pending().is_none())
    );

    let _task = state.update(Message::ConfirmSpacePicker);
    let Command::Rooms(RoomsCmd::MoveToSpace { request, .. }) = only_command(&mut state) else {
        panic!("expected a second MoveToSpace");
    };
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
    assert!(state.space_picker.is_none());
}

/// The labels of the entries that carry a check mark.
fn checked_labels(menu: &Menu<Message>) -> Vec<String> {
    menu.items()
        .iter()
        .filter_map(|item| match item {
            Item::Action {
                label,
                icon: Some(crate::widgets::icon::Icon::Check),
                ..
            } => Some(label.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn context_menu_lists_the_notification_modes_with_the_one_in_effect_checked() {
    let labels = labels(
        &context_menu::items(&room("!a:x"), false, Some(NotifyMode::MentionsOnly)).expect("a menu"),
    );
    for label in [
        "Match default setting",
        "All messages",
        "@mentions & keywords",
        "Off",
    ] {
        assert!(labels.contains(&label.to_owned()), "{labels:?}");
    }
    let menu =
        context_menu::items(&room("!a:x"), false, Some(NotifyMode::MentionsOnly)).expect("a menu");
    assert_eq!(checked_labels(&menu), ["@mentions & keywords"]);
    let unknown = context_menu::items(&room("!a:x"), false, None).expect("a menu");
    assert!(checked_labels(&unknown).is_empty());
}

#[test]
fn opening_the_menu_asks_for_the_room_notification_mode() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(RoomId::from("!a:x"), Point::ORIGIN));
    let outbox = state.take_outbox();
    let request = match outbox.as_slice() {
        [Command::Rooms(RoomsCmd::GetRoomNotificationMode { request, room })]
            if room.as_str() == "!a:x" =>
        {
            *request
        }
        other => panic!("expected a mode request, got {other:?}"),
    };
    state.on_event(&Event::Rooms(RoomsEvt::RoomNotificationMode {
        request,
        mode: NotifyMode::AllMessages,
    }));
    assert_eq!(
        state.menu_notify.as_ref().and_then(|menu| menu.mode),
        Some(NotifyMode::AllMessages)
    );
}

#[test]
fn stale_notification_mode_answer_is_ignored() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenMenu(RoomId::from("!a:x"), Point::ORIGIN));
    state.take_outbox();
    state.on_event(&Event::Rooms(RoomsEvt::RoomNotificationMode {
        request: RequestId::next(),
        mode: NotifyMode::Mute,
    }));
    assert_eq!(state.menu_notify.as_ref().and_then(|menu| menu.mode), None);
}

/// A state with rooms `!a:x` and `!b:x` and the PreloadOnHover mod on.
fn preload_state() -> State {
    let mut state = with_rooms(&["!a:x", "!b:x"]);
    state.set_preload_on_hover(true);
    state
}

/// The dwell clock tick at which the hover resting since `since` comes due.
fn due(since: Instant) -> Instant {
    since + PRELOAD_DWELL
}

#[test]
fn dwell_on_a_row_queues_one_preload() {
    let mut state = preload_state();
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    let since = state.hover.as_ref().expect("a dwell runs").since;
    assert!(state.take_outbox().is_empty(), "preloads before the dwell");

    let _task = state.update(Message::DwellTick(since + Duration::from_millis(100)));
    assert!(state.take_outbox().is_empty(), "preloads before the dwell");

    let _task = state.update(Message::DwellTick(due(since)));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!a:x"),
            aggressiveness: PreloadAggressiveness::Balanced,
        })]
    );
    // Still resting on the row: no second preload goes out.
    let _task = state.update(Message::DwellTick(due(since) + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn light_dwell_waits_longer_before_preloading() {
    let mut state = preload_state();
    state.set_preload_aggressiveness(PreloadAggressiveness::Light);
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    let since = state.hover.as_ref().expect("a dwell runs").since;

    let _task = state.update(Message::DwellTick(since + PRELOAD_DWELL));
    assert!(
        state.take_outbox().is_empty(),
        "the light dwell passed early"
    );

    let _task = state.update(Message::DwellTick(since + PRELOAD_DWELL_LIGHT));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!a:x"),
            aggressiveness: PreloadAggressiveness::Light,
        })]
    );
}

#[test]
fn aggressive_hover_preloads_at_once() {
    let mut state = preload_state();
    state.set_preload_aggressiveness(PreloadAggressiveness::Aggressive);
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    assert!(state.hover.is_none(), "an aggressive hover keeps a dwell");
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!a:x"),
            aggressiveness: PreloadAggressiveness::Aggressive,
        })]
    );
}

#[test]
fn aggressive_selection_move_preloads_the_selected_room() {
    let mut state = preload_state();
    state.set_preload_aggressiveness(PreloadAggressiveness::Aggressive);
    let _task = state.update(Message::SelectNext);
    assert_eq!(selected(&state), Some("!a:x"));
    assert_eq!(
        state.take_outbox(),
        [Command::Timeline(TimelineCmd::Preload {
            room: RoomId::from("!a:x"),
            aggressiveness: PreloadAggressiveness::Aggressive,
        })]
    );
}

#[test]
fn leaving_a_row_before_the_dwell_queues_no_preload() {
    let mut state = preload_state();
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    let since = state.hover.as_ref().expect("a dwell runs").since;
    let _task = state.update(Message::HoverExit(RoomId::from("!a:x")));
    assert!(state.hover.is_none());
    let _task = state.update(Message::DwellTick(due(since) + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn preload_dwell_is_cancelled_when_the_mod_is_off() {
    // Off from the start: no dwell starts.
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    assert!(state.hover.is_none());
    let _task = state.update(Message::DwellTick(Instant::now() + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());

    // Turned off while dwelling: the dwell is cancelled.
    let mut state = preload_state();
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    let since = state.hover.as_ref().expect("a dwell runs").since;
    state.set_preload_on_hover(false);
    let _task = state.update(Message::DwellTick(due(since)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn the_open_room_is_never_preloaded() {
    // The room open in the room pane.
    let mut state = preload_state();
    state.set_open_room(Some(RoomId::from("!a:x")));
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    assert!(state.hover.is_none());
    let _task = state.update(Message::DwellTick(Instant::now() + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());

    // The selected room (about to be opened by a click) as well.
    let mut state = preload_state();
    let _task = state.update(Message::Open(RoomId::from("!a:x")));
    let _task = state.update(Message::HoverEnter(RoomId::from("!a:x")));
    assert!(state.hover.is_none());
    let _task = state.update(Message::DwellTick(Instant::now() + Duration::from_secs(1)));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn notification_entry_queues_set_room_notification_mode() {
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::MenuAction(
        RoomId::from("!a:x"),
        RoomAction::SetNotifications(NotifyMode::Mute),
    ));
    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [Command::Rooms(RoomsCmd::SetRoomNotificationMode { room, mode: NotifyMode::Mute, .. })]
            if room.as_str() == "!a:x"
    ));
}

#[test]
fn a_new_tab_is_asked_from_the_row_and_the_menu() {
    let room = RoomId::from("!a:x");
    let mut state = with_rooms(&["!a:x"]);
    let _task = state.update(Message::OpenInNewTab(room.clone()));
    let _task = state.update(Message::MenuAction(room.clone(), RoomAction::OpenInNewTab));
    let asked = Intent::OpenInNewTab(room);
    assert_eq!(state.take_intents(), [asked.clone(), asked]);
    assert_eq!(selected(&state), None, "nothing opens here");
}

#[test]
fn ctrl_counts_only_while_there_are_tabs() {
    let mut state = with_rooms(&["!a:x"]);
    state.set_tabs(true);
    let _task = state.update(Message::Modifiers(Modifiers::COMMAND));
    assert!(state.new_tab_key);
    state.set_tabs(false);
    assert!(!state.new_tab_key, "a click opens the room as before");
}

#[test]
fn ctrl_does_not_outlive_the_focus_of_the_window() {
    let mut state = with_rooms(&["!a:x"]);
    state.set_tabs(true);
    let _task = state.update(Message::Modifiers(Modifiers::COMMAND));
    let left = modifiers_changed(
        iced::Event::Window(iced::window::Event::Unfocused),
        iced::event::Status::Ignored,
        iced::window::Id::unique(),
    );
    let _task = state.update(left.expect("the keys are let go"));
    assert!(!state.new_tab_key);
}
