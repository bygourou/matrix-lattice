use lattice_core::api::Area;
use lattice_core::api::session::{QR_GRANT_NEEDS_CROSS_SIGNING, QrGrantProgress};

use super::*;

/// The current device of the test list.
const CURRENT: &str = "CURRENT";

/// The other devices of the test list.
const BOB: &str = "BOB1";
const CAROL: &str = "CAROL2";

/// A device with `name`, of the given verification.
fn own(id: &str, name: Option<&str>, verification: DeviceVerification) -> OwnDevice {
    OwnDevice {
        id: DeviceId::from(id),
        name: name.map(str::to_owned),
        last_seen_ip: None,
        last_seen_ms: None,
        verification,
    }
}

/// The list: the current device and two others, with `manage_url` for OIDC accounts.
fn devices(manage_url: Option<&str>) -> OwnDevices {
    OwnDevices {
        current: DeviceId::from(CURRENT),
        devices: vec![
            own(
                CURRENT,
                Some("Alice's desktop"),
                DeviceVerification::Verified,
            ),
            own(BOB, Some("Bob's laptop"), DeviceVerification::Unverified),
            own(CAROL, None, DeviceVerification::Unknown),
        ],
        manage_url: manage_url.map(str::to_owned),
    }
}

/// The request of the single command of `out`, which must be a read of the devices.
fn get_request(out: &[Command]) -> RequestId {
    match out {
        [Command::Session(SessionCmd::GetDevices { request })] => *request,
        other => panic!("expected GetDevices, got {other:?}"),
    }
}

/// A tab whose list was read as `list`.
fn listed_with(list: OwnDevices) -> State {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    state.on_event(
        &Event::Session(SessionEvt::Devices {
            request,
            devices: list,
        }),
        &mut out,
    );
    state
}

/// A tab whose list was read as [`devices`] without OIDC.
fn listed_state() -> State {
    listed_with(devices(None))
}

fn session_error(request: RequestId, kind: ErrorKind) -> Event {
    Event::Error {
        area: Area::Session,
        request: Some(request),
        kind,
    }
}

#[test]
fn load_sends_get_devices() {
    let mut state = State::default();
    let mut out = Vec::new();

    state.load(&mut out);

    let request = get_request(&out);
    assert!(matches!(state.status, Status::Loading(pending) if pending == request));
}

#[test]
fn devices_shown_after_answer() {
    let state = listed_state();

    let Status::Loaded(list) = &state.status else {
        panic!("the list is not loaded");
    };
    assert_eq!(list.devices.len(), 3);
    assert_eq!(list.current, DeviceId::from(CURRENT));
}

#[test]
fn answer_clears_selection() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
    state.update(Message::AskSignOut, &mut out);
    state.load(&mut out);
    let request = get_request(&out);

    state.on_event(
        &Event::Session(SessionEvt::Devices {
            request,
            devices: devices(None),
        }),
        &mut out,
    );

    assert!(state.selected.is_empty());
}

#[test]
fn sign_out_sends_selected_ids_and_password() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
    state.update(Message::AskSignOut, &mut out);
    state.update(
        Message::SignOutPassword(Password("hunter2".to_owned())),
        &mut out,
    );

    state.update(Message::ConfirmSignOut, &mut out);

    match out.as_slice() {
        [
            Command::Session(SessionCmd::SignOutDevices {
                devices, password, ..
            }),
        ] => {
            assert_eq!(devices, &[DeviceId::from(BOB)]);
            assert_eq!(password, &Password("hunter2".to_owned()));
        }
        other => panic!("expected SignOutDevices, got {other:?}"),
    }
}

#[test]
fn current_device_cannot_be_checked() {
    let mut state = listed_state();
    let mut out = Vec::new();

    state.update(Message::Toggle(DeviceId::from(CURRENT), true), &mut out);

    assert!(state.selected.is_empty());
}

