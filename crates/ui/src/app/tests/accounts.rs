//! Account switching, the background events of the other accounts, the summed badge, the add and
//! cancel of an account, and the sign-out of the shown one (W14 phase 2b). Each account is a fake
//! core from `CoreHandle::channel`: its endpoint is what the app's commands arrive at.

use std::sync::atomic::{AtomicUsize, Ordering};

use lattice_core::api::CoreEndpoint;
use lattice_core::api::rooms::{Membership, NotificationItem, RoomsEvt};
use lattice_core::api::session::Account;
use lattice_core::api::{DeviceId, EventId};

use super::dialogs::{account, restore_request};
use super::rooms::room_summary;
use super::session::live_start;
use super::*;
use crate::host::{AccountSlotReq, AccountsPort, HostNotification};

/// A second account, as its core restores it.
fn bob() -> Account {
    Account {
        user_id: UserId::from("@bob:example.org"),
        device_id: DeviceId::from("BOB"),
        homeserver_url: "https://matrix.example.org".to_owned(),
    }
}

/// Two accounts: the first is shown (alice), the second (bob) is signed in as a background one.
/// The endpoints of both cores are returned, drained of their startup commands.
fn two_accounts(host: Host) -> (App, CoreEndpoint, CoreEndpoint, AccountKey, AccountKey) {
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
fn notification(room: &str) -> NotificationItem {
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
fn host_with_notifications() -> (Host, Arc<Mutex<Vec<HostNotification>>>) {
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
    let _ = restore_request(&mut endpoint_b);
}
