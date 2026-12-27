//! Account switching, the background events of the other accounts, the summed badge, the add and
//! cancel of an account, and the sign-out of the shown one (W14 phase 2b). Each account is a fake
//! core from `CoreHandle::channel`: its endpoint is what the app's commands arrive at.

use std::sync::atomic::{AtomicUsize, Ordering};

use core_api::CoreEndpoint;
use core_api::calls::{CallIntent, CallsEvt};
use core_api::rooms::{Membership, NotificationItem, RoomsEvt};
use core_api::session::Account;
use core_api::{DeviceId, EventId};

use super::dialogs::{account, restore_request};
use super::rooms::room_summary;
use super::session::live_start;
use super::*;
use crate::app::accounts::SlotState;
use crate::app::calls::IncomingAction;
use crate::app::subscriptions;
use crate::host::{AccountSlotReq, AccountsPort, HostNotification};
use crate::screens::call::IncomingCall;
use crate::screens::dialogs::invite_unknown;

/// A second account, as its core restores it.
pub(super) fn bob() -> Account {
    Account {
        user_id: UserId::from("@bob:example.org"),
        device_id: DeviceId::from("BOB"),
        homeserver_url: "https://matrix.example.org".to_owned(),
    }
}

/// Two accounts: the first is shown (alice), the second (bob) is signed in as a background one.
/// The endpoints of both cores are returned, drained of their startup commands.
pub(super) fn two_accounts(
    host: Host,
) -> (App, CoreEndpoint, CoreEndpoint, AccountKey, AccountKey) {
    let (handle_a, mut endpoint_a) = CoreHandle::channel();
    let (handle_b, mut endpoint_b) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b], host);
    let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
    let (key_a, key_b) = (keys[0], keys[1]);
    // The shown account answers its restore; the next one is then asked by the app.
    let request = restore_request(&mut endpoint_a);
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }),
    ));
    let request = restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    let _ = sent(&mut endpoint_a);
    let _ = sent(&mut endpoint_b);
    (app, endpoint_a, endpoint_b, key_a, key_b)
}

/// The room names of the room list, in order.
fn listed(app: &App) -> Vec<String> {
    app.room_list
        .rooms()
        .iter()
        .map(|room| room.id.as_str().to_owned())
        .collect()
}

/// A notification of `room`, from `sender`.
pub(super) fn notification(room: &str) -> NotificationItem {
    NotificationItem {
        room: RoomId::from(room),
        room_name: "Design".to_owned(),
        event: EventId::from("$event:example.org"),
        sender_name: "Carol".to_owned(),
        body: "hello".to_owned(),
        is_dm: false,
        is_noisy: true,
        is_highlight: false,
    }
}

/// A host whose desktop notifications are collected in the returned list.
pub(super) fn host_with_notifications() -> (Host, Arc<Mutex<Vec<HostNotification>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let host = Host {
        on_notification: Arc::new(move |notification| {
            sink.lock().unwrap().push(notification);
        }),
        ..Host::default()
    };
    (host, seen)
}

#[test]
fn switch_clears_view_and_restores_target() {
    let (mut app, _endpoint_a, mut endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_summary("!b:x", Membership::Joined)]),
    ));
    app.screen = Screen::Shell;
    app.open_intent(screens::shell::Intent::OpenUserSettings);
    assert_eq!(app.overlay, Some(Overlay::UserSettings));

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(app.accounts.active, Some(key_b));
    assert_eq!(app.overlay, None, "the shown view is cleared");
    assert_eq!(app.screen, Screen::Auth, "the target is restored first");
    assert_eq!(listed(&app), vec!["!b:x".to_owned()]);
    assert_eq!(
        app.accounts.slots[&key_a].rooms.len(),
        1,
        "the parked rooms"
    );
    let request = restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    assert_eq!(app.screen, Screen::Shell, "the post-login path runs");
    assert_eq!(app.own_user(), Some(&UserId::from("@bob:example.org")));
}

/// Types `text` in the composer whose messages `wrap` makes.
fn type_in(app: &mut App, wrap: fn(screens::composer::Message) -> Message, text: &str) {
    use iced::widget::text_editor::{Action, Edit};
    let edit = Action::Edit(Edit::Paste(Arc::new(text.to_owned())));
    let message = crate::widgets::composer::Message::Edit(edit);
    let _ = app.update(wrap(screens::composer::Message::Editor(message)));
}