#[test]
fn sign_out_all_selects_all_others() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::SignOutAll, &mut out);
    state.update(
        Message::SignOutPassword(Password("hunter2".to_owned())),
        &mut out,
    );

    state.update(Message::ConfirmSignOut, &mut out);

    assert_eq!(
        state.selected,
        HashSet::from([DeviceId::from(BOB), DeviceId::from(CAROL)])
    );
    match out.as_slice() {
        [Command::Session(SessionCmd::SignOutDevices { devices, .. })] => {
            assert_eq!(devices, &[DeviceId::from(BOB), DeviceId::from(CAROL)]);
        }
        other => panic!("expected SignOutDevices, got {other:?}"),
    }
}

#[test]
fn wrong_password_keeps_form_and_shows_error() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::SignOutAll, &mut out);
    state.update(
        Message::SignOutPassword(Password("nope".to_owned())),
        &mut out,
    );
    state.update(Message::ConfirmSignOut, &mut out);
    let request = match out.as_slice() {
        [Command::Session(SessionCmd::SignOutDevices { request, .. })] => *request,
        other => panic!("expected SignOutDevices, got {other:?}"),
    };
    out.clear();

    state.on_event(&session_error(request, ErrorKind::Auth), &mut out);

    let form = state.sign_out.as_ref().expect("the form stays open");
    assert_eq!(form.failure, Some(Failure::Wrong));
    assert_eq!(form.password, Password("nope".to_owned()));
    assert!(matches!(state.status, Status::Loaded(_)));
    assert!(state.sign_out_request.is_none());
}

#[test]
fn other_sign_out_error_shows_generic_failure() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::SignOutAll, &mut out);
    state.update(
        Message::SignOutPassword(Password("pw".to_owned())),
        &mut out,
    );
    state.update(Message::ConfirmSignOut, &mut out);
    let request = match out.as_slice() {
        [Command::Session(SessionCmd::SignOutDevices { request, .. })] => *request,
        other => panic!("expected SignOutDevices, got {other:?}"),
    };

    state.on_event(&session_error(request, ErrorKind::Network), &mut out);

    let form = state.sign_out.as_ref().expect("the form stays open");
    assert_eq!(form.failure, Some(Failure::Other));
}

#[test]
fn rename_sends_trimmed_name() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
    state.update(Message::RenameDraft("  Work laptop  ".to_owned()), &mut out);

    state.update(Message::SaveRename, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::RenameDevice { device, name, .. })]
            if *device == DeviceId::from(BOB) && name == "Work laptop"
    ));
}

#[test]
fn blank_rename_is_disabled() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
    state.update(Message::RenameDraft("   ".to_owned()), &mut out);

    state.update(Message::SaveRename, &mut out);

    assert!(out.is_empty());
    assert!(state.rename_request.is_none());
}

#[test]
fn rename_error_marks_the_form() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
    state.update(Message::RenameDraft("Work".to_owned()), &mut out);
    state.update(Message::SaveRename, &mut out);
    let request = match out.as_slice() {
        [Command::Session(SessionCmd::RenameDevice { request, .. })] => *request,
        other => panic!("expected RenameDevice, got {other:?}"),
    };

    state.on_event(
        &session_error(request, ErrorKind::Other("refused".to_owned())),
        &mut out,
    );

    assert!(state.rename.as_ref().is_some_and(|rename| rename.failed));
    assert!(state.rename_request.is_none());
}

#[test]
fn oidc_shows_manage_and_sends_open_url() {
    let url = "https://auth.example.org/account/sessions";
    let mut state = listed_with(devices(Some(url)));
    let mut out = Vec::new();

    state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);
    state.update(Message::StartRename(DeviceId::from(BOB)), &mut out);
    state.update(Message::SignOutAll, &mut out);
    assert!(state.selected.is_empty());
    assert!(state.rename.is_none());
    assert!(state.sign_out.is_none());
    assert!(out.is_empty());

    state.update(Message::Manage, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::OpenUrl { url: sent })] if sent == url
    ));
}

#[test]
fn foreign_answers_ignored() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);

    state.on_event(
        &Event::Session(SessionEvt::Devices {
            request: RequestId::next(),
            devices: OwnDevices {
                current: DeviceId::from(CURRENT),
                devices: Vec::new(),
                manage_url: None,
            },
        }),
        &mut out,
    );
    state.on_event(
        &session_error(RequestId::next(), ErrorKind::Network),
        &mut out,
    );

    assert!(state.selected.contains(&DeviceId::from(BOB)));
    assert!(matches!(&state.status, Status::Loaded(list) if list.devices.len() == 3));
    assert!(state.sign_out.is_none());
    assert!(state.rename.is_none());
}

