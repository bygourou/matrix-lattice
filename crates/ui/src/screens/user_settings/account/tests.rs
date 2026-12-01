use lattice_core::api::Area;

use super::*;

fn email(address: &str) -> Threepid {
    Threepid {
        medium: ThreepidMedium::Email,
        address: address.to_owned(),
    }
}

fn secret(value: &str) -> Password {
    Password(value.to_owned())
}

/// The session commands in `outbox`.
fn session_cmds(outbox: Vec<Command>) -> Vec<SessionCmd> {
    outbox
        .into_iter()
        .filter_map(|command| match command {
            Command::Session(cmd) => Some(cmd),
            _ => None,
        })
        .collect()
}

/// The one session command in `outbox`.
fn only(outbox: Vec<Command>) -> SessionCmd {
    let mut cmds = session_cmds(outbox);
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    cmds.remove(0)
}

/// The request of a command of this tab.
fn request_of(cmd: &SessionCmd) -> RequestId {
    match cmd {
        SessionCmd::GetOwnProfile { request }
        | SessionCmd::GetThreepids { request }
        | SessionCmd::SetDisplayName { request, .. }
        | SessionCmd::SetOwnAvatar { request, .. }
        | SessionCmd::AddEmail { request, .. }
        | SessionCmd::ConfirmEmail { request, .. }
        | SessionCmd::RemoveThreepid { request, .. }
        | SessionCmd::ChangePassword { request, .. }
        | SessionCmd::DeactivateAccount { request, .. } => *request,
        other => panic!("no request in {other:?}"),
    }
}

/// A state with the profile and the third-party IDs loaded (and the reads taken).
fn loaded() -> (State, Vec<Command>) {
    let mut state = State::default();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let answers: Vec<Event> = session_cmds(std::mem::take(&mut outbox))
        .iter()
        .map(|cmd| match cmd {
            SessionCmd::GetOwnProfile { request } => Event::Session(SessionEvt::OwnProfile {
                request: *request,
                display_name: Some("Alice".to_owned()),
                avatar: None,
            }),
            other => Event::Session(SessionEvt::Threepids {
                request: request_of(other),
                threepids: vec![email("alice@example.org")],
            }),
        })
        .collect();
    for event in &answers {
        state.on_event(event, &mut outbox);
    }
    (state, outbox)
}

#[test]
fn load_reads_profile_and_threepids_once() {
    let mut state = State::default();
    let mut outbox = Vec::new();

    state.load(&mut outbox);

    let cmds = session_cmds(outbox);
    assert_eq!(cmds.len(), 2, "{cmds:?}");
    assert!(
        cmds.iter()
            .any(|cmd| matches!(cmd, SessionCmd::GetOwnProfile { .. }))
    );
    assert!(
        cmds.iter()
            .any(|cmd| matches!(cmd, SessionCmd::GetThreepids { .. }))
    );
}

#[test]
fn answers_fill_the_tab() {
    let (state, _) = loaded();

    assert_eq!(state.name_draft, "Alice");
    assert!(matches!(state.profile, Load::Loaded(_)));
    assert!(matches!(&state.threepids, Load::Loaded(list) if list.len() == 1));
}

#[test]
fn failed_read_retries_only_that_read() {
    let mut state = State::default();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let request = request_of(&session_cmds(std::mem::take(&mut outbox))[0]);
    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );
    assert!(matches!(state.profile, Load::Failed));

    let _ = state.update(Message::Retry, &mut outbox);

    let cmds = session_cmds(outbox);
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    assert!(matches!(cmds[0], SessionCmd::GetOwnProfile { .. }));
}

#[test]
fn late_answers_are_ignored() {
    let (mut state, _) = loaded();
    let before = format!("{state:?}");

    state.on_event(
        &Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some("Mallory".to_owned()),
            avatar: None,
        }),
        &mut Vec::new(),
    );

    assert_eq!(format!("{state:?}"), before);
}

#[test]
fn save_name_sends_the_draft() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::NameDraft("Alice B".to_owned()), &mut outbox);

    let _ = state.update(Message::SaveName, &mut outbox);

    match only(outbox) {
        SessionCmd::SetDisplayName { name, .. } => assert_eq!(name, "Alice B"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn save_name_failure_is_shown() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::NameDraft("Bob".to_owned()), &mut outbox);
    let _ = state.update(Message::SaveName, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );

    assert!(state.name_failed);
    assert_eq!(state.name_draft, "Bob");
}

