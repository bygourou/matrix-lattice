use lattice_core::api::Area;

use super::*;

/// The recovery key the tests type.
const KEY: &str = "EsTj 3kWq 9Lm2 Rx7P 8vBn Q4Hd 1cYf Zk6A";

fn flow() -> VerificationFlow {
    VerificationFlow {
        user: UserId::from("@bob:example.org"),
        flow_id: "$flow".to_owned(),
    }
}

/// Another flow with the same user.
fn other_flow() -> VerificationFlow {
    VerificationFlow {
        user: UserId::from("@bob:example.org"),
        flow_id: "$other".to_owned(),
    }
}

/// The seven emoji of a SAS, with their English names.
fn emoji() -> Vec<SasEmoji> {
    [
        ("🐶", "Dog"),
        ("🐱", "Cat"),
        ("🦁", "Lion"),
        ("🐴", "Horse"),
        ("🦄", "Unicorn"),
        ("🐷", "Pig"),
        ("🐘", "Elephant"),
    ]
    .into_iter()
    .map(|(symbol, description)| SasEmoji {
        symbol: symbol.to_owned(),
        description: description.to_owned(),
    })
    .collect()
}

/// The request a command waits for, if it carries one.
fn request_of(command: &Command) -> Option<RequestId> {
    match command {
        Command::Crypto(
            CryptoCmd::RequestVerification { request, .. }
            | CryptoCmd::EnableRecovery { request, .. }
            | CryptoCmd::ChangeRecoveryKey { request, .. }
            | CryptoCmd::RecoverWithKey { request, .. }
            | CryptoCmd::ResetIdentity { request }
            | CryptoCmd::ResetIdentityPassword { request, .. }
            | CryptoCmd::CancelIdentityReset { request },
        ) => Some(*request),
        _ => None,
    }
}

/// The request of the command queued last (the outbox is emptied).
fn queued_request(state: &mut State) -> RequestId {
    match state.take_outbox().iter().find_map(request_of) {
        Some(request) => request,
        None => panic!("no request was queued"),
    }
}

/// A device verification that reached the SAS step with the emoji shown.
fn in_sas() -> State {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    state.on_event(&Event::Crypto(CryptoEvt::SasKeys {
        flow: flow(),
        emojis: Some(emoji()),
        decimals: (1, 2, 3),
    }));
    state.take_outbox();
    state
}

/// A state that got an incoming request (its intent is still queued).
fn with_incoming() -> State {
    let mut state = State::default();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
        flow: flow(),
        we_started: false,
        self_verification: false,
        other_device: Some(DeviceId::from("ABCDEF")),
    }));
    state
}

/// A state on the key step of a set-up, with the key shown.
fn showing_key() -> State {
    let mut state = State::default();
    state.start(Entry::SetUpRecovery);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveryKey {
        request,
        key: SecretString::from(KEY),
    }));
    state
}

#[test]
fn verify_with_device_requests_verification() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: None,
                ..
            })]
        ),
        "{outbox:?}"
    );
    assert!(matches!(state.step, Step::Waiting));
}

#[test]
fn verify_user_requests_verification_with_the_user() {
    let mut state = State::default();
    state.start(Entry::VerifyUser(UserId::from("@bob:example.org")));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: Some(user),
                ..
            })] if *user == UserId::from("@bob:example.org")
        ),
        "{outbox:?}"
    );
    assert!(matches!(state.step, Step::Waiting));
    assert_eq!(
        state.title(),
        t!("w11-verify-user-title", user = "@bob:example.org")
    );
    assert!(!state.recovery_entry(), "a user check is not a recovery");
}

#[test]
fn verify_other_device_requests_only_that_device() {
    let mut state = State::default();
    state.start(Entry::VerifyOtherDevice {
        device: DeviceId::from("BOB1"),
        name: "Bob's laptop".to_owned(),
    });
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: None,
                device: Some(device),
                ..
            })] if *device == DeviceId::from("BOB1")
        ),
        "{outbox:?}"
    );
    assert!(matches!(state.step, Step::Waiting), "skips the choice");
    assert_eq!(
        device::waiting_text(&state),
        t!("w11-verify-waiting-device", device = "Bob's laptop")
    );
    assert!(!state.recovery_entry(), "a device check is not a recovery");
}