#[test]
fn remove_selects_only_that_device() {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::Toggle(DeviceId::from(CAROL), true), &mut out);

    state.update(Message::RemoveOne(DeviceId::from(BOB)), &mut out);

    assert_eq!(state.selected, HashSet::from([DeviceId::from(BOB)]));
    assert!(state.sign_out.is_some());
    assert!(out.is_empty());
}

#[test]
fn remove_ignores_the_current_device() {
    let mut state = listed_state();
    let mut out = Vec::new();

    state.update(Message::RemoveOne(DeviceId::from(CURRENT)), &mut out);

    assert!(state.sign_out.is_none());
    assert!(state.selected.is_empty());
}

#[test]
fn failed_load_retries() {
    let mut state = State::default();
    let mut out = Vec::new();
    state.load(&mut out);
    let request = get_request(&out);
    out.clear();

    state.on_event(&session_error(request, ErrorKind::Network), &mut out);
    assert!(matches!(state.status, Status::Failed));
    assert!(out.is_empty());

    state.update(Message::Retry, &mut out);

    let retry = get_request(&out);
    assert!(matches!(state.status, Status::Loading(pending) if pending == retry));
}

/// A tab with a link started: the request of its grant.
fn linking() -> (State, RequestId) {
    let mut state = listed_state();
    let mut out = Vec::new();
    state.update(Message::StartLink, &mut out);
    let request = match out.as_slice() {
        [Command::Session(SessionCmd::GrantQrGenerate { request })] => *request,
        other => panic!("expected GrantQrGenerate, got {other:?}"),
    };
    (state, request)
}

/// A step of the grant `request`.
fn step(request: RequestId, progress: QrGrantProgress) -> Event {
    Event::Session(SessionEvt::QrGrantProgress { request, progress })
}

/// The stage of the open link, which must be open.
fn stage_of(state: &State) -> &qr_link::Stage {
    match state.link.as_ref() {
        Some(grant) => &grant.stage,
        None => panic!("the link is not open"),
    }
}

#[test]
fn hidden_link_cannot_be_started() {
    let mut state = listed_state();
    state.set_link_hidden(true);
    let mut out = Vec::new();

    state.update(Message::StartLink, &mut out);

    assert!(out.is_empty());
    assert!(state.link.is_none());
}

#[test]
fn button_starts_grant_generate() {
    let mut state = listed_state();
    let mut out = Vec::new();

    state.update(Message::StartLink, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::GrantQrGenerate { .. })]
    ));
    assert!(state.link.is_some());
    out.clear();

    state.update(Message::StartLink, &mut out);

    assert!(out.is_empty());
}

#[test]
fn qr_ready_shows_qr() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.on_event(
        &step(
            request,
            QrGrantProgress::QrReady {
                data: b"MATRIX".to_vec(),
            },
        ),
        &mut out,
    );

    assert_eq!(stage_of(&state), &qr_link::Stage::Ready);
    assert!(state.link.as_ref().is_some_and(|grant| grant.qr.is_some()));
}

#[test]
fn check_code_two_digits_only() {
    let (mut state, request) = linking();
    let mut out = Vec::new();
    state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);

    state.update(
        Message::LinkCheckCode(qr_link::CheckCode("1a2345".to_owned())),
        &mut out,
    );
    assert_eq!(
        state.link.as_ref().map(|grant| grant.check_code.as_str()),
        Some("12")
    );
    state.update(
        Message::LinkCheckCode(qr_link::CheckCode("7".to_owned())),
        &mut out,
    );
    state.update(Message::SubmitLinkCode, &mut out);
    assert!(out.is_empty());

    state.update(
        Message::LinkCheckCode(qr_link::CheckCode("07".to_owned())),
        &mut out,
    );
    state.update(Message::SubmitLinkCode, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::GrantQrCheckCode {
            code: 7,
            ..
        })]
    ));
}

