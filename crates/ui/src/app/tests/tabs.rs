//! The room tabs (17.13): which tab a room goes to, what a tab keeps, and what is stored.

use core_api::extras::{RoomTabsCmd, RoomTabsEvt, SavedTabs, TABS_MAX, TabRoom};

use super::accounts::two_accounts;
use super::*;
use crate::app::history::NavStep;
use crate::app::subscriptions;
use crate::screens::tab_strip::Message as TabMessage;

const A: &str = "!a:lattice.test";
const B: &str = "!b:lattice.test";
const C: &str = "!c:lattice.test";

fn features(enabled: Vec<FeatureId>) -> Message {
    core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled,
    }))
}

fn reset(rooms: &[&str]) -> ListDiff<RoomSummary> {
    ListDiff::Reset(
        rooms
            .iter()
            .map(|room| room_summary(room, Membership::Joined))
            .collect(),
    )
}

/// The app with the rooms listed and the feature on. Without a core nothing is stored.
fn app(rooms: &[&str]) -> App {
    let mut app = App::with_host(None, Host::default());
    app.screen = Screen::Shell;
    let _ = app.update(room_list_diff(reset(rooms)));
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    app
}

/// The same on a core whose stored tabs are not read yet.
fn connected(rooms: &[&str]) -> (App, core_api::CoreEndpoint) {
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle], Host::default());
    app.screen = Screen::Shell;
    let _ = app.update(room_list_diff(reset(rooms)));
    let _ = sent(&mut endpoint);
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    (app, endpoint)
}

fn tab_commands(endpoint: &mut core_api::CoreEndpoint) -> Vec<RoomTabsCmd> {
    sent(endpoint)
        .into_iter()
        .filter_map(|command| match command {
            Command::Extras(ExtrasCmd::Mod(core_api::extras::ModCmd::RoomTabs(command))) => {
                Some(command)
            }
            _ => None,
        })
        .collect()
}

fn saved(rooms: &[&str], active: Option<&str>) -> SavedTabs {
    SavedTabs {
        rooms: rooms.iter().map(|room| RoomId::from(*room)).collect(),
        active: active.map(RoomId::from),
    }
}

/// Answers the read of the stored tabs.
fn answer_read(app: &mut App, endpoint: &mut core_api::CoreEndpoint, tabs: SavedTabs) {
    let request = tab_commands(endpoint)
        .into_iter()
        .find_map(|command| match command {
            RoomTabsCmd::Get { request } => Some(request),
            RoomTabsCmd::Save { .. } => None,
        })
        .expect("the stored tabs are asked");
    let answer = RoomTabsEvt::Tabs {
        request: Some(request),
        tabs,
    };
    let _ = app.update(core_event(answer.into()));
}

/// The rooms the core shows on the tabs. Those in `gone` were left.
fn pushed(rooms: &[&str], gone: &[&str]) -> Message {
    let rooms = rooms.iter().map(|room| TabRoom {
        room: RoomId::from(*room),
        name: "Pushed".into(),
        avatar: None,
        unread_count: 0,
        highlight_count: 0,
        marked_unread: false,
        gone: gone.contains(room),
    });
    let rooms = rooms.collect();
    core_event(RoomTabsEvt::Rooms { rooms }.into())
}

fn click(app: &mut App, room: &str) {
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from(room),
    )));
}

fn new_tab(app: &mut App, room: &str) {
    let _ = app.update(Message::RoomList(
        screens::room_list::Message::OpenInNewTab(RoomId::from(room)),
    ));
}

fn tab(app: &mut App, message: TabMessage) {
    let _ = app.update(Message::Tabs(message));
}

fn show(app: &mut App, room: &str) {
    tab(app, TabMessage::Show(RoomId::from(room)));
}

fn current(app: &App) -> Option<&str> {
    app.room.current().map(RoomId::as_str)
}

/// The rooms of the tabs, and the one shown.
fn strip(app: &App) -> SavedTabs {
    app.tabs
        .get(&app.shown_key())
        .map(|tabs| tabs.to_save())
        .unwrap_or_default()
}

#[test]
fn nothing_changes_while_the_feature_is_off() {
    let mut app = App::with_host(None, Host::default());
    app.screen = Screen::Shell;
    let _ = app.update(room_list_diff(reset(&[A, B])));
    let _ = app.update(features(Vec::new()));
    click(&mut app, A);
    new_tab(&mut app, B);
    assert_eq!(current(&app), Some(B), "it opens as a click does");
    tab(&mut app, TabMessage::CloseShown);
    assert_eq!(current(&app), Some(B));
    assert!(app.tabs.is_empty());
    assert!(app.tab_strip().is_none());
    assert!(!app.room.glancing());
}