#[test]
fn verify_user_starts_the_sas_once_ready() {
    let mut state = State::default();
    state.start(Entry::VerifyUser(UserId::from("@bob:example.org")));
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Crypto(CryptoCmd::StartSas { flow: sent })] if *sent == flow()
    ));
}

#[test]
fn waiting_and_done_lines_name_the_user() {
    let mut state = State::default();
    state.start(Entry::VerifyUser(UserId::from("@bob:example.org")));
    assert_eq!(
        device::waiting_text(&state),
        t!("w11-verify-user-waiting", user = "@bob:example.org")
    );
    state.step = Step::Done(Finished::Verified);
    assert_eq!(
        device::done_text(&state),
        t!("w11-verify-user-done", user = "@bob:example.org")
    );

    let mut device_state = State::default();
    device_state.start(Entry::VerifyDevice);
    assert_eq!(device::waiting_text(&device_state), t!("w6-verify-waiting"));
    assert_eq!(device::done_text(&device_state), t!("w6-verify-done"));
}

#[test]
fn ready_starts_sas() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::StartSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
}

#[test]
fn repeated_ready_does_not_start_the_sas_twice() {
    let mut state = in_sas();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    assert!(state.take_outbox().is_empty());
    assert!(matches!(state.step, Step::Sas { .. }), "the emoji stay");
}

#[test]
fn sas_keys_show_seven_emoji() {
    let state = in_sas();
    match &state.step {
        Step::Sas {
            emojis: Some(list),
            decimals,
        } => {
            assert_eq!(list.len(), 7);
            assert_eq!(*decimals, (1, 2, 3));
        }
        other => panic!("expected the SAS step, got {other:?}"),
    }
    assert_eq!(state.title(), t!("w6-verify-emoji-title"));
}

#[test]
fn match_confirms_sas() {
    let mut state = in_sas();
    let _ = state.update(Message::SasMatch);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::ConfirmSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
}

#[test]
fn mismatch_sends_mismatch() {
    let mut state = in_sas();
    let _ = state.update(Message::SasMismatch);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::SasMismatch { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Mismatched,
    }));
    assert!(matches!(state.step, Step::Mismatched));
}

#[test]
fn sas_event_shows_the_sas_screen_whether_we_started_or_not() {
    // We started it: the SAS phase keeps the emoji on screen.
    let mut ours = in_sas();
    ours.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Sas,
    }));
    assert!(matches!(ours.step, Step::Sas { .. }), "the emoji stay");

    // They started it: it is accepted, then the emoji come with the keys.
    let mut theirs = with_incoming();
    let _ = theirs.update(Message::AcceptIncoming(flow()));
    let _ = theirs.take_outbox();
    for phase in [VerificationPhase::Ready, VerificationPhase::Sas] {
        theirs.on_event(&Event::Crypto(CryptoEvt::VerificationState {
            flow: flow(),
            phase,
        }));
    }
    theirs.on_event(&Event::Crypto(CryptoEvt::SasKeys {
        flow: flow(),
        emojis: Some(emoji()),
        decimals: (1, 2, 3),
    }));
    assert!(matches!(theirs.step, Step::Sas { .. }));
    let outbox = theirs.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::AcceptSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
}

#[test]
fn sas_started_by_them_is_accepted_once() {
    let mut state = with_incoming();
    let _ = state.update(Message::AcceptIncoming(flow()));
    let _ = state.take_outbox();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    assert!(
        state.take_outbox().is_empty(),
        "we did not start: no StartSas"
    );
    for _ in 0..2 {
        state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
            flow: flow(),
            phase: VerificationPhase::Sas,
        }));
    }
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::AcceptSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
}

#[test]
fn verification_requested_by_us_raises_no_toast() {
    let mut state = State::default();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
        flow: flow(),
        we_started: true,
        self_verification: true,
        other_device: None,
    }));
    assert!(state.take_intents().is_empty());
}

#[test]
fn incoming_request_raises_toast_intent() {
    let mut state = with_incoming();
    assert_eq!(
        state.take_intents(),
        vec![Intent::IncomingRequest {
            flow: flow(),
            from: "@bob:example.org (ABCDEF)".to_owned(),
        }]
    );
}