/// The texts of the drafts saved by `commands`.
fn drafts(commands: &[Command]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::SaveDraft { draft, .. }) => {
                draft.as_ref().map(|draft| draft.text.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_drafts_of_an_account_stay_with_it_at_a_switch() {
    let (mut app, mut endpoint_a, mut endpoint_b, _, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!a:x"),
    )));
    let _ = app.open_thread(EventId::from("$root"));
    let _ = app.flush();
    type_in(&mut app, Message::Composer, "for the room");
    type_in(&mut app, Message::ThreadComposer, "for the thread");
    let _ = sent(&mut endpoint_a);

    let _ = app.update(Message::SwitchAccount(key_b));

    let of_a = sent(&mut endpoint_a);
    assert_eq!(drafts(&of_a), ["for the room", "for the thread"]);
    assert!(
        of_a.iter()
            .any(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::Close { .. }))),
        "its timeline is closed: {of_a:?}"
    );
    let of_b = sent(&mut endpoint_b);
    assert!(
        !of_b.iter().any(|cmd| matches!(cmd, Command::Timeline(_))),
        "{of_b:?}"
    );
}

/// Sends `text` and a file from a room of the first account, then shows the second one. Gives the
/// requests of the text and of the file.
fn send_then_switch(
    app: &mut App,
    endpoint: &mut CoreEndpoint,
    keys: (AccountKey, AccountKey),
    text: &str,
) -> (RequestId, RequestId) {
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    for key in [keys.0, keys.1] {
        let _ = app.update(Message::Core(
            key,
            Event::Extras(ExtrasEvt::Features {
                request: None,
                enabled: Vec::new(),
            }),
        ));
    }
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!a:x"),
    )));
    let load = sent(endpoint)
        .iter()
        .find_map(load_of)
        .expect("the draft is loaded");
    let _ = app.update(Message::Core(keys.0, draft_answer(load, None)));
    type_in(app, Message::Composer, text);
    let file = crate::widgets::composer::Attachment::new("a.txt", "text/plain", vec![1]);
    let _ = app.composer.add_attachment(file);
    let _ = app.update(Message::Composer(screens::composer::Message::Send));
    let _ = app.update(Message::SwitchAccount(keys.1));
    let commands = sent(endpoint);
    let text = commands.iter().find_map(|cmd| match cmd {
        Command::Timeline(TimelineCmd::SendText { request, .. }) => Some(*request),
        _ => None,
    });
    let file = commands.iter().find_map(|cmd| match cmd {
        Command::Timeline(TimelineCmd::SendAttachment { request, .. }) => Some(*request),
        _ => None,
    });
    (text.expect("the text"), file.expect("the file"))
}

/// The request of `cmd` when it loads a draft.
fn load_of(cmd: &Command) -> Option<RequestId> {
    match cmd {
        Command::Timeline(TimelineCmd::LoadDraft { request, .. }) => Some(*request),
        _ => None,
    }
}

fn draft_answer(request: RequestId, text: Option<&str>) -> Event {
    Event::Timeline(TimelineEvt::Draft {
        request,
        room: RoomId::from("!a:x"),
        thread: None,
        draft: text.map(|text| core_api::timeline::Draft {
            text: text.to_owned(),
            html: None,
            kind: core_api::timeline::DraftKind::NewMessage,
            attachments: Vec::new(),
        }),
    })
}

fn refused(request: RequestId) -> Event {
    Event::Error {
        area: core_api::Area::Timeline,
        request: Some(request),
        kind: core_api::ErrorKind::Other("no".to_owned()),
    }
}

#[test]
fn what_the_account_left_could_not_send_is_told_and_its_text_kept() {
    let (mut app, mut endpoint_a, mut endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let (text, file) = send_then_switch(&mut app, &mut endpoint_a, (key_a, key_b), "hello");
    let before = app.shell.toast_count();

    let _ = app.update(Message::Core(key_a, refused(text)));
    assert_eq!(app.shell.toast_count(), before + 1);
    let notice = app.accounts.slots[&key_a].refusal.clone().expect("told");
    let user = account().user_id;
    assert!(
        notice.starts_with(user.as_str()) && notice.contains("Design review"),
        "{notice}"
    );
    let load = sent(&mut endpoint_a)
        .iter()
        .find_map(load_of)
        .expect("its stored draft is read");
    let _ = app.update(Message::Core(key_a, draft_answer(load, Some("before"))));
    assert_eq!(drafts(&sent(&mut endpoint_a)), ["before\n\nhello"]);

    let _ = app.update(Message::Core(key_a, refused(file)));
    assert_eq!(app.shell.toast_count(), before + 2);
    let notice = app.accounts.slots[&key_a].refusal.clone().expect("told");
    assert!(notice.contains("a.txt"), "{notice}");
    // Once each, and nothing of it goes to the other account.
    let _ = app.update(Message::Core(key_a, refused(text)));
    assert_eq!(app.shell.toast_count(), before + 2);
    assert!(drafts(&sent(&mut endpoint_b)).is_empty());
}

#[test]
fn what_the_account_left_did_send_is_not_told() {
    let (mut app, mut endpoint_a, _endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let (text, file) = send_then_switch(&mut app, &mut endpoint_a, (key_a, key_b), "hello");
    let before = app.shell.toast_count();
    for request in [text, file] {
        let queued = Event::Timeline(TimelineEvt::Queued {
            request,
            room: RoomId::from("!a:x"),
        });
        let _ = app.update(Message::Core(key_a, queued));
        let _ = app.update(Message::Core(key_a, refused(request)));
    }
    assert_eq!(app.shell.toast_count(), before);
    assert!(app.accounts.slots[&key_a].unanswered.is_empty());
    assert!(
        sent(&mut endpoint_a)
            .iter()
            .all(|cmd| load_of(cmd).is_none())
    );
}

#[test]
fn a_text_refused_once_its_account_is_back_goes_to_the_composer() {
    let (mut app, mut endpoint_a, _endpoint_b, key_a, key_b) = two_accounts(Host::default());
    let (text, _) = send_then_switch(&mut app, &mut endpoint_a, (key_a, key_b), "hello");
    let _ = app.update(Message::Core(key_a, refused(text)));
    let stored = sent(&mut endpoint_a).iter().find_map(load_of);
    // Shown again, on the same room, before the core answers.
    let _ = app.update(Message::SwitchAccount(key_a));
    let request = restore_request(&mut endpoint_a);
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }),
    ));
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!a:x"),
    )));
    let loads = sent(&mut endpoint_a);
    let opened = loads.iter().rev().find_map(load_of).expect("a load");
    let _ = app.update(Message::Core(key_a, draft_answer(opened, Some("before"))));
    let stored = stored.expect("its stored draft is read");
    let _ = app.update(Message::Core(key_a, draft_answer(stored, Some("before"))));
    app.composer.save_now();
    let _ = app.flush();
    let saved = drafts(&sent(&mut endpoint_a));
    assert_eq!(saved, ["before\n\nhello"]);
}