#[test]
fn invalid_address_is_refused_without_a_command() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::EmailDraft("alice@".to_owned()), &mut outbox);

    let _ = state.update(Message::AddEmail, &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.email.invalid);
}

#[test]
fn address_is_added_once_its_link_is_confirmed() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(
        Message::EmailDraft(" bob@example.org ".to_owned()),
        &mut outbox,
    );
    let _ = state.update(Message::AddEmail, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));
    let validation = EmailValidation {
        email: "bob@example.org".to_owned(),
        client_secret: "secret".to_owned(),
        sid: "sid".to_owned(),
    };
    state.on_event(
        &Event::Session(SessionEvt::EmailValidationSent {
            request,
            validation: validation.clone(),
        }),
        &mut outbox,
    );
    assert!(state.email.validation.is_some());

    let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
    let _ = state.update(Message::ConfirmEmail, &mut outbox);

    match only(std::mem::take(&mut outbox)) {
        SessionCmd::ConfirmEmail {
            validation: sent,
            password,
            ..
        } => {
            assert_eq!(sent, validation);
            assert_eq!(password, secret("pw"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn confirmed_address_reloads_the_list() {
    let (mut state, _) = loaded();
    state.email.validation = Some(EmailValidation {
        email: "bob@example.org".to_owned(),
        client_secret: "secret".to_owned(),
        sid: "sid".to_owned(),
    });
    let mut outbox = Vec::new();
    let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
    let _ = state.update(Message::ConfirmEmail, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Session(SessionEvt::AccountDone { request }),
        &mut outbox,
    );

    let reload = request_of(&only(std::mem::take(&mut outbox)));
    assert_eq!(state.threepids_reload, Some(reload));
    assert!(state.email.validation.is_none());
    assert!(state.email.password.0.is_empty());
}

#[test]
fn removal_waits_for_the_confirm_step() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    let _ = state.update(Message::AskRemove(0), &mut outbox);
    assert!(outbox.is_empty());
    assert!(state.remove_asked.is_some());

    let _ = state.update(Message::Remove(0), &mut outbox);
    match only(outbox) {
        SessionCmd::RemoveThreepid { threepid, .. } => {
            assert_eq!(threepid, email("alice@example.org"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn password_mismatch_sends_nothing() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
    let _ = state.update(Message::NewPassword(secret("new1")), &mut outbox);
    let _ = state.update(Message::RepeatPassword(secret("new2")), &mut outbox);

    let _ = state.update(Message::ChangePassword, &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.password.mismatch);
}

#[test]
fn wrong_password_keeps_the_fields() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
    let _ = state.update(Message::NewPassword(secret("new")), &mut outbox);
    let _ = state.update(Message::RepeatPassword(secret("new")), &mut outbox);
    let _ = state.update(Message::ChangePassword, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        },
        &mut outbox,
    );

    assert_eq!(state.password.failure, Some(Failure::Wrong));
    assert_eq!(state.password.current, secret("old"));
}

#[test]
fn password_change_clears_the_fields() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::CurrentPassword(secret("old")), &mut outbox);
    let _ = state.update(Message::NewPassword(secret("new")), &mut outbox);
    let _ = state.update(Message::RepeatPassword(secret("new")), &mut outbox);
    let _ = state.update(Message::ChangePassword, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Session(SessionEvt::AccountDone { request }),
        &mut outbox,
    );

    assert!(state.password.current.0.is_empty());
    assert!(state.password.new.0.is_empty());
    assert!(state.password.repeat.0.is_empty());
    assert!(state.password.changed);
}

#[test]
fn deactivation_needs_the_confirm_step() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    let _ = state.update(Message::AskDeactivate, &mut outbox);
    assert!(outbox.is_empty());
    assert!(state.deactivate.is_some());

    let _ = state.update(Message::DeactivatePassword(secret("pw")), &mut outbox);
    let _ = state.update(Message::DeactivateErase(true), &mut outbox);
    let _ = state.update(Message::Deactivate, &mut outbox);

    match only(outbox) {
        SessionCmd::DeactivateAccount {
            password, erase, ..
        } => {
            assert_eq!(password, secret("pw"));
            assert!(erase);
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// A validation of an address, as the core sends it once the link is out.
fn sent_validation() -> EmailValidation {
    EmailValidation {
        email: "bob@example.org".to_owned(),
        client_secret: "secret".to_owned(),
        sid: "sid".to_owned(),
    }
}

#[test]
fn confirm_email_auth_shows_incorrect_other_shows_generic() {
    let (mut state, _) = loaded();
    state.email.validation = Some(sent_validation());
    let mut outbox = Vec::new();
    let _ = state.update(Message::EmailPassword(secret("pw")), &mut outbox);
    let _ = state.update(Message::ConfirmEmail, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        },
        &mut outbox,
    );
    assert_eq!(state.email.confirm_failure, Some(Failure::Wrong));

    let _ = state.update(Message::ConfirmEmail, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));
    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );
    assert_eq!(state.email.confirm_failure, Some(Failure::Other));
}

#[test]
fn deactivate_wrong_password_shows_incorrect() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::AskDeactivate, &mut outbox);
    let _ = state.update(Message::DeactivatePassword(secret("pw")), &mut outbox);
    let _ = state.update(Message::Deactivate, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Auth,
        },
        &mut outbox,
    );

    assert_eq!(
        state.deactivate.as_ref().and_then(|form| form.failure),
        Some(Failure::Wrong)
    );
}

