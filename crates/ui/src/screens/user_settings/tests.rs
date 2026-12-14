use lattice_core::api::crypto::SecretString;
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::search::SearchCmd;
use lattice_core::api::session::Account;
use lattice_core::api::session::Password;
use lattice_core::api::session::QrGrantProgress;
use lattice_core::api::settings::EXCLUDE_INSECURE_DEVICES;
use lattice_core::api::{
    Area, DeviceId, ErrorKind, RequestId, SessionCmd, SessionEvt, SettingsCmd,
};

use super::*;

fn alice() -> UserId {
    UserId::from("@alice:lattice.test")
}

fn bob() -> UserId {
    UserId::from("@bob:lattice.test")
}

#[test]
fn open_starts_on_account() {
    let mut state = State::default();

    state.open(Some(alice()));

    assert_eq!(
        state.session.as_ref().map(|session| session.section),
        Some(Section::Account)
    );
    let outbox = state.take_outbox();
    assert!(outbox.iter().any(|command| matches!(
        command,
        Command::Rooms(lattice_core::api::rooms::RoomsCmd::GetNotificationSettings { .. })
    )));
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Session(SessionCmd::GetOwnProfile { .. })))
    );
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Session(SessionCmd::GetThreepids { .. })))
    );
    assert_eq!(
        outbox
            .iter()
            .filter(|command| matches!(command, Command::Settings(SettingsCmd::Get { .. })))
            .count(),
        6,
        "one get per appearance setting"
    );
}

#[test]
fn select_changes_section() {
    let mut state = State::default();
    state.open(Some(alice()));

    let _ = state.update(Message::Select(Section::Keyboard));

    assert_eq!(
        state.session.as_ref().map(|session| session.section),
        Some(Section::Keyboard)
    );
}

#[test]
fn help_advanced_hidden_after_logout() {
    let mut state = State::default();
    state.open(Some(alice()));
    state.on_event(&Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account: Account {
            user_id: alice(),
            device_id: DeviceId::from("LATTICE"),
            homeserver_url: "https://matrix.example.org".to_owned(),
        },
    }));
    assert_eq!(
        state.homeserver.as_deref(),
        Some("https://matrix.example.org"),
        "the Advanced section shows the homeserver while logged in"
    );

    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));

    assert_eq!(
        state.homeserver, None,
        "no homeserver is shown after logout"
    );
}

#[test]
fn capabilities_hide_the_sessions_link_and_logout_forgets_them() {
    let mut state = State::default();
    state.on_event(&Event::Session(SessionEvt::Capabilities {
        capabilities: ServerCapabilities {
            qr_login: false,
            ..ServerCapabilities::default()
        },
    }));
    state.open(Some(alice()));
    assert!(
        state.session.as_ref().unwrap().sessions.link_hidden(),
        "a server without QR linking hides the entry, even when announced before opening"
    );

    state.on_event(&Event::Session(SessionEvt::Capabilities {
        capabilities: ServerCapabilities::default(),
    }));
    assert!(
        !state.session.as_ref().unwrap().sessions.link_hidden(),
        "a server with QR linking shows it again"
    );

    state.on_event(&Event::Session(SessionEvt::Capabilities {
        capabilities: ServerCapabilities {
            qr_login: false,
            ..ServerCapabilities::default()
        },
    }));
    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    assert_eq!(state.capabilities, None);
}

#[test]
fn select_preferences_reads_account_settings() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();

    let _ = state.update(Message::Select(Section::Sidebar));

    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [
            Command::Settings(SettingsCmd::GetAll {
                level: lattice_core::api::settings::SettingLevel::Account,
                ..
            }),
            Command::Settings(SettingsCmd::GetAll {
                level: lattice_core::api::settings::SettingLevel::Device,
                ..
            })
        ]
    ));
}

#[test]
fn select_security_requests_ignored_users() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();

    let _ = state.update(Message::Select(Section::Security));

    let outbox = state.take_outbox();
    assert_eq!(
        outbox
            .iter()
            .filter(|command| matches!(command, Command::Rooms(RoomsCmd::GetIgnoredUsers { .. })))
            .count(),
        1,
        "one read of the ignored users"
    );
    assert!(
        outbox
            .iter()
            .any(|command| matches!(command, Command::Search(SearchCmd::WatchIndex)))
    );
}

#[test]
fn select_encryption_reads_exclude_insecure() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();

    let _ = state.update(Message::Select(Section::Encryption));

    let outbox = state.take_outbox();
    assert!(matches!(
        outbox.as_slice(),
        [Command::Settings(SettingsCmd::Get { key, .. })] if key == EXCLUDE_INSECURE_DEVICES
    ));
}

