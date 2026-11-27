use super::*;

#[test]
fn submit_debug_logs_replaces_settings_with_the_dialog() {
    let mut app = App::with_host(
        None,
        Host {
            rageshake_enabled: true,
            ..Host::default()
        },
    );
    app.open_intent(screens::shell::Intent::OpenUserSettings);

    let _ = app.update(Message::UserSettings(
        screens::user_settings::Message::Help(
            screens::user_settings::help::Message::SubmitDebugLogs,
        ),
    ));

    assert_eq!(app.overlay, Some(Overlay::Rageshake));
    assert!(app.dialogs.rageshake.is_open());
    assert!(!app.user_settings.is_open());
}

#[test]
fn feedback_opens_issue_tracker() {
    let (mut app, mut endpoint) = shell_with_core();
    app.open_intent(screens::shell::Intent::OpenFeedback);
    assert_eq!(app.overlay, Some(Overlay::Feedback));

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::Feedback(
        screens::dialogs::feedback::Message::OpenIssueTracker,
    )));

    let opened: Vec<String> = sent(&mut endpoint)
        .into_iter()
        .filter_map(|command| match command {
            lattice_core::api::Command::Session(lattice_core::api::SessionCmd::OpenUrl { url }) => {
                Some(url)
            }
            _ => None,
        })
        .collect();
    assert_eq!(opened, vec![format!("{}/issues", brand::APP_URL)]);
    assert_eq!(
        app.overlay,
        Some(Overlay::Feedback),
        "the dialog stays open"
    );
}

#[test]
fn feedback_escape_closes() {
    let mut app = App::with_host(None, Host::default());
    app.open_intent(screens::shell::Intent::OpenFeedback);
    assert_eq!(app.overlay, Some(Overlay::Feedback));

    let _ = app.update(Message::Escape { captured: false });

    assert_eq!(app.overlay, None);
    assert!(!app.dialogs.feedback.is_open());
}

#[test]
fn feedback_ignored_while_other_overlay_open() {
    let mut app = App::with_host(None, Host::default());
    app.open_intent(screens::shell::Intent::OpenUserSettings);

    app.open_intent(screens::shell::Intent::OpenFeedback);

    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert!(!app.dialogs.feedback.is_open());
}

#[test]
fn user_menu_sign_out_opens_dialog() {
    let mut app = App::with_host(None, Host::default());

    let _ = app.update(Message::Shell(screens::shell::Message::OpenSignOut));

    assert_eq!(app.overlay, Some(Overlay::SignOut));
    assert!(app.dialogs.sign_out.is_open());
}

#[test]
fn sign_out_sends_logout_and_ends_on_the_answer() {
    let (mut app, mut endpoint) = shell_with_core();
    app.open_intent(screens::shell::Intent::OpenSignOut);
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
        screens::dialogs::sign_out::Message::SignOut,
    )));
    let requests: Vec<RequestId> = sent(&mut endpoint)
        .into_iter()
        .filter_map(|command| match command {
            Command::Session(SessionCmd::Logout { request }) => Some(request),
            _ => None,
        })
        .collect();
    let [request] = requests.as_slice() else {
        panic!("one logout, got {requests:?}");
    };
    assert!(app.dialogs.sign_out.busy());

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: Some(*request),
    })));

    assert_eq!(app.overlay, None, "the session is gone: the dialog closes");
}

#[test]
fn sign_out_busy_survives_escape_and_close() {
    let (mut app, _endpoint) = shell_with_core();
    app.open_intent(screens::shell::Intent::OpenSignOut);
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
        screens::dialogs::sign_out::Message::SignOut,
    )));

    let _ = app.update(Message::Escape { captured: false });
    let _ = app.update(Message::CloseOverlay);

    assert_eq!(app.overlay, Some(Overlay::SignOut), "still open while busy");
    assert!(app.dialogs.sign_out.busy());
}

#[test]
fn sign_out_core_stopped_gives_the_buttons_back() {
    let (mut app, _endpoint) = shell_with_core();
    app.open_intent(screens::shell::Intent::OpenSignOut);
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
        screens::dialogs::sign_out::Message::SignOut,
    )));

    let _ = app.update(Message::CoreStopped(AccountKey::FIRST));

    assert_eq!(app.overlay, Some(Overlay::SignOut));
    assert!(!app.dialogs.sign_out.busy(), "the buttons are back");
}

#[test]
fn setup_backup_opens_encryption_settings() {
    let (mut app, mut endpoint) = shell_with_core();
    app.open_intent(screens::shell::Intent::OpenSignOut);

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::SignOut(
        screens::dialogs::sign_out::Message::SetUpBackup,
    )));

    assert_eq!(app.overlay, Some(Overlay::UserSettings));
    assert!(app.user_settings.is_open());
    assert!(
        sent(&mut endpoint)
            .iter()
            .any(|command| matches!(command, Command::Settings(SettingsCmd::Get { .. }))),
        "the Encryption tab reads its settings"
    );
}