#[test]
fn accept_incoming_opens_dialog() {
    let mut state = with_incoming();
    state.take_intents();
    let _ = state.update(Message::AcceptIncoming(flow()));
    assert_eq!(
        state.take_intents(),
        vec![Intent::DismissIncoming(flow()), Intent::Open,]
    );
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::AcceptVerification { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
}

#[test]
fn accept_of_another_users_request_titles_the_dialog_with_the_user() {
    let mut state = with_incoming();
    let _ = state.update(Message::AcceptIncoming(flow()));
    assert_eq!(
        state.title(),
        t!("w11-verify-user-title", user = "@bob:example.org")
    );
}

#[test]
fn accept_of_our_own_device_request_titles_the_dialog_as_this_session() {
    let mut state = State::default();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
        flow: flow(),
        we_started: false,
        self_verification: true,
        other_device: Some(DeviceId::from("ABCDEF")),
    }));
    let _ = state.update(Message::AcceptIncoming(flow()));
    assert_eq!(state.title(), t!("w6-verify-title"));
}

#[test]
fn accept_incoming_cancels_the_open_flow_first() {
    let mut state = in_sas();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
        flow: other_flow(),
        we_started: false,
        self_verification: false,
        other_device: None,
    }));
    state.take_intents();
    let _ = state.update(Message::AcceptIncoming(other_flow()));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [
                Command::Crypto(CryptoCmd::CancelVerification { flow: cancelled }),
                Command::Crypto(CryptoCmd::AcceptVerification { flow: accepted }),
            ] if *cancelled == flow() && *accepted == other_flow()
        ),
        "{outbox:?}"
    );
    assert_eq!(
        state.take_intents(),
        vec![Intent::DismissIncoming(other_flow()), Intent::Open]
    );
}

#[test]
fn accept_is_ignored_while_the_key_is_shown() {
    let mut state = showing_key();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
        flow: flow(),
        we_started: false,
        self_verification: false,
        other_device: None,
    }));
    state.take_intents();
    let _ = state.update(Message::AcceptIncoming(flow()));
    assert!(matches!(state.step, Step::ShowKey));
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
}

#[test]
fn accept_of_a_cancelled_request_does_nothing() {
    let mut state = with_incoming();
    state.take_intents();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "user".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    }));
    assert_eq!(state.take_intents(), vec![Intent::DismissIncoming(flow())]);
    let _ = state.update(Message::AcceptIncoming(flow()));
    assert!(state.take_outbox().is_empty());
    assert!(state.take_intents().is_empty());
}

#[test]
fn decline_incoming_sends_cancel() {
    let mut state = with_incoming();
    state.take_intents();
    let _ = state.update(Message::DeclineIncoming(flow()));
    assert_eq!(
        state.take_outbox(),
        vec![Command::Crypto(CryptoCmd::CancelVerification {
            flow: flow()
        })]
    );
    assert_eq!(state.take_intents(), vec![Intent::DismissIncoming(flow())]);
    let _ = state.update(Message::DeclineIncoming(flow()));
    assert!(state.take_outbox().is_empty(), "declined once");
    assert!(state.take_intents().is_empty(), "dismissed once");
}

#[test]
fn incoming_request_ending_dismisses_it_once() {
    for phase in [
        VerificationPhase::Done,
        VerificationPhase::Mismatched,
        VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    ] {
        let mut state = with_incoming();
        state.take_intents();
        state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
            flow: flow(),
            phase: phase.clone(),
        }));
        assert_eq!(
            state.take_intents(),
            vec![Intent::DismissIncoming(flow())],
            "{phase:?}"
        );
        state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
            flow: flow(),
            phase,
        }));
        assert!(state.take_intents().is_empty(), "dismissed once");
    }
}

#[test]
fn stale_flow_events_are_ignored() {
    let mut state = in_sas();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: other_flow(),
        phase: VerificationPhase::Cancelled {
            reason: "user".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    }));
    state.on_event(&Event::Crypto(CryptoEvt::SasKeys {
        flow: other_flow(),
        emojis: None,
        decimals: (9, 9, 9),
    }));
    assert!(
        matches!(
            state.step,
            Step::Sas {
                emojis: Some(_),
                ..
            }
        ),
        "the flow in progress is untouched"
    );
}