/// A space for the switcher's reset test.
fn test_space(id: &str) -> core_api::rooms::SpaceSummary {
    core_api::rooms::SpaceSummary {
        id: RoomId::from(id),
        name: "Test Space".to_owned(),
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

/// Switching accounts clears every per-account state of the room list, the spaces and the open
/// room, not only the rooms; and the room list subscription is rebuilt for the new session.
#[test]
fn switch_resets_room_list_query_threads_spaces_and_open_room() {
    use core_api::rooms::{RoomListFilter, SpaceScope, ThreadLevel, UnreadThreadRoom};
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    fn hash_of(source: &subscriptions::RoomListSource) -> u64 {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        hasher.finish()
    }

    let (mut app, mut endpoint_a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_summary("!b:x", Membership::Joined)]),
    ));
    app.screen = Screen::Shell;
    let _ = app.update(Message::RoomList(screens::room_list::Message::Filter(
        RoomListFilter::Unread,
    )));
    assert_eq!(app.room_list.query().filter, RoomListFilter::Unread);
    let _ = app.update(Message::UnreadThreadsDiff(ListDiff::Reset(vec![
        UnreadThreadRoom {
            room: RoomId::from("!a:x"),
            name: "Design".to_owned(),
            avatar: None,
            level: ThreadLevel::Activity,
            unread_threads: 1,
        },
    ])));
    assert!(app.room_list.has_unread_threads(&RoomId::from("!a:x")));
    let _ = app.update(Message::SpacesDiff(ListDiff::Reset(vec![test_space(
        "!space:x",
    )])));
    let _ = app.update(Message::Spaces(screens::spaces::Message::SelectSpace(
        RoomId::from("!space:x"),
    )));
    assert_eq!(
        app.spaces.scope(),
        &SpaceScope::Space(RoomId::from("!space:x"))
    );
    let _ = app.open_room(&RoomId::from("!a:x"));
    let _ = app.flush();
    assert_eq!(app.room.current(), Some(&RoomId::from("!a:x")));
    let _ = sent(&mut endpoint_a);
    let _ = sent(&mut endpoint_b);
    let before_b = app.accounts.slots[&key_b].session_generation;

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(app.accounts.active, Some(key_b));
    assert_eq!(listed(&app), vec!["!b:x".to_owned()]);
    assert_eq!(
        app.room_list.query(),
        &core_api::rooms::RoomListQuery::default()
    );
    assert!(!app.room_list.has_unread_threads(&RoomId::from("!a:x")));
    assert!(matches!(
        app.spaces.scope(),
        SpaceScope::Home {
            show_all_rooms: false
        }
    ));
    assert_eq!(
        app.room.current(),
        None,
        "the open room of the old account closes"
    );
    assert_eq!(app.screen, Screen::Auth, "the target is restored first");
    let request = restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    assert_eq!(app.accounts.slots[&key_b].session_generation, before_b + 1);
    let commands = sent(&mut endpoint_b);
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Rooms(RoomsCmd::SetSpaceScope { scope }) if *scope == SpaceScope::Home { show_all_rooms: false })),
        "the new account's core gets the reset home scope: {commands:?}"
    );
    let source = |generation| subscriptions::RoomListSource {
        key: key_b,
        core: app.accounts.slots[&key_b].core.clone().expect("core"),
        session_generation: generation,
    };
    assert_ne!(
        hash_of(&source(1)),
        hash_of(&source(2)),
        "a new session generation rebuilds the room list subscription"
    );
}