#[test]
fn home_greeting_follows_profile_and_logout() {
    let mut app = App::with_host(None, Host::default());
    assert_eq!(app.room.greeting(), "Welcome to Lattice");
    // The features are read (none on): the names are shown, not hidden as unknown.
    app.extras.on_event(&Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    }));

    let _ = app.update(core_event(Event::Session(SessionEvt::Restored {
        request: RequestId::next(),
        account: account(),
    })));
    assert_eq!(app.room.greeting(), "Welcome alice");

    let _ = app.update(core_event(Event::Session(SessionEvt::OwnProfile {
        request: RequestId::next(),
        display_name: Some("Alice Martin".to_owned()),
        avatar: None,
    })));
    assert_eq!(app.room.greeting(), "Welcome Alice Martin");

    let _ = app.update(core_event(Event::Session(SessionEvt::OwnProfile {
        request: RequestId::next(),
        display_name: Some("Alicia".to_owned()),
        avatar: None,
    })));
    assert_eq!(app.room.greeting(), "Welcome Alicia");

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedOut {
        request: None,
    })));
    assert_eq!(app.room.greeting(), "Welcome to Lattice");

    let _ = app.update(core_event(Event::Session(SessionEvt::LoggedIn {
        request: RequestId::next(),
        account: account(),
    })));
    let _ = app.update(core_event(Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: Vec::new(),
    })));
    assert_eq!(
        app.room.greeting(),
        "Welcome alice",
        "the name of the last account does not outlive its logout"
    );
}

#[test]
fn feedback_debug_logs_opens_rageshake() {
    let mut app = App::with_host(
        None,
        Host {
            rageshake_enabled: true,
            ..Host::default()
        },
    );
    app.open_intent(screens::shell::Intent::OpenFeedback);

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::Feedback(
        screens::dialogs::feedback::Message::SendDebugLogs,
    )));

    assert_eq!(app.overlay, Some(Overlay::Rageshake));
    assert!(app.dialogs.rageshake.is_open());
    assert!(!app.dialogs.feedback.is_open());
}

#[test]
fn rageshake_send_uploads_with_ids() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sink = sent.clone();
    let host = Host {
        submit_rageshake: Arc::new(move |report| {
            sink.lock().unwrap().push(report);
            let ok: crate::host::DialogFuture<Result<(), String>> = Box::pin(async { Ok(()) });
            ok
        }),
        ..Host::default()
    };
    let (handle, _endpoint) = CoreHandle::channel();
    let mut app = App::with_host(Some(handle), host);
    if let Some(slot) = app.accounts.active_slot_mut() {
        slot.user = Some(UserId::from("@alice:lattice.test"));
        slot.device = Some(DeviceId::from("ALICEDEVICE"));
    }
    let _ = app.open_dialog(Overlay::Rageshake, |dialogs| {
        dialogs.rageshake.open();
        Task::none()
    });

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::Rageshake(
        screens::dialogs::rageshake::Message::NotesChanged("the sync stopped".to_owned()),
    )));
    let _ = app.update(Message::Dialogs(screens::dialogs::Message::Rageshake(
        screens::dialogs::rageshake::Message::Send,
    )));

    {
        let reports = sent.lock().unwrap();
        assert_eq!(reports.len(), 1, "one upload");
        assert_eq!(reports[0].text, "the sync stopped");
        assert_eq!(reports[0].user_id.as_deref(), Some("@alice:lattice.test"));
        assert_eq!(reports[0].device_id.as_deref(), Some("ALICEDEVICE"));
    }
    assert!(
        app.dialogs.rageshake.take_request().is_none(),
        "the request is taken once"
    );
    assert_eq!(
        app.dialogs.rageshake.phase(),
        &screens::dialogs::rageshake::Phase::Sending
    );

    let ticket = app.dialogs.rageshake.ticket();
    let _ = app.update(Message::RageshakeSent(ticket, Ok(())));

    assert_eq!(
        app.dialogs.rageshake.phase(),
        &screens::dialogs::rageshake::Phase::Sent
    );
}

pub(super) fn invite_for_test() -> Invite {
    Invite {
        room: RoomId::from("!design:lattice.test"),
        user: UserId::from("@ann:lattice.test"),
        reason: Some("welcome".to_owned()),
    }
}

