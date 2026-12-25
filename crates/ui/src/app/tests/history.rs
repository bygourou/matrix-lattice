use super::accounts::two_accounts;
use super::*;
use crate::app::history::{NavEntry, NavStep};

const A: &str = "!a:lattice.test";
const B: &str = "!b:lattice.test";
const C: &str = "!c:lattice.test";

fn shell_with_rooms(rooms: &[(&str, Membership)]) -> App {
    let mut app = App::with_host(None, Host::default());
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(
        rooms
            .iter()
            .map(|(id, membership)| room_summary(id, *membership))
            .collect(),
    ));
    app
}

fn click(app: &mut App, room: &str) {
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from(room),
    )));
}

fn current(app: &App) -> Option<&str> {
    app.room.current().map(RoomId::as_str)
}

fn entries(app: &App) -> Vec<NavEntry> {
    app.histories
        .get(&app.shown_key())
        .map(|history| history.entries().to_vec())
        .unwrap_or_default()
}

fn joined3() -> App {
    shell_with_rooms(&[
        (A, Membership::Joined),
        (B, Membership::Joined),
        (C, Membership::Joined),
    ])
}

#[test]
fn back_and_forward_walk_the_rooms_opened_from_the_list() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    click(&mut app, C);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(B));
    // The room list follows: its selection is the open room (the row shown as read).
    assert_eq!(app.room_list.selected().map(RoomId::as_str), Some(B));
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
    let _ = app.update(Message::History(NavStep::Forward));
    assert_eq!(current(&app), Some(B));
    // The steps add no entry.
    assert_eq!(entries(&app).len(), 3);
}

#[test]
fn a_new_open_after_back_drops_the_forward_part() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    let _ = app.update(Message::History(NavStep::Back));
    let _ = app.open_room(&RoomId::from(C));
    let _ = app.flush();
    assert_eq!(current(&app), Some(C));
    let rooms: Vec<_> = entries(&app).into_iter().map(|e| e.room).collect();
    assert_eq!(rooms, vec![RoomId::from(A), RoomId::from(C)]);
    let _ = app.update(Message::History(NavStep::Forward));
    assert_eq!(current(&app), Some(C));
}

#[test]
fn a_waiting_open_is_recorded_once_when_the_room_arrives() {
    let mut app = shell_with_rooms(&[(A, Membership::Joined)]);
    click(&mut app, A);
    let _ = app.open_room(&RoomId::from(B));
    assert_eq!(app.pending_open.as_ref().map(RoomId::as_str), Some(B));
    assert_eq!(entries(&app).len(), 1);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
    ])));
    assert_eq!(current(&app), Some(B));
    assert!(app.pending_open.is_none());
    let rooms: Vec<_> = entries(&app).into_iter().map(|e| e.room).collect();
    assert_eq!(rooms, vec![RoomId::from(A), RoomId::from(B)]);
}

#[test]
fn a_step_back_to_a_room_hidden_by_the_filter_waits_like_any_open() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    // A leaves the visible list (another scope): the step asks its summary.
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        B,
        Membership::Joined,
    )])));
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(app.pending_open.as_ref().map(RoomId::as_str), Some(A));
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
    ])));
    assert_eq!(current(&app), Some(A));
    // Its arrival is the step itself, not a new entry.
    assert_eq!(entries(&app).len(), 2);
}

#[test]
fn left_rooms_are_skipped() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    click(&mut app, C);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Left),
        room_summary(C, Membership::Joined),
    ])));
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
}

#[test]
fn an_event_open_is_recorded_with_its_event_and_restored_on_back() {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle], Host::default());
    app.screen = Screen::Shell;
    let _ = app.room_list.on_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
        room_summary(C, Membership::Joined),
    ]));
    click(&mut app, A);
    let _ = app.open_event(RoomId::from(B), EventId::from("$hit:lattice.test"));
    let _ = app.flush();
    assert_eq!(current(&app), Some(B));
    click(&mut app, C);
    assert_eq!(
        entries(&app)[1],
        NavEntry {
            room: RoomId::from(B),
            event: Some(EventId::from("$hit:lattice.test")),
        }
    );
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(B));
    let focused = sent(&mut endpoint)
        .into_iter()
        .any(|command| matches!(command, Command::Timeline(TimelineCmd::Focus { .. })));
    assert!(focused, "the step back focuses the timeline on the event");
}