#[test]
fn background_notification_shown_with_label_even_when_focused() {
    let (host, seen) = host_with_notifications();
    let (mut app, _a, _b, _key_a, key_b) = two_accounts(host);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }),
    ));
    app.window_focused = true;

    let _ = app.update(Message::Core(
        key_b,
        Event::Rooms(RoomsEvt::Notification(notification("!b:x"))),
    ));

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "shown although the window has focus");
    assert_eq!(seen[0].account, "Bob", "the label names the account");
    assert_eq!(seen[0].account_id, "@bob:example.org");
    assert_eq!(seen[0].room_id, "!b:x");
}

#[test]
fn input_in_the_window_marks_it_focused_so_the_open_room_stays_quiet() {
    let (host, seen) = host_with_notifications();
    let (mut app, _a, _b, key_a, _key_b) = two_accounts(host);
    app.room.open(room_summary("!a:x", Membership::Joined));
    let item = notification("!a:x");

    // The Focused event was missed: as far as the app knows, the window is not focused.
    let _ = app.update(Message::Core(
        key_a,
        Event::Rooms(RoomsEvt::Notification(item.clone())),
    ));
    assert_eq!(seen.lock().unwrap().len(), 1, "unfocused: shown");

    // A key press reaches the focused window only, so it proves the focus.
    let _ = app.update(Message::WindowInput);
    assert!(app.window_focused);
    let _ = app.update(Message::Core(
        key_a,
        Event::Rooms(RoomsEvt::Notification(item)),
    ));
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "focused, in the open room: not shown"
    );
}

#[test]
fn badge_is_sum() {
    let (host, unread) = host_with_unread();
    let (mut app, _a, _b, _key_a, key_b) = two_accounts(host);
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_with_unread(
        "!a:x",
        Membership::Joined,
        3,
        0,
    )])));
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_with_unread("!b:x", Membership::Joined, 2, 1)]),
    ));

    assert_eq!(app.total_unread(), (5, true));
    assert_eq!(unread.lock().unwrap().last(), Some(&(5, true)));
}

#[test]
fn background_event_dropped_except_notifications() {
    let (mut app, _a, _b, _key_a, key_b) = two_accounts(Host::default());

    // A crypto status is shown by the account on screen only.
    let _ = app.update(Message::Core(
        key_b,
        Event::Crypto(CryptoEvt::Status(crypto(
            DeviceVerification::Verified,
            RecoveryStatus::Enabled,
        ))),
    ));
    assert!(app.shell.crypto().is_none());

    let _ = app.update(core_event(Event::Crypto(CryptoEvt::Status(crypto(
        DeviceVerification::Verified,
        RecoveryStatus::Enabled,
    )))));
    assert!(app.shell.crypto().is_some(), "the shown account is routed");
}

#[test]
fn sign_out_active_switches_to_next() {
    let (mut app, _a, mut endpoint_b, key_a, key_b) = two_accounts(Host::default());
    app.screen = Screen::Shell;

    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::LoggedOut { request: None }),
    ));

    assert!(
        !app.accounts.slots.contains_key(&key_a),
        "only the shown one goes"
    );
    assert_eq!(app.accounts.active, Some(key_b));
    assert_eq!(app.screen, Screen::Auth, "the next account is restored");
    let _ = restore_request(&mut endpoint_b);
}

#[test]
fn last_sign_out_shows_auth() {
    let (mut app, _endpoint) = shell_with_core();

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));

    assert_eq!(app.screen, Screen::Auth);
    assert_eq!(
        app.accounts.slots.len(),
        1,
        "the core stays for the next login"
    );
}

#[test]
fn add_then_cancel_stops_fresh_core() {
    let started = Arc::new(Mutex::new(Vec::<CoreEndpoint>::new()));
    let stopped = Arc::new(AtomicUsize::new(0));
    let starts = started.clone();
    let stops = stopped.clone();
    let host = Host {
        accounts: Some(AccountsPort {
            start: Arc::new(move |req| {
                assert_eq!(req, AccountSlotReq::Fresh);
                let (handle, endpoint) = CoreHandle::channel();
                starts.lock().unwrap().push(endpoint);
                handle
            }),
            stop: Arc::new(move |_core| {
                stops.fetch_add(1, Ordering::SeqCst);
            }),
        }),
        ..Host::default()
    };
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), host);
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let shown = app.accounts.active;
    assert!(app.can_add_account());

    let _ = app.update(Message::AddAccount);

    assert_eq!(started.lock().unwrap().len(), 1);
    assert_eq!(
        app.screen,
        Screen::Auth,
        "the add is shown on the auth screen"
    );
    assert!(app.accounts.adding.is_some());
    let mut fresh = started.lock().unwrap().pop().expect("one fresh core");
    let _ = restore_request(&mut fresh);

    let _ = app.update(Message::CancelAddAccount);

    assert_eq!(stopped.load(Ordering::SeqCst), 1, "the fresh core stops");
    assert_eq!(app.accounts.adding, None);
    assert_eq!(app.accounts.slots.len(), 1);
    assert_eq!(app.accounts.active, shown, "the shown account comes back");
    let _ = restore_request(&mut endpoint);
}