#[test]
fn cancel_before_the_answer_cancels_the_flow_when_it_starts() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    let _ = state.update(Message::Cancel);
    assert!(matches!(state.step, Step::Idle));
    assert!(state.take_outbox().is_empty(), "no flow to cancel yet");
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    assert_eq!(
        state.take_outbox(),
        vec![Command::Crypto(CryptoCmd::CancelVerification {
            flow: flow()
        })]
    );
}

#[test]
fn dismiss_cancels_the_flow() {
    let mut state = in_sas();
    state.dismiss();
    assert_eq!(
        state.take_outbox(),
        vec![Command::Crypto(CryptoCmd::CancelVerification {
            flow: flow()
        })]
    );
    assert_eq!(state.take_intents(), vec![Intent::Close]);
}

#[test]
fn dismiss_is_refused_while_the_key_is_shown() {
    let mut state = showing_key();
    state.dismiss();
    assert!(matches!(state.step, Step::ShowKey));
    assert!(state.take_intents().is_empty());
    assert!(state.recovery_key.is_some(), "the key is kept");
}

#[test]
fn dismiss_is_refused_while_recovery_is_enabled() {
    let mut state = State::default();
    state.start(Entry::SetUpRecovery);
    state.dismiss();
    assert!(matches!(state.step, Step::RecoveryWorking));
    assert!(state.take_intents().is_empty());
}

#[test]
fn recovery_key_continue_sends_recover() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RecoverWithKey { key, .. })] if key.expose() == KEY
        ),
        "{outbox:?}"
    );
}

#[test]
fn wrong_key_is_rejected_in_place() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from("not a key")));
    let _ = state.update(Message::SubmitRecoveryKey);
    let request = queued_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Crypto,
    });
    assert!(matches!(
        state.step,
        Step::EnterKey {
            problem: Some(KeyProblem::Wrong)
        }
    ));
}

#[test]
fn key_check_failure_stays_on_the_key_step() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let request = queued_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(matches!(
        state.step,
        Step::EnterKey {
            problem: Some(KeyProblem::Other)
        }
    ));
    assert!(state.pending.is_none(), "the user can try again");
}

#[test]
fn error_of_another_request_is_ignored() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let _ = state.take_outbox();
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(RequestId::next()),
        kind: ErrorKind::Crypto,
    });
    assert!(matches!(state.step, Step::EnterKey { problem: None }));
    assert!(state.pending.is_some(), "our request is still waiting");
}

#[test]
fn error_without_request_fails_the_open_flow() {
    let mut state = in_sas();
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: None,
        kind: ErrorKind::Network,
    });
    assert!(matches!(state.step, Step::Failed));
    assert_eq!(
        state.take_outbox(),
        vec![Command::Crypto(CryptoCmd::CancelVerification {
            flow: flow()
        })]
    );
}

#[test]
fn cancelled_keeps_the_reason_and_code() {
    let mut state = in_sas();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The verification process timed out.".to_owned(),
            code: "m.timeout".to_owned(),
            by_us: false,
        },
    }));
    assert!(matches!(
        &state.step,
        Step::Cancelled { reason, code, by_us, by_user }
            if reason == "The verification process timed out."
                && code == "m.timeout"
                && !*by_us
                && !*by_user
    ));
    assert_eq!(
        device::cancelled_text(
            "The verification process timed out.",
            "m.timeout",
            false,
            false
        ),
        t!("w6-verify-cancelled-timeout")
    );
    assert_eq!(
        device::cancelled_text("A custom reason", "io.example.custom", false, false),
        "A custom reason"
    );
    assert_eq!(
        device::cancelled_text("", "io.example.custom", false, false),
        t!("w6-verify-ended")
    );
}

