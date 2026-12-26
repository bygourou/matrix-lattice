//! The reminders that are due, and the notification click that opens a room at an event.

use core_api::extras::{MessageRemindersCmd, MessageRemindersEvt, ModCmd, Reminder, ReminderText};
use core_api::rooms::{NotificationItem, RoomsEvt};

use super::accounts::{host_with_notifications, notification, two_accounts};
use super::host::shell_with_room;
use super::*;
use crate::app::history::NavEntry;

const ROOM: &str = "!design:lattice.test";
const EVENT: &str = "$plan:lattice.test";

fn due(room: &str, notify_open_room: bool, silent: bool) -> Event {
    MessageRemindersEvt::Due {
        reminder: Reminder {
            room: RoomId::from(room),
            event: EventId::from(EVENT),
            room_name: ReminderText("Design".to_owned()),
            sender_name: ReminderText("Alice".to_owned()),
            preview: Some(ReminderText("the plan".to_owned())),
            gone: false,
            due_ms: 1,
            fired_ms: Some(1),
        },
        missed: false,
        silent,
        notify_open_room,
    }
    .into()
}

fn features(enabled: Vec<FeatureId>) -> Event {
    Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled,
    })
}

fn click(room: &str) -> Message {
    Message::Host(HostEvent::OpenRoom {
        account: None,
        room: room.to_owned(),
        event: Some(EVENT.to_owned()),
    })
}

/// The app reading the room, with the window focused.
fn reading(host: Host) -> App {
    let mut app = shell_with_room(host, ROOM);
    let _ = app.update(core_event(features(vec![FeatureId::MessageReminders])));
    app.room.open(room_summary(ROOM, Membership::Joined));
    app.window_focused = true;
    app
}

/// The events of the history of the shown account.
fn visited(app: &App) -> Vec<NavEntry> {
    app.histories
        .get(&app.shown_key())
        .map(|history| history.entries().to_vec())
        .unwrap_or_default()
}

fn at_event(room: &str) -> NavEntry {
    NavEntry {
        room: RoomId::from(room),
        event: Some(EventId::from(EVENT)),
    }
}

#[test]
fn due_reminder_is_a_notification_that_names_its_event() {
    let (host, seen) = host_with_notifications();
    let mut app = reading(host);
    let _ = app.update(core_event(due(ROOM, true, false)));
    let _ = app.update(core_event(due(ROOM, true, true)));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "shown even while its room is read");
    assert_eq!(seen[0].event_id.as_deref(), Some(EVENT));
    assert_eq!(seen[0].room_name, "Reminder · Design");
    assert_eq!(seen[0].body, "Alice: the plan");
    assert!(!seen[0].silent);
    assert!(seen[1].silent, "the room is muted");
}

#[test]
fn due_reminder_of_the_room_read_is_a_notice_when_the_user_chose_so() {
    let (host, seen) = host_with_notifications();
    let mut app = reading(host);
    let toasts = app.next_toast_id;
    let _ = app.update(core_event(due(ROOM, false, false)));
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(app.next_toast_id, toasts + 1);
    app.window_focused = false;
    let _ = app.update(core_event(due(ROOM, false, false)));
    assert_eq!(seen.lock().unwrap().len(), 1, "nobody reads the room");
}

#[test]
fn due_reminder_hides_names_and_text_in_streamer_mode() {
    let (host, seen) = host_with_notifications();
    let mut app = reading(host);
    let _ = app.update(core_event(features(vec![
        FeatureId::MessageReminders,
        FeatureId::StreamerMode,
    ])));
    let _ = app.update(core_event(due(ROOM, true, false)));
    let shown = format!("{:?}", seen.lock().unwrap()[0]);
    for secret in ["Design", "Alice", "plan\""] {
        assert!(!shown.contains(secret), "{shown}");
    }
}