#[test]
fn cancel_on_the_add_form_returns_to_the_shell() {
    let started = Arc::new(Mutex::new(Vec::<CoreEndpoint>::new()));
    let starts = started.clone();
    let host = Host {
        accounts: Some(AccountsPort {
            start: Arc::new(move |req| {
                assert_eq!(req, AccountSlotReq::Fresh);
                let (handle, endpoint) = CoreHandle::channel();
                starts.lock().unwrap().push(endpoint);
                handle
            }),
            stop: Arc::new(|_core| {}),
        }),
        ..Host::default()
    };
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), host);
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    assert_eq!(app.screen, Screen::Shell);
    let shown = app.accounts.active;

    let _ = app.update(Message::AddAccount);
    let adding = app.accounts.adding.expect("the add runs");
    let mut fresh = started.lock().unwrap().pop().expect("one fresh core");
    let fresh_request = restore_request(&mut fresh);
    // The fresh core has no saved session: the login form of the add shows.
    let _ = app.update(Message::Core(
        adding,
        Event::Session(SessionEvt::LoginRequired {
            request: fresh_request,
        }),
    ));
    assert_eq!(app.screen, Screen::Auth);

    let _ = app.update(Message::Auth(crate::screens::auth::Message::CancelAdd));

    assert_eq!(app.accounts.adding, None, "the add is cancelled");
    assert_eq!(app.accounts.active, shown, "the shown account comes back");
    // The shown account restores its session again, and the shell comes back.
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    assert_eq!(app.screen, Screen::Shell, "Cancel returns to the shell");
}

#[test]
fn switch_blocked_during_call() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let key_a = app.accounts.active.expect("a shown account");

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(
        app.accounts.active,
        Some(key_a),
        "the share keeps the account"
    );
    assert!(sent(&mut endpoint_b).is_empty(), "nothing is restored");
    let summary = app.accounts_summary();
    let other = summary.iter().find(|row| row.key == key_b).expect("bob");
    assert!(!other.switch_allowed);
}

#[test]
fn notification_click_switches_then_opens() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_summary("!b:x", Membership::Joined)]),
    ));

    let _ = app.update(Message::Host(HostEvent::OpenRoom {
        account: Some("@bob:example.org".to_owned()),
        room: "!b:x".to_owned(),
        event: None,
    }));

    assert_eq!(
        app.accounts.active,
        Some(key_b),
        "the account is shown first"
    );
    let request = restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    assert_eq!(
        app.room_list.selected(),
        Some(&RoomId::from("!b:x")),
        "the room opens in that account"
    );
}

#[test]
fn switch_leaves_no_field_of_previous_account() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    let _ = app.update(room_list_diff(ListDiff::Reset(vec![room_summary(
        "!a:x",
        Membership::Joined,
    )])));
    app.screen = Screen::Shell;
    let _ = app.update(Message::RoomList(screens::room_list::Message::Open(
        RoomId::from("!a:x"),
    )));
    app.open_intent(screens::shell::Intent::OpenUserSettings);
    app.open_search();
    app.pending_open = Some(RoomId::from("!gone:x"));
    assert!(
        app.room.current().is_some(),
        "a room of the first account is open"
    );

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(app.overlay, None);
    assert!(!app.user_settings.is_open());
    assert!(!app.search.is_open());
    assert_eq!(app.pending_open, None);
    assert_eq!(app.room.current(), None);
    assert!(app.call_screens.is_empty());
    assert!(!app.live_shares.is_active());
    assert!(app.lightbox.is_none());
    assert!(app.video.is_none());
    assert!(app.saves.is_empty());
    assert!(app.invite_checks.is_empty());
    assert!(!app.message_dialogs.is_open(), "the message dialogs close");
    assert!(!app.dialogs.share_room.is_open());
    assert!(!app.dialogs.devtools.is_open());
    assert!(!app.dialogs.export_chat.is_open());
    assert!(!app.dialogs.invite_unknown.is_open());
    assert!(!app.dialogs.feedback.is_open());
    assert!(!app.dialogs.rageshake.is_open());
    let _ = restore_request(&mut endpoint_b);
}