#[test]
fn automatic_cancel_by_our_side_when_both_started_says_so() {
    let mut state = in_sas();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: true,
        },
    }));
    assert!(matches!(
        &state.step,
        Step::Cancelled {
            by_us: true,
            by_user: false,
            ..
        }
    ));
    assert_eq!(
        device::cancelled_text(
            "The user cancelled the verification.",
            "m.user",
            true,
            false
        ),
        t!("w6-verify-cancelled-simultaneous")
    );
}

#[test]
fn user_action_makes_our_cancel_the_users_own() {
    let mut state = in_sas();
    let _ = state.update(Message::SasMismatch);
    let _ = state.take_outbox();
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: true,
        },
    }));
    assert!(matches!(
        &state.step,
        Step::Cancelled {
            by_us: true,
            by_user: true,
            ..
        }
    ));
    assert_eq!(
        device::cancelled_text("The user cancelled the verification.", "m.user", true, true),
        t!("w6-verify-cancelled-by-us")
    );
}

#[test]
fn not_found_for_the_flow_ends_it_without_cancelling() {
    let mut state = in_sas();
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: None,
        kind: ErrorKind::NotFound,
    });
    assert!(matches!(state.step, Step::Ended));
    assert!(
        state.take_outbox().is_empty(),
        "the flow is gone, nothing to cancel"
    );
}

#[test]
fn try_again_restarts_with_the_same_user() {
    let mut state = State::default();
    state.start(Entry::VerifyUser(UserId::from("@bob:example.org")));
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The verification process timed out.".to_owned(),
            code: "m.timeout".to_owned(),
            by_us: false,
        },
    }));
    let _ = state.update(Message::TryAgain);
    assert!(matches!(state.step, Step::Waiting));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: Some(user),
                device: None,
                ..
            })] if *user == UserId::from("@bob:example.org")
        ),
        "{outbox:?}"
    );
    assert_eq!(
        state.title(),
        t!("w11-verify-user-title", user = "@bob:example.org")
    );
}

#[test]
fn try_again_restarts_with_the_same_device() {
    let mut state = State::default();
    state.start(Entry::VerifyOtherDevice {
        device: DeviceId::from("BOB1"),
        name: "Bob's laptop".to_owned(),
    });
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The user cancelled the verification.".to_owned(),
            code: "m.user".to_owned(),
            by_us: false,
        },
    }));
    let _ = state.update(Message::TryAgain);
    assert!(matches!(state.step, Step::Waiting));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: None,
                device: Some(device),
                ..
            })] if *device == DeviceId::from("BOB1")
        ),
        "{outbox:?}"
    );
    assert_eq!(
        device::waiting_text(&state),
        t!("w11-verify-waiting-device", device = "Bob's laptop")
    );
}

#[test]
fn try_again_restarts_self_verification() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Cancelled {
            reason: "The verification ended.".to_owned(),
            code: "m.unknown_transaction".to_owned(),
            by_us: false,
        },
    }));
    let _ = state.update(Message::TryAgain);
    assert!(matches!(state.step, Step::Waiting));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::RequestVerification {
                user: None,
                device: None,
                ..
            })]
        ),
        "{outbox:?}"
    );
}

#[test]
fn peer_start_after_ready_accepts_and_shows_the_emoji() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Ready,
    }));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::StartSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
    // The peer's start wins the race: the core emits Sas instead of cancelling.
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Sas,
    }));
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::AcceptSas { flow: sent })] if *sent == flow()
        ),
        "{outbox:?}"
    );
    state.on_event(&Event::Crypto(CryptoEvt::SasKeys {
        flow: flow(),
        emojis: Some(emoji()),
        decimals: (1, 2, 3),
    }));
    assert!(matches!(
        state.step,
        Step::Sas {
            emojis: Some(_),
            ..
        }
    ));
}

#[test]
fn failed_reset_keeps_the_reset_title() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Network,
    });
    assert!(matches!(state.step, Step::Failed));
    assert_eq!(state.title(), t!("w6-recovery-reset-title"));
}

#[test]
fn save_recovery_key_queues_intent() {
    let mut state = showing_key();
    let _ = state.update(Message::SaveRecoveryKey);
    assert_eq!(state.take_intents(), vec![Intent::SaveRecoveryKey]);
    assert_eq!(state.recovery_key(), Some(KEY));
}