#[test]
fn a_click_replaces_the_tab_and_a_middle_click_adds_one_behind() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    click(&mut app, B);
    assert_eq!(strip(&app), saved(&[B], Some(B)));
    new_tab(&mut app, C);
    assert_eq!(strip(&app), saved(&[B, C], Some(B)));
    assert_eq!(current(&app), Some(B), "the new tab is behind");
    assert!(app.tab_strip().is_some());
}

#[test]
fn a_room_is_in_one_tab_only() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    click(&mut app, B);
    assert_eq!(
        strip(&app),
        saved(&[A, B], Some(B)),
        "a click shows its tab"
    );
    new_tab(&mut app, A);
    assert_eq!(
        strip(&app),
        saved(&[A, B], Some(A)),
        "and so does a new tab"
    );
    assert_eq!(current(&app), Some(A));
}

#[test]
fn the_tabs_are_bounded() {
    let ids: Vec<String> = (0..TABS_MAX + 2).map(|i| format!("!{i}:h")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut app = app(&ids);
    click(&mut app, ids[0]);
    for id in &ids[1..] {
        new_tab(&mut app, id);
    }
    assert_eq!(strip(&app).rooms.len(), TABS_MAX);
    // A click still opens a room that has no tab.
    click(&mut app, ids[TABS_MAX + 1]);
    assert_eq!(current(&app), Some(ids[TABS_MAX + 1]));
    assert_eq!(strip(&app).rooms.len(), TABS_MAX);
}

#[test]
fn the_shortcuts_walk_the_tabs() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    new_tab(&mut app, C);
    let steps = [
        (TabMessage::Step(true), B),
        (TabMessage::Step(true), C),
        (TabMessage::Step(true), A),
        (TabMessage::Step(false), C),
        (TabMessage::Nth(2), B),
        (TabMessage::Nth(9), C),
        (TabMessage::Nth(7), C),
        (TabMessage::Nth(1), A),
    ];
    for (message, room) in steps {
        tab(&mut app, message.clone());
        assert_eq!(current(&app), Some(room), "{message:?}");
    }
    app.overlay = Some(Overlay::Feedback);
    tab(&mut app, TabMessage::Step(true));
    assert_eq!(current(&app), Some(A), "a dialog is open");
}

#[test]
fn closing_a_tab_shows_its_neighbour_and_the_last_one_the_home() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    new_tab(&mut app, C);
    show(&mut app, B);
    tab(&mut app, TabMessage::CloseShown);
    assert_eq!(strip(&app), saved(&[A, C], Some(C)));
    assert_eq!(current(&app), Some(C));
    tab(&mut app, TabMessage::CloseShown);
    assert_eq!(current(&app), Some(A), "nothing at its right");
    new_tab(&mut app, B);
    tab(&mut app, TabMessage::Close(RoomId::from(B)));
    assert_eq!(strip(&app), saved(&[A], Some(A)), "one behind");
    tab(&mut app, TabMessage::CloseShown);
    assert_eq!(current(&app), None);
    assert_eq!(app.room_list.selected(), None);
    assert_eq!(strip(&app), SavedTabs::default());
    // It does not come back by itself.
    let _ = app.update(room_list_diff(reset(&[A, B, C])));
    assert_eq!(current(&app), None);
}

#[test]
fn a_tab_hidden_from_the_room_list_opens_with_its_summary() {
    let (mut app, mut endpoint) = connected(&[A, B]);
    answer_read(&mut app, &mut endpoint, SavedTabs::default());
    click(&mut app, A);
    new_tab(&mut app, B);
    // Another space is shown: only A is listed.
    let _ = app.update(room_list_diff(reset(&[A])));
    let _ = sent(&mut endpoint);
    show(&mut app, B);
    let asked = sent(&mut endpoint)
        .into_iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetRoomSummary { request, room }) => Some((request, room)),
            _ => None,
        });
    let (request, room) = asked.expect("the summary is asked");
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::RoomSummary {
        request,
        room,
        summary: Some(room_summary(B, Membership::Joined)),
    })));
    assert_eq!(current(&app), Some(B));
    assert_eq!(strip(&app), saved(&[A, B], Some(B)));
}