/// Opens the dialogs the switch must close, on the first account.
fn open_every_dialog(app: &mut App) {
    let room = RoomId::from("!a:x");
    app.message_dialogs.open_help();
    app.dialogs.share_room.open(room.clone(), Vec::new());
    app.dialogs.devtools.open(room.clone(), "Design".to_owned());
    app.dialogs
        .export_chat
        .open(room.clone(), "Design".to_owned(), "2026-11-28".to_owned());
    app.dialogs.invite_unknown.open(invite_unknown::Invite {
        room,
        user: UserId::from("@carol:example.org"),
        reason: None,
    });
    app.dialogs.feedback.open(false);
    app.dialogs.rageshake.open();
    assert!(app.message_dialogs.is_open());
    assert!(app.dialogs.share_room.is_open());
    assert!(app.dialogs.devtools.is_open());
    assert!(app.dialogs.export_chat.is_open());
    assert!(app.dialogs.invite_unknown.is_open());
    assert!(app.dialogs.feedback.is_open());
    assert!(app.dialogs.rageshake.is_open());
}

#[test]
fn switch_closes_every_dialog_of_the_previous_account() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    app.screen = Screen::Shell;
    open_every_dialog(&mut app);

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(app.accounts.active, Some(key_b));
    assert!(!app.message_dialogs.is_open());
    assert!(!app.dialogs.share_room.is_open());
    assert!(!app.dialogs.devtools.is_open());
    assert!(!app.dialogs.export_chat.is_open());
    assert!(!app.dialogs.invite_unknown.is_open());
    assert!(!app.dialogs.feedback.is_open());
    assert!(!app.dialogs.rageshake.is_open());
    let _ = restore_request(&mut endpoint_b);
}

#[test]
fn logged_out_clears_the_parked_rooms_and_unread() {
    let (mut app, _a, _b, _key_a, key_b) = two_accounts(Host::default());
    let _ = app.background_rooms(
        key_b,
        ListDiff::Reset(vec![room_with_unread("!b:x", Membership::Joined, 2, 1)]),
    );
    assert_eq!(app.accounts.slots[&key_b].unread, (2, true));

    app.settle_session(
        key_b,
        &Event::Session(SessionEvt::LoggedOut { request: None }),
    );

    let slot = &app.accounts.slots[&key_b];
    assert!(
        slot.rooms.is_empty(),
        "no room of the signed-out account stays"
    );
    assert_eq!(slot.unread, (0, false));
    assert_eq!(slot.state, SlotState::SignedOut);
}

#[test]
fn startup_restores_every_saved_account_and_keeps_them_switchable() {
    fn carol() -> Account {
        Account {
            user_id: UserId::from("@carol:example.org"),
            device_id: DeviceId::from("CAROL"),
            homeserver_url: "https://matrix.example.org".to_owned(),
        }
    }

    let (handle_a, mut endpoint_a) = CoreHandle::channel();
    let (handle_b, mut endpoint_b) = CoreHandle::channel();
    let (handle_c, mut endpoint_c) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b, handle_c], Host::default());
    let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
    let (key_a, key_b, key_c) = (keys[0], keys[1], keys[2]);

    // The shown account restores first; the next one is asked only after it answered.
    let request = restore_request(&mut endpoint_a);
    assert!(sent(&mut endpoint_b).is_empty());
    assert!(sent(&mut endpoint_c).is_empty());
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }),
    ));

    let request = restore_request(&mut endpoint_b);
    assert!(sent(&mut endpoint_c).is_empty());
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));

    let request = restore_request(&mut endpoint_c);
    let _ = app.update(Message::Core(
        key_c,
        Event::Session(SessionEvt::Restored {
            request,
            account: carol(),
        }),
    ));

    let rows = app.accounts_summary();
    let users: Vec<String> = rows
        .iter()
        .filter_map(|row| row.user.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        users,
        [
            "@alice:example.org".to_owned(),
            "@bob:example.org".to_owned(),
            "@carol:example.org".to_owned()
        ],
        "all saved accounts stay in the menu after the staggered restore"
    );
    assert_eq!(rows.len(), 3);
    assert!(rows[1].switch_allowed && rows[2].switch_allowed);

    // Switching to another restored account still works after the startup restore.
    let _ = app.update(Message::SwitchAccount(key_b));
    assert_eq!(app.accounts.active, Some(key_b));
    let request = restore_request(&mut endpoint_b);
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    assert_eq!(app.accounts_summary().len(), 3);
}

#[test]
fn stopped_background_core_does_not_block_the_next_restore() {
    let (handle_a, mut endpoint_a) = CoreHandle::channel();
    let (handle_b, mut endpoint_b) = CoreHandle::channel();
    let (handle_c, mut endpoint_c) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b, handle_c], Host::default());
    let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
    let (key_a, key_b) = (keys[0], keys[1]);
    let request = restore_request(&mut endpoint_a);
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }),
    ));
    // The second account is asked to restore, and its core stops before it answers.
    let _ = restore_request(&mut endpoint_b);

    let _ = app.update(Message::CoreStopped(key_b));

    assert!(
        !app.accounts.slots.contains_key(&key_b),
        "the dead account goes"
    );
    let _ = restore_request(&mut endpoint_c);
}