#[test]
fn deactivate_empty_password_sends_nothing() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::AskDeactivate, &mut outbox);

    let _ = state.update(Message::Deactivate, &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.deactivate.is_some());
}

#[test]
fn retry_failed_threepids_rereads() {
    let mut state = State::default();
    let mut outbox = Vec::new();
    state.load(&mut outbox);
    let cmds = session_cmds(std::mem::take(&mut outbox));
    let request = cmds
        .iter()
        .find(|cmd| matches!(cmd, SessionCmd::GetThreepids { .. }))
        .map(request_of)
        .unwrap_or_else(|| panic!("no read of the IDs in {cmds:?}"));
    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );
    assert!(matches!(state.threepids, Load::Failed));

    let _ = state.update(Message::Retry, &mut outbox);

    let cmds = session_cmds(outbox);
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    assert!(matches!(cmds[0], SessionCmd::GetThreepids { .. }));
}

#[test]
fn avatar_remove_failure_shows_error() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::RemoveAvatar, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );

    assert!(state.avatar_failed);
}

/// A state whose only third-party ID is this phone number.
fn with_phone() -> State {
    let (mut state, _) = loaded();
    state.threepids = Load::Loaded(rows(&[Threepid {
        medium: ThreepidMedium::Msisdn,
        address: "33612345678".to_owned(),
    }]));
    state
}

#[test]
fn phone_removal_is_asked_then_sent() {
    let mut state = with_phone();
    let mut outbox = Vec::new();

    let _ = state.update(Message::AskRemove(0), &mut outbox);
    assert!(outbox.is_empty());
    assert!(state.remove_asked.is_some());

    let _ = state.update(Message::Remove(0), &mut outbox);
    match only(outbox) {
        SessionCmd::RemoveThreepid { threepid, .. } => {
            assert_eq!(threepid.medium, ThreepidMedium::Msisdn);
            assert_eq!(threepid.address, "33612345678");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn phone_removal_failure_is_shown_with_the_phones() {
    let mut state = with_phone();
    let mut outbox = Vec::new();
    let _ = state.update(Message::AskRemove(0), &mut outbox);
    let _ = state.update(Message::Remove(0), &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );

    assert_eq!(state.remove_failed, Some(ThreepidMedium::Msisdn));
}

#[test]
fn email_removal_failure_is_not_a_phone_failure() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::AskRemove(0), &mut outbox);
    let _ = state.update(Message::Remove(0), &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(request),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );

    assert_eq!(state.remove_failed, Some(ThreepidMedium::Email));
}

#[test]
fn save_name_answer_keeps_newer_draft() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::NameDraft("Bob".to_owned()), &mut outbox);
    let _ = state.update(Message::SaveName, &mut outbox);
    let request = request_of(&only(std::mem::take(&mut outbox)));
    let _ = state.update(Message::NameDraft("Bobby".to_owned()), &mut outbox);

    state.on_event(
        &Event::Session(SessionEvt::OwnProfile {
            request,
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }),
        &mut outbox,
    );

    assert_eq!(state.name_draft, "Bobby");
}

#[test]
fn save_name_is_refused_when_unchanged() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    let _ = state.update(Message::SaveName, &mut outbox);

    assert!(outbox.is_empty());
}

#[test]
fn save_name_is_refused_when_blank() {
    for blank in ["", "   "] {
        let (mut state, _) = loaded();
        let mut outbox = Vec::new();
        let _ = state.update(Message::NameDraft(blank.to_owned()), &mut outbox);

        let _ = state.update(Message::SaveName, &mut outbox);

        assert!(outbox.is_empty(), "no request for {blank:?}");
    }
}