#[test]
fn a_step_is_ignored_while_a_dialog_is_open() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    app.overlay = Some(Overlay::Feedback);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(B));
}

#[test]
fn each_account_keeps_its_own_history() {
    let (mut app, _endpoint_a, _endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
    ])));
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_summary(C, Membership::Joined)]),
    ));
    app.screen = Screen::Shell;
    click(&mut app, A);
    click(&mut app, B);
    let _ = app.update(Message::SwitchAccount(key_b));
    assert_eq!(app.accounts.active, Some(key_b));
    assert_eq!(app.histories[&key_a].entries().len(), 2);
    assert!(
        app.histories
            .get(&key_b)
            .is_none_or(|h| h.entries().is_empty())
    );
    // Nothing of account A to step back to.
    let _ = app.update(Message::History(NavStep::Back));
    assert_ne!(current(&app), Some(A));
}

#[test]
fn history_keys_and_mouse_buttons_map_to_steps() {
    let back = if cfg!(target_os = "macos") {
        (Key::Character("[".into()), keyboard::Modifiers::COMMAND)
    } else {
        (Key::Named(Named::ArrowLeft), keyboard::Modifiers::ALT)
    };
    let event = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: back.0.clone(),
        modified_key: back.0,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: back.1,
        text: None,
        repeat: false,
    });
    assert!(matches!(
        keymap_shortcut(event, iced::event::Status::Captured),
        Some(Message::History(NavStep::Back))
    ));
    let button = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
        iced::mouse::Button::Forward,
    ));
    assert!(matches!(
        history_button(&button),
        Some(Message::History(NavStep::Forward))
    ));
}

#[test]
fn a_step_to_an_event_of_a_hidden_room_opens_the_room_through_the_waiting_path() {
    let mut app = joined3();
    click(&mut app, A);
    let _ = app.open_event(RoomId::from(B), EventId::from("$hit:lattice.test"));
    let _ = app.flush();
    click(&mut app, C);
    // B leaves the visible list (another space).
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(C, Membership::Joined),
    ])));
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(app.pending_open.as_ref().map(RoomId::as_str), Some(B));
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
        room_summary(C, Membership::Joined),
    ])));
    assert_eq!(current(&app), Some(B));
    assert_eq!(entries(&app).len(), 3);
}

#[test]
fn an_event_open_that_opens_nothing_leaves_no_mark() {
    let mut app = shell_with_rooms(&[(A, Membership::Joined)]);
    click(&mut app, A);
    let _ = app.open_event(RoomId::from(B), EventId::from("$hit:lattice.test"));
    assert!(app.nav_event.is_none() && app.nav_replay.is_none());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
    ])));
    click(&mut app, B);
    assert_eq!(
        entries(&app)[1],
        NavEntry {
            room: RoomId::from(B),
            event: None,
        }
    );
}

#[test]
fn a_click_drops_the_mark_of_a_waiting_step() {
    let mut app = joined3();
    click(&mut app, A);
    click(&mut app, B);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(B, Membership::Joined),
        room_summary(C, Membership::Joined),
    ])));
    // The step waits for A; the user clicks C instead, then A comes back and is clicked.
    let _ = app.update(Message::History(NavStep::Back));
    click(&mut app, C);
    assert!(app.nav_replay.is_none());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![
        room_summary(A, Membership::Joined),
        room_summary(B, Membership::Joined),
        room_summary(C, Membership::Joined),
    ])));
    click(&mut app, A);
    let rooms: Vec<_> = entries(&app).into_iter().map(|e| e.room).collect();
    assert_eq!(rooms.last(), Some(&RoomId::from(A)));
}