#[test]
fn recovery_key_is_none_when_not_shown() {
    assert_eq!(State::default().recovery_key(), None);
    let mut state = showing_key();
    let _ = state.update(Message::Close);
    assert_eq!(state.recovery_key(), None);
    // Nothing is shown any more: saving queues nothing.
    let _ = state.take_intents();
    let _ = state.update(Message::SaveRecoveryKey);
    assert!(state.take_intents().is_empty());
}

#[test]
fn set_up_shows_key_then_closes() {
    let mut state = State::default();
    state.start(Entry::SetUpRecovery);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveryProgress {
        request,
        step: RecoveryStep::BackingUp {
            uploaded: 3,
            total: 9,
        },
    }));
    state.on_event(&Event::Crypto(CryptoEvt::RecoveryKey {
        request,
        key: SecretString::from(KEY),
    }));
    assert!(matches!(state.step, Step::ShowKey));
    let _ = state.update(Message::Close);
    assert_eq!(state.take_intents(), vec![Intent::Close]);
    assert!(matches!(state.step, Step::Idle));
}

#[test]
fn set_up_over_an_existing_backup_asks_for_the_key() {
    let mut state = State::default();
    state.start(Entry::SetUpRecovery);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveryExists { request }));
    assert!(matches!(state.step, Step::EnterKey { problem: None }));
    assert!(matches!(state.entry, Some(Entry::EnterRecoveryKey)));
    assert!(state.recovery_key().is_none());
}

#[test]
fn close_forgets_the_key_and_the_password() {
    let mut state = showing_key();
    let _ = state.update(Message::Close);
    assert!(state.recovery_key.is_none());

    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
        request,
    }));
    let _ = state.update(Message::PasswordChanged(SecretString::from("hunter2")));
    let _ = state.update(Message::Cancel);
    assert!(state.password_input.is_empty());
}

#[test]
fn recovered_ends_in_done() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::Recovered { request }));
    assert!(matches!(state.step, Step::Done(Finished::Recovered)));
    assert_eq!(state.title(), t!("w6-recovery-enter-title"));
}

#[test]
fn recovered_unverified_ends_in_its_own_step() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveredUnverified { request }));
    assert!(matches!(
        state.step,
        Step::Done(Finished::RecoveredUnverified)
    ));
    assert!(state.pending.is_none());
    assert!(state.key_input.is_empty());
    assert_eq!(state.title(), t!("w6-recovery-enter-title"));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn recovered_unverified_for_another_request_is_ignored() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let _ = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveredUnverified {
        request: RequestId::next(),
    }));
    assert!(matches!(state.step, Step::EnterKey { problem: None }));
}

#[test]
fn recovered_unverified_reset_goes_through_the_reset_warning() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(KEY)));
    let _ = state.update(Message::SubmitRecoveryKey);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::RecoveredUnverified { request }));
    // The reset button sends the same message as "Can't confirm?": the warning comes first.
    let _ = state.update(Message::CantConfirm);
    assert!(matches!(state.step, Step::ResetConfirm));
    assert!(state.take_outbox().is_empty());
    let _ = state.update(Message::ConfirmReset);
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Crypto(CryptoCmd::ResetIdentity { .. })]
    ));
    assert!(matches!(state.step, Step::ResetWorking));
}

#[test]
fn reset_needs_password_shows_password_step() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
        request,
    }));
    assert!(matches!(
        state.step,
        Step::ResetPassword { rejected: false }
    ));
    let _ = state.update(Message::PasswordChanged(SecretString::from("hunter2")));
    let _ = state.update(Message::SubmitPassword);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::ResetIdentityPassword { request: sent, password })]
                if *sent == request && password.expose() == "hunter2"
        ),
        "{outbox:?}"
    );
}

#[test]
fn wrong_password_asks_again_on_the_same_request() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
        request,
    }));
    let _ = state.update(Message::PasswordChanged(SecretString::from("nope")));
    let _ = state.update(Message::SubmitPassword);
    let _ = state.take_outbox();
    state.on_event(&Event::Error {
        area: Area::Crypto,
        request: Some(request),
        kind: ErrorKind::Auth,
    });
    assert!(matches!(state.step, Step::ResetPassword { rejected: true }));
    let _ = state.update(Message::PasswordChanged(SecretString::from("hunter2")));
    let _ = state.update(Message::SubmitPassword);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::ResetIdentityPassword { request: sent, .. })]
                if *sent == request
        ),
        "{outbox:?}"
    );
}