#[test]
fn threepids_reload_failure_keeps_list() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    let _ = state.update(Message::AskRemove(0), &mut outbox);
    let _ = state.update(Message::Remove(0), &mut outbox);
    let removal = request_of(&only(std::mem::take(&mut outbox)));
    state.on_event(
        &Event::Session(SessionEvt::AccountDone { request: removal }),
        &mut outbox,
    );
    let reload = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Error {
            area: Area::Session,
            request: Some(reload),
            kind: ErrorKind::Network,
        },
        &mut outbox,
    );

    assert!(state.threepids_refresh_failed);
    assert!(matches!(&state.threepids, Load::Loaded(list) if list.len() == 1));

    let _ = state.update(Message::Retry, &mut outbox);

    let cmds = session_cmds(outbox);
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    assert!(matches!(cmds[0], SessionCmd::GetThreepids { .. }));
    assert!(!state.threepids_refresh_failed);
}

#[test]
fn picture_is_uploaded_and_removed() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    state.set_avatar(Some(("image/png".to_owned(), vec![1, 2])), &mut outbox);
    let upload = only(std::mem::take(&mut outbox));
    match &upload {
        SessionCmd::SetOwnAvatar {
            image: Some(image), ..
        } => {
            assert_eq!(image.mime, "image/png");
            assert_eq!(image.data, vec![1, 2]);
        }
        other => panic!("unexpected {other:?}"),
    }
    // The core answers the upload with the profile; the removal waits for that answer.
    state.on_event(
        &Event::Session(SessionEvt::OwnProfile {
            request: request_of(&upload),
            display_name: Some("Alice".to_owned()),
            avatar: None,
        }),
        &mut outbox,
    );

    let _ = state.update(Message::RemoveAvatar, &mut outbox);
    assert!(matches!(
        only(outbox),
        SessionCmd::SetOwnAvatar { image: None, .. }
    ));
}

#[test]
fn new_picture_from_the_core_is_the_one_shown() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();
    state.set_avatar(Some(("a.png".to_owned(), vec![1, 2])), &mut outbox);
    let upload = request_of(&only(std::mem::take(&mut outbox)));

    state.on_event(
        &Event::Session(SessionEvt::OwnProfile {
            request: upload,
            display_name: Some("Alice".to_owned()),
            avatar: Some(MxcUri::from("mxc://example.org/new")),
        }),
        &mut outbox,
    );

    match &state.profile {
        Load::Loaded(profile) => {
            assert_eq!(profile.avatar, Some(MxcUri::from("mxc://example.org/new")));
            assert!(profile.has_avatar);
        }
        other => panic!("profile not loaded: {other:?}"),
    }
}

#[test]
fn unusable_picture_is_reported_without_a_command() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    state.set_avatar(None, &mut outbox);

    assert!(outbox.is_empty());
    assert!(state.avatar_failed);
}

#[test]
fn copy_is_an_intent() {
    let mut state = State::default();

    let intent = state.update(
        Message::Copy("@alice:lattice.test".to_owned()),
        &mut Vec::new(),
    );

    assert_eq!(intent, Some(Intent::Copy("@alice:lattice.test".to_owned())));
}

#[test]
fn a_change_waits_for_its_answer() {
    let (mut state, _) = loaded();
    let mut outbox = Vec::new();

    let _ = state.update(Message::AddEmail, &mut outbox);
    let _ = state.update(
        Message::EmailDraft("bob@example.org".to_owned()),
        &mut outbox,
    );
    let _ = state.update(Message::AddEmail, &mut outbox);
    let _ = state.update(Message::AddEmail, &mut outbox);

    assert_eq!(session_cmds(outbox).len(), 1);
}

#[test]
fn passwords_are_hidden_in_debug_output() {
    let mut state = State::default();
    let mut outbox = Vec::new();
    let _ = state.update(Message::CurrentPassword(secret("hunter2")), &mut outbox);

    assert!(!format!("{:?}", Message::CurrentPassword(secret("hunter2"))).contains("hunter2"));
    assert!(!format!("{:?}", Message::EmailPassword(secret("hunter2"))).contains("hunter2"));
    assert!(!format!("{state:?}").contains("hunter2"));
}

#[test]
fn addresses_are_checked() {
    assert!(is_email("alice@example.org"));
    assert!(is_email("a@b.c"));
    assert!(!is_email("alice@"));
    assert!(!is_email("@example.org"));
    assert!(!is_email("alice example.org"));
    assert!(!is_email("alice@example"));
    assert!(!is_email("alice@example."));
    assert!(!is_email("alice@@example.org"));
    assert!(!is_email("alice"));
}