pub(super) fn invite_sent(commands: &[Command]) -> Vec<RoomId> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::InviteUser { room, .. }) => Some(room.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn profile_request(commands: &[Command]) -> RequestId {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Rooms(RoomsCmd::GetUserProfile { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a profile look-up is asked")
}

#[test]
fn invite_without_the_prompt_sends_the_invite_at_once() {
    let (mut app, mut endpoint) = shell_with_core();
    app.display_prefs.prompt_before_invite_unknown = false;
    app.invite(invite_for_test());
    let commands = sent(&mut endpoint);
    assert_eq!(
        invite_sent(&commands),
        vec![RoomId::from("!design:lattice.test")]
    );
    assert!(app.invite_checks.is_empty());
}

#[test]
fn invite_with_the_prompt_looks_the_profile_up_then_invites_a_found_user() {
    let (mut app, mut endpoint) = shell_with_core();
    app.display_prefs.prompt_before_invite_unknown = true;
    app.invite(invite_for_test());
    let commands = sent(&mut endpoint);
    assert!(
        invite_sent(&commands).is_empty(),
        "nothing is invited before the answer"
    );
    let request = profile_request(&commands);

    let _ = app.update(core_event(Event::Rooms(RoomsEvt::UserProfile {
        request,
        user: UserId::from("@ann:lattice.test"),
    })));
    assert_eq!(
        invite_sent(&sent(&mut endpoint)),
        vec![RoomId::from("!design:lattice.test")]
    );
    assert_eq!(app.overlay, None);
}

#[test]
fn invite_with_the_prompt_opens_the_warning_for_a_not_found_user_and_invite_anyway_sends() {
    let (mut app, mut endpoint) = shell_with_core();
    app.display_prefs.prompt_before_invite_unknown = true;
    app.invite(invite_for_test());
    let request = profile_request(&sent(&mut endpoint));

    let _ = app.update(core_event(Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::NotFound,
    }));
    assert_eq!(app.overlay, Some(Overlay::InviteUnknown));
    assert!(invite_sent(&sent(&mut endpoint)).is_empty());

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::InviteUnknown(
        screens::dialogs::invite_unknown::Message::InviteAnyway,
    )));
    let _ = app.flush();
    assert_eq!(app.overlay, None);
    assert_eq!(
        invite_sent(&sent(&mut endpoint)),
        vec![RoomId::from("!design:lattice.test")]
    );
}

#[test]
fn invite_warning_cancelled_sends_nothing() {
    let (mut app, mut endpoint) = shell_with_core();
    app.display_prefs.prompt_before_invite_unknown = true;
    app.invite(invite_for_test());
    let request = profile_request(&sent(&mut endpoint));
    let _ = app.update(core_event(Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::NotFound,
    }));

    let _ = app.update(Message::Dialogs(screens::dialogs::Message::InviteUnknown(
        screens::dialogs::invite_unknown::Message::Close,
    )));
    let _ = app.flush();
    assert_eq!(app.overlay, None);
    assert!(invite_sent(&sent(&mut endpoint)).is_empty());
}

#[test]
fn invite_lookup_failing_for_another_reason_toasts_and_invites_nobody() {
    let (mut app, mut endpoint) = shell_with_core();
    app.display_prefs.prompt_before_invite_unknown = true;
    app.invite(invite_for_test());
    let request = profile_request(&sent(&mut endpoint));
    let toasts = app.next_toast_id;

    let _ = app.update(core_event(Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }));
    assert_eq!(app.next_toast_id, toasts + 1, "the failure is said");
    assert_eq!(app.overlay, None);
    assert!(app.invite_checks.is_empty());
    assert!(invite_sent(&sent(&mut endpoint)).is_empty());
}

#[test]
fn room_list_copy_link_asks_the_alias_then_copies_with_a_toast() {
    let (mut app, mut endpoint) = shell_with_core();
    let toasts = app.next_toast_id;
    let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    let request = alias_lookup_request(&sent(&mut endpoint));
    assert!(app.pending_link.is_some(), "the copy waits for the answer");
    assert_eq!(app.next_toast_id, toasts, "nothing is copied yet");

    let _ = app.update(core_event(aliases_answer(
        request,
        Some("#design:lattice.test"),
    )));
    assert_eq!(app.pending_link, None);
    assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
    assert_eq!(app.overlay, None, "the room list copy opens no dialog");
}

#[test]
fn room_list_copy_link_without_alias_copies_the_id_link() {
    let (mut app, mut endpoint) = shell_with_core();
    let toasts = app.next_toast_id;
    let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    let request = alias_lookup_request(&sent(&mut endpoint));
    let _ = app.update(core_event(aliases_answer(request, None)));
    assert_eq!(app.pending_link, None);
    assert_eq!(app.next_toast_id, toasts + 1);
}

#[test]
fn room_list_copy_link_failed_lookup_still_copies_the_id_link() {
    let (mut app, mut endpoint) = shell_with_core();
    let toasts = app.next_toast_id;
    let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
        "!design:lattice.test",
    )));
    let _ = app.flush();
    let request = alias_lookup_request(&sent(&mut endpoint));
    let _ = app.update(core_event(Event::Error {
        area: lattice_core::api::Area::Rooms,
        request: Some(request),
        kind: lattice_core::api::ErrorKind::Network,
    }));
    assert_eq!(app.pending_link, None);
    assert_eq!(app.next_toast_id, toasts + 1);
}

#[test]
fn room_list_copy_link_without_core_copies_the_id_link_now() {
    let mut app = shell_with_room(Host::default(), "!design:lattice.test");
    let toasts = app.next_toast_id;
    let _ = app.room_list_intent(screens::room_list::Intent::CopyLink(RoomId::from(
        "!design:lattice.test",
    )));
    assert_eq!(app.pending_link, None, "nothing waits: no core");
    assert_eq!(app.next_toast_id, toasts + 1, "the copy is confirmed");
}