#[test]
fn the_stored_tabs_come_back_and_changes_are_stored() {
    let (mut app, mut endpoint) = connected(&[A, B, C]);
    assert_eq!(current(&app), None);
    answer_read(&mut app, &mut endpoint, saved(&[A, B], Some(B)));
    assert_eq!(current(&app), Some(B));
    assert!(app.room.glancing(), "it was not looked at yet");
    assert!(tab_commands(&mut endpoint).is_empty(), "nothing changed");
    new_tab(&mut app, C);
    let stored = tab_commands(&mut endpoint);
    assert!(
        matches!(stored.as_slice(), [RoomTabsCmd::Save { tabs, .. }]
            if *tabs == saved(&[A, B, C], Some(B))),
        "{stored:?}"
    );
}

#[test]
fn a_room_opened_before_the_tabs_are_read_stays() {
    let (mut app, mut endpoint) = connected(&[A, B, C]);
    click(&mut app, C);
    answer_read(&mut app, &mut endpoint, saved(&[A, B], Some(B)));
    assert_eq!(current(&app), Some(C));
    assert_eq!(strip(&app), saved(&[A, B, C], Some(C)));
}

#[test]
fn going_past_a_tab_does_not_read_its_room() {
    let (mut app, mut endpoint) = connected(&[A, B]);
    answer_read(&mut app, &mut endpoint, SavedTabs::default());
    click(&mut app, A);
    new_tab(&mut app, B);
    show(&mut app, B);
    let _ = app.update(Message::TimelineDiff(
        RoomId::from(B),
        ListDiff::Reset(vec![message_item("$one")]),
    ));
    assert!(!marks_read(&sent(&mut endpoint), B));
    // The number of the first glance.
    let _ = app.update(Message::Room(screens::room::Message::Looked(1)));
    assert!(marks_read(&sent(&mut endpoint), B), "it was looked at");
}

#[test]
fn an_edit_in_progress_comes_back() {
    let mut app = app(&[A, B]);
    click(&mut app, A);
    new_tab(&mut app, B);
    let mut item = message_item("$mine");
    let core_api::timeline::TimelineItemKind::Event(event) = &mut item.kind else {
        panic!("a message");
    };
    event.is_own = true;
    event.can_edit = true;
    let event = event.clone();
    let _ = app.composer.edit(&event);
    assert_eq!(app.composer.text(), "Hello");
    show(&mut app, B);
    assert_eq!(app.composer.text(), "");
    show(&mut app, A);
    assert_eq!(app.composer.text(), "Hello");
    assert!(app.composer.is_editing(), "still an edit");
}

#[test]
fn the_open_thread_comes_back() {
    let mut app = app(&[A, B]);
    click(&mut app, A);
    new_tab(&mut app, B);
    let root = EventId::from("$root");
    let _ = app.open_thread(root.clone());
    let _ = app.flush();
    show(&mut app, B);
    assert_eq!(app.thread.key(), None);
    show(&mut app, A);
    assert_eq!(app.thread.key(), Some((&RoomId::from(A), &root)));
    assert_eq!(app.thread_composer.thread(), Some(&root));
}

#[test]
fn each_tab_has_its_own_history() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    click(&mut app, B);
    new_tab(&mut app, C);
    show(&mut app, C);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(C), "nothing was visited in this tab");
    show(&mut app, B);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
    assert_eq!(strip(&app), saved(&[A, C], Some(A)), "in the same tab");
    // The way forward is still there after a look at the other tab.
    show(&mut app, C);
    show(&mut app, A);
    let _ = app.update(Message::History(NavStep::Forward));
    assert_eq!(current(&app), Some(B));
}

#[test]
fn a_step_skips_a_room_open_in_another_tab() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    click(&mut app, B);
    click(&mut app, C);
    new_tab(&mut app, B);
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
    assert_eq!(strip(&app), saved(&[A, B], Some(A)));
}

#[test]
fn the_tab_of_a_room_left_goes() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    new_tab(&mut app, C);
    let _ = app.update(pushed(&[A, B, C], &[A, B]));
    assert_eq!(
        strip(&app),
        saved(&[A, C], Some(A)),
        "the one shown says what happened"
    );
    show(&mut app, C);
    assert_eq!(strip(&app), saved(&[C], Some(C)));
}

#[test]
fn leaving_the_room_shown_shows_the_next_tab() {
    let mut app = app(&[A, B]);
    click(&mut app, A);
    new_tab(&mut app, B);
    let request = RequestId::next();
    app.leave_sends.push((request, RoomId::from(A)));
    let _ = app.update(room_list_diff(reset(&[B])));
    let _ = app.update(core_event(Event::Rooms(RoomsEvt::ActionDone { request })));
    assert_eq!(current(&app), Some(B));
    assert_eq!(strip(&app), saved(&[B], Some(B)));
}