/// The names and the texts of a background account are hidden by its own streamer mode, by the one
/// of the shown account, and while its mode is not known; in reminders and in notifications alike.
#[test]
fn background_account_hides_its_names_in_its_own_streamer_mode() {
    let streaming = || vec![FeatureId::StreamerMode];
    for (shown, background, hidden) in [
        (vec![], Some(streaming()), true),
        (streaming(), Some(vec![]), true),
        (vec![], None, true),
        (vec![], Some(vec![]), false),
    ] {
        let (host, seen) = host_with_notifications();
        let (mut app, _a, _b, key_a, key_b) = two_accounts(host);
        let _ = app.update(Message::Core(key_a, features(shown.clone())));
        if let Some(enabled) = background.clone() {
            let _ = app.update(Message::Core(key_b, features(enabled)));
        }
        let _ = app.update(Message::Core(key_b, due("!b:x", true, false)));
        let message = Event::Rooms(RoomsEvt::Notification(NotificationItem {
            room_name: "Design".to_owned(),
            ..notification("!b:x")
        }));
        let _ = app.update(Message::Core(key_b, message));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        for shown_one in seen.iter() {
            assert_eq!(
                !shown_one.room_name.contains("Design"),
                hidden,
                "{shown:?} {background:?}: {shown_one:?}"
            );
        }
    }
}

#[test]
fn background_account_reminder_opens_in_its_account() {
    let (host, seen) = host_with_notifications();
    let (mut app, _a, _b, _key_a, key_b) = two_accounts(host);
    let _ = app.update(Message::Core(key_b, due("!b:x", true, false)));
    assert_eq!(seen.lock().unwrap()[0].account_id, "@bob:example.org");
    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: Some("@bob:example.org".to_owned()),
        room: "!b:x".to_owned(),
        event: Some(EVENT.to_owned()),
    }));
    assert_eq!(app.accounts.active, Some(key_b));
    assert_eq!(app.pending_open, Some(RoomId::from("!b:x")));
    assert_eq!(
        app.pending_event,
        Some((RoomId::from("!b:x"), EventId::from(EVENT)))
    );
}

#[test]
fn click_opens_the_room_at_the_event_and_history_records_it() {
    let mut app = shell_with_room(Host::default(), ROOM);
    let _ = app.update(click(ROOM));
    assert_eq!(app.room.current(), Some(&RoomId::from(ROOM)));
    assert_eq!(visited(&app), [at_event(ROOM)]);
}

#[test]
fn click_on_a_room_not_listed_yet_opens_it_at_the_event_later() {
    let late = "!late:lattice.test";
    let mut app = shell_with_room(Host::default(), ROOM);
    let _ = app.update(click(late));
    assert!(app.room.current().is_none());
    let _ = app.update(room_list_diff(ListDiff::PushBack(room_summary(
        late,
        Membership::Joined,
    ))));
    let _ = app.flush();
    assert_eq!(app.room.current(), Some(&RoomId::from(late)));
    assert_eq!(visited(&app), [at_event(late)]);
    assert!(app.pending_event.is_none());
}

#[test]
fn click_on_the_room_shown_but_not_listed_jumps_at_once() {
    let mut app = shell_with_room(Host::default(), "!other:lattice.test");
    app.room.open(room_summary(ROOM, Membership::Joined));
    let _ = app.host_event(HostEvent::OpenRoom {
        account: None,
        room: ROOM.to_owned(),
        event: Some(EVENT.to_owned()),
    });
    assert_eq!(visited(&app), [at_event(ROOM)]);
    assert!(app.pending_open.is_none() && app.pending_event.is_none());
}

#[test]
fn opening_another_room_forgets_the_event_that_waits() {
    let mut app = shell_with_room(Host::default(), ROOM);
    let _ = app.update(click("!late:lattice.test"));
    assert!(app.pending_event.is_some());
    let _ = app.open_room(&RoomId::from(ROOM));
    assert!(app.pending_event.is_none());
}

#[test]
fn click_asks_the_core_for_the_event_and_says_it_was_opened() {
    let (mut app, mut endpoint, _b, _key_a, _key_b) = two_accounts(Host::default());
    app.screen = Screen::Shell;
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    let _ = app.update(click("!a:x"));
    let commands = sent(&mut endpoint);
    assert!(commands.iter().any(|command| matches!(
        command,
        Command::Extras(ExtrasCmd::Mod(ModCmd::MessageReminders(
            MessageRemindersCmd::Opened { .. }
        )))
    )));
    assert!(commands.iter().any(|command| {
        matches!(command, Command::Timeline(TimelineCmd::Focus { .. }))
            && format!("{command:?}").contains(EVENT)
    }));
}