#[test]
fn stopped_shown_restoring_account_does_not_block_the_others() {
    let (mut app, mut endpoint_a, mut endpoint_b, key_a, _key_b) = {
        let (handle_a, mut endpoint_a) = CoreHandle::channel();
        let (handle_b, endpoint_b) = CoreHandle::channel();
        let app = App::with_cores(vec![handle_a, handle_b], Host::default());
        let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
        let _ = restore_request(&mut endpoint_a);
        (app, endpoint_a, endpoint_b, keys[0], keys[1])
    };
    // The shown account is stuck restoring: nothing else restores while it does.
    assert!(sent(&mut endpoint_b).is_empty());

    let _ = app.update(Message::CoreStopped(key_a));

    assert_eq!(app.accounts.slots[&key_a].state, SlotState::SignedOut);
    let _ = restore_request(&mut endpoint_b);
    let _ = sent(&mut endpoint_a);
}

#[test]
fn background_sign_out_leaves_no_row_and_stops_its_core() {
    let stopped = Arc::new(AtomicUsize::new(0));
    let counter = stopped.clone();
    let host = Host {
        accounts: Some(AccountsPort {
            start: Arc::new(|_: AccountSlotReq| CoreHandle::channel().0),
            stop: Arc::new(move |_core| {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        }),
        ..Host::default()
    };
    let (mut app, _a, _b, key_a, key_b) = two_accounts(host);

    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::LoggedOut { request: None }),
    ));

    assert!(!app.accounts.slots.contains_key(&key_b));
    assert!(!app.accounts.by_user.values().any(|key| *key == key_b));
    assert_eq!(stopped.load(Ordering::SeqCst), 1, "its core stops");
    let rows = app.accounts_summary();
    assert_eq!(rows.len(), 1, "no zombie row");
    assert_eq!(rows[0].key, key_a);
}

#[test]
fn sign_out_shows_a_live_account_before_a_soft_logged_out_one() {
    let (handle_a, mut endpoint_a) = CoreHandle::channel();
    let (handle_b, _endpoint_b) = CoreHandle::channel();
    let (handle_c, mut endpoint_c) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b, handle_c], Host::default());
    let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
    let (key_a, key_b, key_c) = (keys[0], keys[1], keys[2]);
    app.accounts.slots.get_mut(&key_b).expect("b").state = SlotState::SoftLogout;
    let request = restore_request(&mut endpoint_a);
    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::Restored {
            request,
            account: account(),
        }),
    ));
    let request = restore_request(&mut endpoint_c);
    let _ = app.update(Message::Core(
        key_c,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));
    let _ = sent(&mut endpoint_a);

    let _ = app.update(Message::Core(
        key_a,
        Event::Session(SessionEvt::LoggedOut { request: None }),
    ));

    assert_eq!(
        app.accounts.active,
        Some(key_c),
        "the signed-in account is shown"
    );
}

#[test]
fn shell_commands_go_to_the_shown_account_during_an_add() {
    let started = Arc::new(Mutex::new(Vec::<CoreEndpoint>::new()));
    let starts = started.clone();
    let host = Host {
        accounts: Some(AccountsPort {
            start: Arc::new(move |_: AccountSlotReq| {
                let (handle, endpoint) = CoreHandle::channel();
                starts.lock().unwrap().push(endpoint);
                handle
            }),
            stop: Arc::new(|_core| {}),
        }),
        ..Host::default()
    };
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), host);
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let _ = sent(&mut endpoint);
    let _ = app.update(Message::AddAccount);
    let mut fresh = started.lock().unwrap().pop().expect("one fresh core");
    let _ = restore_request(&mut fresh);

    let _ = app.send(Command::Settings(SettingsCmd::Get {
        request: RequestId::next(),
        key: "w14.probe".to_owned(),
        level: SettingLevel::Device,
    }));

    assert!(
        sent(&mut endpoint)
            .iter()
            .any(|cmd| matches!(cmd, Command::Settings(_))),
        "the shown account gets the shell's command"
    );
    assert!(sent(&mut fresh).is_empty(), "the adding core gets none");
}

#[test]
fn members_source_identity_includes_the_account() {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    fn hash_of(source: &subscriptions::MembersSource) -> u64 {
        let mut hasher = DefaultHasher::new();
        source.hash(&mut hasher);
        hasher.finish()
    }
    let room = RoomId::from("!a:x");
    let (core_a, _ea) = CoreHandle::channel();
    let (core_b, _eb) = CoreHandle::channel();
    let source = |key: AccountKey, core: CoreHandle| {
        subscriptions::MembersSource(subscriptions::TimelineSource {
            key,
            core,
            room: room.clone(),
        })
    };
    let first = source(AccountKey(0), core_a.clone());
    let same_room_other_account = source(AccountKey(1), core_b);

    assert_ne!(hash_of(&first), hash_of(&same_room_other_account));
    assert_eq!(hash_of(&first), hash_of(&source(AccountKey(0), core_a)));
}

#[test]
fn blocked_switch_shows_a_toast() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    app.live_shares.start(live_start("!a:x"), Instant::now());
    let before = app.next_toast_id;

    let _ = app.update(Message::SwitchAccount(key_b));

    assert_eq!(app.next_toast_id, before + 1, "the refusal says why");
    assert!(sent(&mut endpoint_b).is_empty(), "nothing is restored");
}