#[test]
fn turning_the_feature_off_keeps_the_room_and_its_history() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    click(&mut app, B);
    new_tab(&mut app, C);
    let _ = app.update(features(Vec::new()));
    assert_eq!(current(&app), Some(B));
    assert!(app.tabs.is_empty());
    let _ = app.update(Message::History(NavStep::Back));
    assert_eq!(current(&app), Some(A));
    // On again: the room shown gets the first tab, and keeps its history.
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    assert_eq!(strip(&app), saved(&[A], Some(A)));
    let _ = app.update(Message::History(NavStep::Forward));
    assert_eq!(current(&app), Some(B));
}

#[test]
fn each_account_keeps_its_tabs_and_a_logout_forgets_them() {
    let (mut app, mut endpoint_a, mut endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(reset(&[A, B])));
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    answer_read(&mut app, &mut endpoint_a, SavedTabs::default());
    click(&mut app, A);
    new_tab(&mut app, B);
    let _ = app.update(Message::SwitchAccount(key_b));
    assert_eq!(app.accounts.active, Some(key_b));
    let request = super::dialogs::restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: super::accounts::bob(),
        }),
    ));
    assert_eq!(app.screen, Screen::Shell);
    assert!(
        app.tab_strip().is_none(),
        "nothing says that the other account has the feature on"
    );
    assert_eq!(app.tabs[&key_a].to_save(), saved(&[A, B], Some(A)));

    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::LoggedOut { request: None }),
    ));
    assert!(!app.tabs.contains_key(&key_a));
}

fn press(key: Key, code: keyboard::key::Code, modifiers: keyboard::Modifiers) -> iced::Event {
    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

fn shortcut(event: iced::Event) -> Option<TabMessage> {
    // Captured: the composer has the focus most of the time.
    let status = iced::event::Status::Captured;
    match crate::app::tabs::tab_shortcut(event, status, window::Id::unique()) {
        Some(Message::Tabs(message)) => Some(message),
        _ => None,
    }
}

#[test]
fn the_keys_map_to_the_tabs() {
    use keyboard::key::Code;
    let ctrl = keyboard::Modifiers::COMMAND;
    let close = press(Key::Character("w".into()), Code::KeyW, ctrl);
    assert_eq!(shortcut(close.clone()), Some(TabMessage::CloseShown));
    let third = press(Key::Character("3".into()), Code::Digit3, ctrl);
    assert_eq!(shortcut(third), Some(TabMessage::Nth(3)));
    let plain = press(
        Key::Character("3".into()),
        Code::Digit3,
        keyboard::Modifiers::empty(),
    );
    assert_eq!(shortcut(plain), None);
    if !cfg!(target_os = "macos") {
        let next = press(Key::Named(Named::Tab), Code::Tab, ctrl);
        assert_eq!(shortcut(next.clone()), Some(TabMessage::Step(true)));
        let moved =
            subscriptions::focus_shortcut(next, iced::event::Status::Ignored, window::Id::unique());
        assert!(moved.is_none(), "the focus does not move");
        let shift = ctrl | keyboard::Modifiers::SHIFT;
        let previous = press(Key::Named(Named::Tab), Code::Tab, shift);
        assert_eq!(shortcut(previous), Some(TabMessage::Step(false)));
    }
    // Held down, it closes one tab.
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modified_key,
        physical_key,
        location,
        modifiers,
        text,
        ..
    }) = close
    else {
        panic!("a key press");
    };
    let held = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modified_key,
        physical_key,
        location,
        modifiers,
        text,
        repeat: true,
    });
    assert_eq!(shortcut(held), None);
}

fn attach(app: &mut App, name: &str) {
    let attachment = Attachment::new(name, "text/plain", vec![1]);
    let _ = app.composer.add_attachment(attachment);
}

#[test]
fn a_tab_keeps_its_files_and_a_replaced_one_does_not() {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    attach(&mut app, "a.txt");
    let held = |app: &mut App| {
        let key = app.shown_key();
        let tabs = app.tabs.get_mut(&key).expect("tabs");
        tabs.parked_bytes()
    };
    show(&mut app, B);
    assert_eq!(held(&mut app), 1);
    show(&mut app, A);
    assert_eq!(held(&mut app), 0, "back in the composer");
    // The room replaces A: only the stored draft keeps the file.
    click(&mut app, C);
    assert_eq!(held(&mut app), 0);
    show(&mut app, B);
    assert_eq!(held(&mut app), 0);
}