#[test]
fn single_submit() {
    let (mut state, request) = linking();
    let mut out = Vec::new();
    state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);
    state.update(
        Message::LinkCheckCode(qr_link::CheckCode("42".to_owned())),
        &mut out,
    );

    state.update(Message::SubmitLinkCode, &mut out);
    state.update(Message::SubmitLinkCode, &mut out);

    assert_eq!(out.len(), 1);
    assert_eq!(stage_of(&state), &qr_link::Stage::Checking);
}

#[test]
fn cancel_once() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.update(Message::CancelLink, &mut out);
    state.update(Message::CancelLink, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::CancelLogin { login })] if *login == request
    ));
    assert_eq!(stage_of(&state), &qr_link::Stage::Cancelling);
    out.clear();

    state.on_event(
        &Event::Session(SessionEvt::LoginCancelled { request }),
        &mut out,
    );

    assert!(state.link.is_none());
    assert!(out.is_empty());
}

#[test]
fn leave_cancels_an_open_link() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.leave(&mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::CancelLogin { login })] if *login == request
    ));
    assert!(state.link.is_none());
    out.clear();

    state.leave(&mut out);

    assert!(out.is_empty());
}

#[test]
fn waiting_for_auth_opens_url_then_continue() {
    let url = "https://auth.example.org/device";
    let (mut state, request) = linking();
    let mut out = Vec::new();
    state.on_event(
        &step(
            request,
            QrGrantProgress::WaitingForAuth {
                uri: url.to_owned(),
            },
        ),
        &mut out,
    );

    state.update(Message::OpenLinkApproval, &mut out);
    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::OpenUrl { url: sent })] if sent == url
    ));
    out.clear();

    state.update(Message::LinkApproved, &mut out);
    state.update(Message::LinkApproved, &mut out);

    assert!(matches!(
        out.as_slice(),
        [Command::Session(SessionCmd::GrantQrContinue { login })] if *login == request
    ));
}

#[test]
fn approve_before_the_page_is_opened_sends_nothing() {
    let (mut state, request) = linking();
    let mut out = Vec::new();
    state.on_event(
        &step(
            request,
            QrGrantProgress::WaitingForAuth {
                uri: "https://auth.example.org/device".to_owned(),
            },
        ),
        &mut out,
    );

    state.update(Message::LinkApproved, &mut out);

    assert!(out.is_empty());
    assert!(state.link.as_ref().is_some_and(|grant| !grant.continued));
}

#[test]
fn cancel_then_error_closes_the_link() {
    let (mut state, request) = linking();
    let mut out = Vec::new();
    state.update(Message::CancelLink, &mut out);
    out.clear();

    state.on_event(&session_error(request, ErrorKind::Network), &mut out);

    assert!(state.link.is_none());
    assert!(out.is_empty());
}

#[test]
fn done_shows_success() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.on_event(
        &Event::Session(SessionEvt::QrGrantDone { request }),
        &mut out,
    );

    assert_eq!(stage_of(&state), &qr_link::Stage::Done);
    assert!(out.is_empty());

    state.update(Message::CloseLink, &mut out);

    assert!(state.link.is_none());
}

#[test]
fn needs_cross_signing_message() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.on_event(
        &session_error(
            request,
            ErrorKind::Other(QR_GRANT_NEEDS_CROSS_SIGNING.to_owned()),
        ),
        &mut out,
    );

    assert_eq!(
        stage_of(&state),
        &qr_link::Stage::Failed(qr_link::Failure::NeedsCrossSigning)
    );
}

#[test]
fn other_request_ignored() {
    let (mut state, _request) = linking();
    let mut out = Vec::new();

    state.on_event(
        &step(
            RequestId::next(),
            QrGrantProgress::QrReady {
                data: b"MATRIX".to_vec(),
            },
        ),
        &mut out,
    );
    state.on_event(
        &session_error(RequestId::next(), ErrorKind::Network),
        &mut out,
    );

    assert_eq!(stage_of(&state), &qr_link::Stage::Starting);
    assert!(out.is_empty());
}