#[test]
fn failed_add_then_cancel_clears_the_add_and_stops_fresh_core() {
    let started = Arc::new(Mutex::new(Vec::<CoreEndpoint>::new()));
    let stopped = Arc::new(AtomicUsize::new(0));
    let starts = started.clone();
    let stops = stopped.clone();
    let host = Host {
        accounts: Some(AccountsPort {
            start: Arc::new(move |_: AccountSlotReq| {
                let (handle, endpoint) = CoreHandle::channel();
                starts.lock().unwrap().push(endpoint);
                handle
            }),
            stop: Arc::new(move |_core| {
                stops.fetch_add(1, Ordering::SeqCst);
            }),
        }),
        ..Host::default()
    };
    let (handle, mut endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), host);
    let request = restore_request(&mut endpoint);
    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request,
        account: account(),
    })));
    let shown = app.accounts.active;
    let _ = app.update(Message::AddAccount);
    let adding = app.accounts.adding.expect("the add runs");
    let mut fresh = started.lock().unwrap().pop().expect("one fresh core");
    let fresh_request = restore_request(&mut fresh);
    let _ = app.update(Message::Core(
        adding,
        Event::Session(SessionEvt::LoginRequired {
            request: fresh_request,
        }),
    ));
    // A wrong password: the auth screen reports it, the add goes on.
    let _ = app.update(Message::Core(
        adding,
        Event::Error {
            area: core_api::Area::Session,
            request: None,
            kind: core_api::ErrorKind::Auth,
        },
    ));
    assert!(
        app.accounts.adding.is_some(),
        "still adding after the error"
    );

    let _ = app.update(Message::CancelAddAccount);

    assert_eq!(app.accounts.adding, None, "the add is cleared");
    assert_eq!(stopped.load(Ordering::SeqCst), 1, "the fresh core stops");
    assert!(!app.accounts.slots.contains_key(&adding));
    assert_eq!(app.accounts.active, shown, "the shown account comes back");
    let _ = restore_request(&mut endpoint);
}

#[test]
fn join_of_a_ring_on_another_account_waits_for_its_restore() {
    let (mut app, _a, mut endpoint_b, _key_a, key_b) = two_accounts(Host::default());
    let room = RoomId::from("!b:x");
    let notification = EventId::from("$ring:example.org");
    let _ = app.update(Message::RoomListDiff(
        key_b,
        ListDiff::Reset(vec![room_summary("!b:x", Membership::Joined)]),
    ));
    let _ = app.update(Message::Core(
        key_b,
        Event::Calls(CallsEvt::Ringing {
            room: room.clone(),
            notification: notification.clone(),
            sender: UserId::from("@carol:example.org"),
            intent: CallIntent::Video,
            ring: false,
            expires_at_ms: u64::MAX,
        }),
    ));

    let _ = app.update(Message::IncomingCall(IncomingAction::For(
        key_b,
        Box::new(IncomingAction::Join(IncomingCall {
            room: room.clone(),
            room_name: "Bob".to_owned(),
            notification,
            intent: CallIntent::Video,
            ring: true,
        })),
    )));

    assert_eq!(
        app.accounts.active,
        Some(key_b),
        "the account is shown first"
    );
    assert_eq!(app.screen, Screen::Auth, "its restore is not answered yet");
    let request = restore_request(&mut endpoint_b);
    assert!(
        sent(&mut endpoint_b)
            .iter()
            .all(|cmd| !matches!(cmd, Command::Calls(_))),
        "no call command reaches the core before its restore answer"
    );
    assert_eq!(app.room_list.selected(), None, "the room is not opened yet");
    let _ = app.update(Message::Core(
        key_b,
        Event::Session(SessionEvt::Restored {
            request,
            account: bob(),
        }),
    ));

    assert_eq!(app.screen, Screen::Shell);
    assert!(app.pending_join.is_none(), "the join is done");
    assert_eq!(app.room_list.selected(), Some(&room), "the room opens");
}

#[tokio::test]
async fn a_shown_account_whose_saved_session_ended_leaves_its_place_to_the_next() {
    let (handle_a, mut endpoint_a) = CoreHandle::channel();
    let (handle_b, _endpoint_b) = CoreHandle::channel();
    let mut app = App::with_cores(vec![handle_a, handle_b], Host::default());
    let keys: Vec<AccountKey> = app.accounts.slots.keys().copied().collect();
    let request = restore_request(&mut endpoint_a);
    for event in [
        SessionEvt::LoginRequired { request },
        SessionEvt::LoggedOut { request: None },
    ] {
        let _ = app.update(Message::Core(keys[0], Event::Session(event)));
    }
    assert_eq!(app.accounts.active, Some(keys[1]));
    assert!(!app.accounts.slots.contains_key(&keys[0]));
}