#[test]
fn a_room_not_loaded_yet_keeps_its_name_only() {
    let (mut app, mut endpoint) = connected(&[A, B]);
    answer_read(&mut app, &mut endpoint, SavedTabs::default());
    click(&mut app, A);
    new_tab(&mut app, B);
    let _ = app.update(pushed(&[B], &[]));
    let room = TabRoom {
        room: RoomId::from(B),
        name: "".into(),
        avatar: None,
        unread_count: 4,
        highlight_count: 1,
        marked_unread: false,
        gone: false,
    };
    let _ = app.update(core_event(RoomTabsEvt::Rooms { rooms: vec![room] }.into()));
    let key = app.shown_key();
    let info = app.tabs[&key].info(&RoomId::from(B)).expect("its tab");
    assert_eq!(info.name, "Pushed".into());
    assert_eq!((info.unread_count, info.highlight_count), (4, 1));
}

#[test]
fn tabs_that_could_not_be_stored_are_stored_later() {
    let (mut app, mut endpoint) = connected(&[A, B]);
    answer_read(&mut app, &mut endpoint, SavedTabs::default());
    click(&mut app, A);
    let stored = tab_commands(&mut endpoint);
    let Some(RoomTabsCmd::Save { request, .. }) = stored.last() else {
        panic!("a save: {stored:?}");
    };
    let _ = app.update(core_event(Event::Error {
        request: Some(*request),
        area: core_api::Area::Extras,
        kind: core_api::ErrorKind::Other("disk".to_owned()),
    }));
    let _ = app.flush();
    assert!(tab_commands(&mut endpoint).is_empty(), "not at once");
    let key = app.shown_key();
    app.tabs.get_mut(&key).expect("tabs").retry_now();
    let _ = app.flush();
    let stored = tab_commands(&mut endpoint);
    assert!(
        matches!(stored.as_slice(), [RoomTabsCmd::Save { tabs, .. }]
            if *tabs == saved(&[A], Some(A))),
        "{stored:?}"
    );
}

#[test]
fn the_shown_tab_comes_back_after_an_expired_session() {
    let (mut app, mut endpoint_a, _endpoint_b, key_a, _) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(reset(&[A, B])));
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    answer_read(&mut app, &mut endpoint_a, SavedTabs::default());
    click(&mut app, A);
    new_tab(&mut app, B);
    show(&mut app, B);
    let account = super::dialogs::account();
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::SoftLogout {
            request: None,
            account,
            oidc: false,
        }),
    ));
    assert_eq!(app.screen, Screen::Auth);
    assert_eq!(app.tabs[&key_a].to_save(), saved(&[A, B], Some(B)));
}

#[test]
fn an_expired_session_leaves_the_file_in_one_place() {
    let (mut app, mut endpoint_a, _endpoint_b, key_a, _) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(reset(&[A])));
    let _ = app.update(features(vec![FeatureId::RoomTabs]));
    answer_read(&mut app, &mut endpoint_a, SavedTabs::default());
    click(&mut app, A);
    attach(&mut app, "a.txt");
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::SoftLogout {
            request: None,
            account: super::dialogs::account(),
            oidc: false,
        }),
    ));
    let tabs = app.tabs.get_mut(&key_a).expect("its tabs");
    assert_eq!(tabs.parked_bytes(), 1, "the tab keeps the file");
    assert_eq!(app.composer.room(), None);
    assert!(
        app.composer.park(usize::MAX).is_none(),
        "the composer does not"
    );
}

/// Two tabs, and in the one of A, not shown, a file the stored draft cannot hold.
fn with_a_big_file() -> App {
    let mut app = app(&[A, B, C]);
    click(&mut app, A);
    new_tab(&mut app, B);
    let big = Attachment::new("a.bin", "text/plain", vec![0; 21 * 1024 * 1024]);
    let _ = app.composer.add_attachment(big);
    show(&mut app, B);
    app
}

#[test]
fn a_tab_that_goes_with_a_file_the_draft_cannot_hold_is_told() {
    let mut app = with_a_big_file();
    let before = app.shell.toast_count();
    tab(&mut app, TabMessage::Close(RoomId::from(A)));
    assert_eq!(app.shell.toast_count(), before + 1);

    let mut app = with_a_big_file();
    let before = app.shell.toast_count();
    let _ = app.update(features(Vec::new()));
    assert_eq!(app.shell.toast_count(), before + 1);

    // Nothing to tell when the draft holds it all.
    let mut app = self::app(&[A, B]);
    click(&mut app, A);
    new_tab(&mut app, B);
    attach(&mut app, "a.txt");
    show(&mut app, B);
    let before = app.shell.toast_count();
    tab(&mut app, TabMessage::Close(RoomId::from(A)));
    assert_eq!(app.shell.toast_count(), before);
}