#[test]
fn encryption_intents_reach_the_app() {
    let mut state = State::default();
    state.open(Some(alice()));

    for message in [
        encryption::Message::ExportPassphrase(SecretString::from("hunter2")),
        encryption::Message::ExportConfirm(SecretString::from("hunter2")),
        encryption::Message::ExportKeys,
    ] {
        let _ = state.update(Message::Encryption(message));
    }
    assert_eq!(state.take_intents(), [Intent::SaveKeysFile]);
    state.set_export_path(None);

    let _ = state.update(Message::Encryption(encryption::Message::ChooseImportFile));
    assert_eq!(state.take_intents(), [Intent::PickKeysFile]);
}

#[test]
fn restart_now_of_the_search_index_asks_the_app_to_restart() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.update(Message::Select(Section::Security));

    let _ = state.update(Message::Security(security::Message::RestartNow));

    assert_eq!(state.take_intents(), [Intent::RestartApp]);
}

#[test]
fn close_drops_passphrases() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.update(Message::Select(Section::Encryption));
    for message in [
        encryption::Message::ExportPassphrase(SecretString::from("hunter2")),
        encryption::Message::ExportConfirm(SecretString::from("hunter2")),
    ] {
        let _ = state.update(Message::Encryption(message));
    }

    state.close();
    state.open(Some(alice()));
    let _ = state.update(Message::Encryption(encryption::Message::ExportKeys));

    assert!(
        state.take_intents().is_empty(),
        "a new dialog starts with no passphrase, so the export is not ready"
    );
}

#[test]
fn copy_user_id_queues_intent() {
    let mut state = State::default();
    state.open(Some(alice()));

    let _ = state.update(Message::Account(account::Message::Copy(
        "@alice:lattice.test".to_owned(),
    )));

    assert_eq!(
        state.take_intents(),
        [Intent::Copy("@alice:lattice.test".to_owned())]
    );
}

#[test]
fn help_copy_sends_version_intent() {
    let mut state = State::default();
    state.open(Some(alice()));

    let _ = state.update(Message::Help(help::Message::CopyVersion));

    assert_eq!(state.take_intents(), [Intent::Copy(help::version_line())]);
}

#[test]
fn pick_avatar_asks_the_app() {
    let mut state = State::default();
    state.open(Some(alice()));

    let _ = state.update(Message::Account(account::Message::PickAvatar));

    assert_eq!(state.take_intents(), [Intent::PickOwnAvatar]);
}

#[test]
fn picked_avatar_is_uploaded() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();

    state.set_avatar(Some(("image/png".to_owned(), vec![1, 2, 3])));

    let outbox = state.take_outbox();
    assert!(outbox.iter().any(|command| matches!(
        command,
        Command::Session(SessionCmd::SetOwnAvatar { image: Some(_), .. })
    )));
}

#[test]
fn reopen_after_close_clears_passwords_and_ignores_old_answers() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();
    let _ = state.update(Message::Account(account::Message::CurrentPassword(
        Password("old".to_owned()),
    )));
    let _ = state.update(Message::Account(account::Message::NewPassword(Password(
        "new".to_owned(),
    ))));
    let _ = state.update(Message::Account(account::Message::RepeatPassword(
        Password("new".to_owned()),
    )));
    let _ = state.update(Message::Account(account::Message::ChangePassword));
    let old = state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Session(SessionCmd::ChangePassword { request, .. }) => Some(*request),
            _ => None,
        });
    let Some(old) = old else {
        panic!("the password change was not sent");
    };

    state.close();
    state.open(Some(alice()));
    let _ = state.take_outbox();
    let before = format!("{:?}", state.session);

    // The answer to the change of the closed dialog arrives on the reopened one.
    state.on_event(&Event::Session(SessionEvt::AccountDone { request: old }));

    assert_eq!(format!("{:?}", state.session), before);
    let _ = state.update(Message::Account(account::Message::ChangePassword));
    assert!(state.take_outbox().is_empty());
}

/// The Sessions tab of an open dialog, with a link started: the request of its grant. The
/// outbox is emptied.
fn linking() -> (State, RequestId) {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.update(Message::Select(Section::Sessions));
    let _ = state.update(Message::Sessions(sessions::Message::StartLink));
    let request = state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Session(SessionCmd::GrantQrGenerate { request }) => Some(*request),
            _ => None,
        });
    match request {
        Some(request) => (state, request),
        None => panic!("the link did not start"),
    }
}

/// The commands of the outbox that cancel the login `request`.
fn cancels_of(outbox: &[Command], request: RequestId) -> usize {
    outbox
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Session(SessionCmd::CancelLogin { login }) if *login == request
            )
        })
        .count()
}

/// Whether the Sessions tab holds a link: starting one then queues nothing.
fn link_held(state: &mut State) -> bool {
    let _ = state.update(Message::Sessions(sessions::Message::StartLink));
    !state.take_outbox().iter().any(|command| {
        matches!(
            command,
            Command::Session(SessionCmd::GrantQrGenerate { .. })
        )
    })
}