#[test]
fn monotonic_progress() {
    let (mut state, request) = linking();
    let mut out = Vec::new();

    state.on_event(&step(request, QrGrantProgress::QrScanned), &mut out);
    state.on_event(
        &step(
            request,
            QrGrantProgress::QrReady {
                data: b"MATRIX".to_vec(),
            },
        ),
        &mut out,
    );
    assert_eq!(stage_of(&state), &qr_link::Stage::Scanned);

    state.on_event(&step(request, QrGrantProgress::SyncingSecrets), &mut out);
    state.on_event(
        &step(
            request,
            QrGrantProgress::WaitingForAuth {
                uri: "https://auth.example.org/device".to_owned(),
            },
        ),
        &mut out,
    );

    assert_eq!(stage_of(&state), &qr_link::Stage::Syncing);
    assert!(out.is_empty());
}

#[test]
fn verify_on_another_device_targets_that_device() {
    let mut state = listed_state();
    let mut out = Vec::new();

    let intent = state.update(Message::Verify(DeviceId::from(BOB)), &mut out);

    assert_eq!(
        intent,
        Some(Intent::OpenVerification(Entry::VerifyOtherDevice {
            device: DeviceId::from(BOB),
            name: "Bob's laptop".to_owned(),
        }))
    );
    assert!(out.is_empty());
}

#[test]
fn verify_on_a_device_without_name_uses_its_id() {
    let mut state = listed_state();
    let mut out = Vec::new();

    let intent = state.update(Message::Verify(DeviceId::from(CAROL)), &mut out);

    assert_eq!(
        intent,
        Some(Intent::OpenVerification(Entry::VerifyOtherDevice {
            device: DeviceId::from(CAROL),
            name: CAROL.to_owned(),
        }))
    );
}

#[test]
fn verify_on_the_current_device_verifies_this_session() {
    let mut state = listed_state();
    let mut out = Vec::new();

    let intent = state.update(Message::Verify(DeviceId::from(CURRENT)), &mut out);

    assert_eq!(intent, Some(Intent::OpenVerification(Entry::VerifyDevice)));
    assert!(out.is_empty());
}

#[test]
fn only_unverified_devices_offer_verify() {
    assert!(offers_verify(DeviceVerification::Unverified));
    assert!(!offers_verify(DeviceVerification::Verified));
    assert!(!offers_verify(DeviceVerification::Unknown));
}

#[test]
fn other_messages_ask_nothing_of_the_dialog() {
    let mut state = listed_state();
    let mut out = Vec::new();

    let intent = state.update(Message::Toggle(DeviceId::from(BOB), true), &mut out);

    assert_eq!(intent, None);
}

/// A 200-character device name (one unbroken word) wraps; the buttons of its row keep
/// their size instead of being squeezed to 0 px.
#[test]
fn long_device_name_keeps_the_buttons_laid_out() {
    let long = "x".repeat(200);
    let state = listed_with(OwnDevices {
        current: DeviceId::from(CURRENT),
        devices: vec![
            own(
                CURRENT,
                Some("Alice's desktop"),
                DeviceVerification::Verified,
            ),
            own(BOB, Some(&long), DeviceVerification::Unverified),
        ],
        manage_url: None,
    });
    let mut sim = iced_test::simulator(state.view());
    for label in ["Verify", "Remove"] {
        let bounds = sim.find(label).expect("the button is shown").bounds();
        assert!(bounds.width > 0.0, "{label} keeps its width");
    }
}

/// A long name on another device is cut before the buttons of its row: its box is at the start
/// of the row and the name ends where the Verify button begins.
#[test]
fn long_other_device_name_ends_before_its_buttons() {
    let long = "x".repeat(200);
    let state = listed_with(OwnDevices {
        current: DeviceId::from(CURRENT),
        devices: vec![
            own(
                CURRENT,
                Some("Alice's desktop"),
                DeviceVerification::Verified,
            ),
            own(BOB, Some(&long), DeviceVerification::Unverified),
        ],
        manage_url: None,
    });
    let mut sim = iced_test::simulator(state.view());
    let name = sim.find(long.as_str()).expect("the name is shown").bounds();
    let verify = sim.find("Verify").expect("the button is shown").bounds();
    assert!(
        name.x + name.width <= verify.x + 0.5,
        "the name runs to {} px, over the Verify button at {} px",
        name.x + name.width,
        verify.x
    );
}