#[test]
fn identity_reset_done_ends_in_done() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetDone { request }));
    assert!(matches!(state.step, Step::Done(Finished::Reset)));
    assert_eq!(state.title(), t!("w6-recovery-reset-title"));
}

#[test]
fn reset_in_the_browser_waits_for_the_approval() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsBrowser {
        request,
    }));
    assert!(matches!(state.step, Step::ResetBrowser));
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetDone { request }));
    assert!(matches!(state.step, Step::Done(Finished::Reset)));
}

#[test]
fn cant_confirm_warns_then_starts_the_identity_reset() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::CantConfirm);
    assert!(matches!(state.step, Step::ResetConfirm));
    assert!(state.take_outbox().is_empty());
    let _ = state.update(Message::ConfirmReset);
    assert!(matches!(state.step, Step::ResetWorking));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Crypto(CryptoCmd::ResetIdentity { .. })]
    ));
}

#[test]
fn forgot_recovery_key_warns_and_cancel_resets_nothing() {
    let mut state = State::default();
    state.start(Entry::EnterRecoveryKey);
    let _ = state.update(Message::ForgotRecoveryKey);
    assert!(matches!(state.step, Step::ResetConfirm));
    let _ = state.update(Message::Cancel);
    assert!(matches!(state.step, Step::Idle));
    assert!(state.take_outbox().is_empty());
}

#[test]
fn cancel_reset_sends_cancel() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
        request,
    }));
    let _ = state.update(Message::Cancel);
    let outbox = state.take_outbox();
    assert!(
        matches!(
            outbox.as_slice(),
            [Command::Crypto(CryptoCmd::CancelIdentityReset { request: sent })]
                if *sent == request
        ),
        "{outbox:?}"
    );
    assert_eq!(state.take_intents(), vec![Intent::Close]);
}

#[test]
fn leaving_a_reset_cancels_it() {
    let mut state = State::default();
    state.start(Entry::ResetIdentity);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::IdentityResetNeedsBrowser {
        request,
    }));
    state.start(Entry::VerifyDevice);
    assert_eq!(
        state.take_outbox(),
        vec![Command::Crypto(CryptoCmd::CancelIdentityReset { request })]
    );
}

#[test]
fn verified_device_asks_recovery_key_when_core_says_needed() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Done,
    }));
    assert!(matches!(state.step, Step::Done(Finished::Verified)));

    state.on_event(&Event::Crypto(CryptoEvt::RecoveryKeyNeeded {
        flow: flow(),
    }));

    assert!(matches!(state.step, Step::EnterKey { problem: None }));
    assert_eq!(state.entry, Some(Entry::EnterRecoveryKey));
    assert_eq!(state.title(), t!("w6-recovery-enter-title"));
}

#[test]
fn recovery_key_needed_before_done_prompts_when_verification_finishes() {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::RecoveryKeyNeeded {
        flow: flow(),
    }));
    assert!(matches!(state.step, Step::Waiting), "still waiting");

    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Done,
    }));

    assert!(matches!(state.step, Step::EnterKey { problem: None }));
    assert_eq!(state.entry, Some(Entry::EnterRecoveryKey));
}

#[test]
fn recovery_key_needed_does_not_replace_another_users_verification() {
    let mut state = State::default();
    state.start(Entry::VerifyUser(UserId::from("@bob:example.org")));
    let request = queued_request(&mut state);
    state.on_event(&Event::Crypto(CryptoEvt::VerificationStarted {
        request,
        flow: flow(),
    }));
    state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
        flow: flow(),
        phase: VerificationPhase::Done,
    }));

    state.on_event(&Event::Crypto(CryptoEvt::RecoveryKeyNeeded {
        flow: flow(),
    }));

    assert!(matches!(state.step, Step::Done(Finished::Verified)));
    assert_eq!(
        state.entry,
        Some(Entry::VerifyUser(UserId::from("@bob:example.org")))
    );
}