#[test]
fn close_cancels_an_open_link_once() {
    let (mut state, request) = linking();

    state.close();
    let outbox = state.take_outbox();

    assert_eq!(cancels_of(&outbox, request), 1);
    state.close();
    assert_eq!(cancels_of(&state.take_outbox(), request), 0);
}

#[test]
fn sessions_verify_asks_the_dialog_for_that_device() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.update(Message::Select(Section::Sessions));

    let _ = state.update(Message::Sessions(sessions::Message::Verify(
        DeviceId::from("BOB1"),
    )));

    assert_eq!(
        state.take_intents(),
        [Intent::OpenVerification(Entry::VerifyOtherDevice {
            device: DeviceId::from("BOB1"),
            name: "BOB1".to_owned(),
        })]
    );
}

#[test]
fn leaving_the_sessions_tab_cancels_an_open_link_once() {
    let (mut state, request) = linking();

    let _ = state.update(Message::Select(Section::Keyboard));
    let outbox = state.take_outbox();

    assert_eq!(cancels_of(&outbox, request), 1);
    let _ = state.update(Message::Select(Section::Account));
    assert_eq!(cancels_of(&state.take_outbox(), request), 0);
}

#[test]
fn logout_cancels_an_open_link_once() {
    let (mut state, request) = linking();

    state.on_event(&Event::Session(SessionEvt::LoggedOut { request: None }));
    let outbox = state.take_outbox();

    assert_eq!(cancels_of(&outbox, request), 1);
    assert!(!link_held(&mut state));
}

#[test]
fn cancelling_then_an_error_closes_the_link() {
    let (mut state, request) = linking();
    let _ = state.update(Message::Sessions(sessions::Message::CancelLink));
    assert_eq!(cancels_of(&state.take_outbox(), request), 1);

    state.on_event(&Event::Error {
        area: Area::Session,
        request: Some(request),
        kind: ErrorKind::Network,
    });

    assert!(state.take_outbox().is_empty());
    assert!(!link_held(&mut state));
}

#[test]
fn oversized_qr_code_stops_the_grant() {
    let (mut state, request) = linking();

    // Too big for any QR code: the new device could not read it.
    state.on_event(&Event::Session(SessionEvt::QrGrantProgress {
        request,
        progress: QrGrantProgress::QrReady {
            data: vec![b'a'; 4000],
        },
    }));

    assert_eq!(cancels_of(&state.take_outbox(), request), 1);
    let _ = state.update(Message::Sessions(sessions::Message::CancelLink));
    assert!(state.take_outbox().is_empty());
    let _ = state.update(Message::Sessions(sessions::Message::CloseLink));
    assert!(!link_held(&mut state));
}

#[test]
fn close_drops_session() {
    let mut state = State::default();
    state.open(Some(alice()));

    state.close();

    assert!(!state.is_open());
    assert!(state.session.is_none());
}

#[test]
fn close_drops_pending_unignores() {
    let mut state = State::default();
    state.open(Some(alice()));
    let _ = state.take_outbox();
    let _ = state.update(Message::Select(Section::Security));
    let load = state
        .take_outbox()
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetIgnoredUsers { request }) => Some(*request),
            _ => None,
        });
    let Some(load) = load else {
        panic!("the ignored users were not read");
    };
    state.on_event(&Event::Rooms(RoomsEvt::IgnoredUsers {
        request: load,
        users: vec![bob()],
    }));
    let _ = state.update(Message::Security(security::Message::Unignore(bob())));
    let unignore = match state.take_outbox().as_slice() {
        [Command::Rooms(RoomsCmd::UnignoreUser { request, .. })] => *request,
        other => panic!("expected UnignoreUser, got {other:?}"),
    };

    state.close();
    state.open(Some(alice()));
    let _ = state.update(Message::Select(Section::Security));
    let _ = state.take_outbox();
    state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: unignore }));

    assert!(state.take_outbox().is_empty());
}

#[test]
fn events_ignored_when_closed() {
    let mut state = State::default();
    state.open(Some(alice()));
    state.close();
    // The loads queued by open are not what this test is about.
    let _ = state.take_outbox();

    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: None,
        kind: ErrorKind::Forbidden,
    });

    assert!(!state.is_open());
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
}

#[test]
fn desktop_notifications_switch_is_kept_across_openings() {
    let mut state = State::default();
    assert!(state.desktop_notifications(), "on by default");
    state.open(Some(alice()));
    let _ = state.update(Message::DesktopNotifications(false));
    assert!(!state.desktop_notifications());
    state.close();
    state.open(Some(alice()));
    assert!(
        !state.desktop_notifications(),
        "the switch lasts as long as the app runs"
    );
    let _ = state.update(Message::DesktopNotifications(true));
    assert!(state.desktop_notifications());
}
