//! Gallery page of the verification and recovery dialogs (W6, task 6.6). The page keeps the
//! dialog state: its messages (clicks, typed text) are applied to it, and the commands it
//! queues are answered by a fake core, as the app would answer them. Fixtures are plain
//! `lattice_core::api` data; no network.

use iced::Element;
use lattice_core::api::crypto::{SasEmoji, SecretString, VerificationPhase};
use lattice_core::api::{Area, Command, CryptoCmd, CryptoEvt, ErrorKind, Event, RequestId};
use ui::screens::verification::{Entry, Message, State};

use crate::fixtures::screens::verification as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default` (choose a way to verify), `waiting` (the other device
/// has not answered), `sas` (emoji), `sas_decimals`, `done`, `mismatched`, `cancelled`,
/// `ended` (the flow was not found), `failed` (the core failed the flow), `incoming` (a
/// request from another device, accepted), `recovery_needed` (verified, recovery key asked),
/// `enter_key`, `enter_key_error` (a rejected key), `enter_key_restoring` (the key was sent, the core
/// restores the keys), `recovery_progress`, `recovery_key` (the
/// new key, once), `reset_password` and `reset_browser`.
pub fn page() -> Page {
    Page {
        name: "verification",
        fixtures: &[
            "default",
            "waiting",
            "sas",
            "sas_decimals",
            "done",
            "mismatched",
            "cancelled",
            "ended",
            "failed",
            "incoming",
            "recovery_needed",
            "enter_key",
            "enter_key_error",
            "enter_key_restoring",
            "recovery_progress",
            "recovery_key",
            "reset_password",
            "reset_browser",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let state = match fixture {
        "waiting" => started(),
        "sas" => in_sas(Some(fixtures::emoji())),
        "sas_decimals" => in_sas(None),
        "recovery_needed" => {
            let mut state = in_sas(Some(fixtures::emoji()));
            let _ = state.update(Message::SasMatch);
            let _ = state.take_outbox();
            state.on_event(&phase(VerificationPhase::Done));
            state.on_event(&Event::Crypto(CryptoEvt::RecoveryKeyNeeded {
                flow: fixtures::flow(),
            }));
            state
        }
        "done" => {
            let mut state = in_sas(Some(fixtures::emoji()));
            let _ = state.update(Message::SasMatch);
            let _ = state.take_outbox();
            state.on_event(&phase(VerificationPhase::Done));
            state
        }
        "mismatched" => {
            let mut state = in_sas(Some(fixtures::emoji()));
            let _ = state.update(Message::SasMismatch);
            let _ = state.take_outbox();
            state.on_event(&phase(VerificationPhase::Mismatched));
            state
        }
        "cancelled" => {
            let mut state = started();
            state.on_event(&phase(VerificationPhase::Cancelled {
                reason: "The other side cancelled".to_owned(),
                code: "m.user".to_owned(),
                by_us: false,
            }));
            state
        }
        "ended" => {
            let mut state = started();
            state.on_event(&Event::Error {
                area: Area::Crypto,
                request: None,
                kind: ErrorKind::NotFound,
            });
            state
        }
        "failed" => {
            // The core fails the open flow without naming a request.
            let mut state = started();
            state.on_event(&Event::Error {
                area: Area::Crypto,
                request: None,
                kind: ErrorKind::Network,
            });
            state
        }
        "incoming" => {
            // Another device asked; the user accepted the request from the toast.
            let mut state = State::default();
            state.on_event(&Event::Crypto(CryptoEvt::VerificationRequested {
                flow: fixtures::flow(),
                we_started: false,
                self_verification: true,
                other_device: None,
            }));
            let _ = state.update(Message::AcceptIncoming(fixtures::flow()));
            let _ = settle(&mut state);
            state
        }
        "enter_key" => {
            let mut state = State::default();
            state.start(Entry::EnterRecoveryKey);
            state
        }
        "enter_key_error" => {
            let mut state = State::default();
            state.start(Entry::EnterRecoveryKey);
            let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(
                fixtures::WRONG_KEY,
            )));
            let _ = state.update(Message::SubmitRecoveryKey);
            answer_request(&mut state, |request| Event::Error {
                area: Area::Crypto,
                request: Some(request),
                kind: ErrorKind::Crypto,
            });
            state
        }
        "enter_key_restoring" => {
            let mut state = State::default();
            state.start(Entry::EnterRecoveryKey);
            let _ = state.update(Message::RecoveryKeyChanged(SecretString::from(
                fixtures::WRONG_KEY,
            )));
            let _ = state.update(Message::SubmitRecoveryKey);
            state
        }
        "recovery_progress" => {
            let mut state = State::default();
            state.start(Entry::SetUpRecovery);
            answer_request(&mut state, |request| {
                Event::Crypto(CryptoEvt::RecoveryProgress {
                    request,
                    step: lattice_core::api::crypto::RecoveryStep::BackingUp {
                        uploaded: 3,
                        total: 9,
                    },
                })
            });
            state
        }
        "recovery_key" => {
            let mut state = State::default();
            state.start(Entry::SetUpRecovery);
            answer_request(&mut state, |request| {
                Event::Crypto(CryptoEvt::RecoveryKey {
                    request,
                    key: fixtures::recovery_key(),
                })
            });
            state
        }
        "reset_password" => {
            let mut state = State::default();
            state.start(Entry::ResetIdentity);
            answer_request(&mut state, |request| {
                Event::Crypto(CryptoEvt::IdentityResetNeedsPassword { request })
            });
            state
        }
        "reset_browser" => {
            let mut state = State::default();
            state.start(Entry::ResetIdentity);
            answer_request(&mut state, |request| {
                Event::Crypto(CryptoEvt::IdentityResetNeedsBrowser { request })
            });
            state
        }
        _ => {
            let mut state = State::default();
            state.start(Entry::VerifyDevice);
            state
        }
    };
    Box::new(VerificationPage {
        state,
        log: Vec::new(),
    })
}

/// A device verification that asked the other device and got its answer: the flow is open,
/// and the other side has not accepted yet.
fn started() -> State {
    let mut state = State::default();
    state.start(Entry::VerifyDevice);
    let _ = state.update(Message::VerifyWithDevice);
    answer_request(&mut state, |request| {
        Event::Crypto(CryptoEvt::VerificationStarted {
            request,
            flow: fixtures::flow(),
        })
    });
    state
}

/// A verification that reached the SAS step, with `emojis` (or only the decimals).
fn in_sas(emojis: Option<Vec<SasEmoji>>) -> State {
    let mut state = started();
    state.on_event(&phase(VerificationPhase::Ready));
    // The start of the SAS is sent to the core; its answer is the keys.
    let _ = state.take_outbox();
    state.on_event(&Event::Crypto(CryptoEvt::SasKeys {
        flow: fixtures::flow(),
        emojis,
        decimals: fixtures::decimals(),
    }));
    state
}

/// Answers the one request the state queued, as the core would, with the event `answer`
/// builds for it.
fn answer_request(state: &mut State, answer: impl FnOnce(RequestId) -> Event) {
    let request = state.take_outbox().iter().find_map(request_of);
    if let Some(request) = request {
        state.on_event(&answer(request));
    }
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

/// A verification phase of the flow of the fixtures.
fn phase(phase: VerificationPhase) -> Event {
    Event::Crypto(CryptoEvt::VerificationState {
        flow: fixtures::flow(),
        phase,
    })
}

/// The core's answers to the commands the dialog queues. The answer to one command can start
/// the next step (the other side's ready phase starts the SAS), so answers are settled in
/// rounds.
fn answer(command: &Command) -> Vec<Event> {
    let Command::Crypto(command) = command else {
        return Vec::new();
    };
    match command {
        CryptoCmd::RequestVerification { request, .. } => vec![
            Event::Crypto(CryptoEvt::VerificationStarted {
                request: *request,
                flow: fixtures::flow(),
            }),
            phase(VerificationPhase::Ready),
        ],
        CryptoCmd::StartSas { .. } => vec![Event::Crypto(CryptoEvt::SasKeys {
            flow: fixtures::flow(),
            emojis: Some(fixtures::emoji()),
            decimals: fixtures::decimals(),
        })],
        CryptoCmd::ConfirmSas { .. } => vec![phase(VerificationPhase::Done)],
        CryptoCmd::SasMismatch { .. } => vec![phase(VerificationPhase::Mismatched)],
        CryptoCmd::AcceptVerification { .. } => vec![phase(VerificationPhase::Ready)],
        CryptoCmd::EnableRecovery { request, .. }
        | CryptoCmd::ChangeRecoveryKey { request, .. } => {
            vec![Event::Crypto(CryptoEvt::RecoveryKey {
                request: *request,
                key: fixtures::recovery_key(),
            })]
        }
        CryptoCmd::RecoverWithKey { request, key } if key.expose() == fixtures::RECOVERY_KEY => {
            vec![Event::Crypto(CryptoEvt::Recovered { request: *request })]
        }
        CryptoCmd::RecoverWithKey { request, .. } => vec![Event::Error {
            area: Area::Crypto,
            request: Some(*request),
            kind: ErrorKind::Crypto,
        }],
        CryptoCmd::ResetIdentity { request } => {
            vec![Event::Crypto(CryptoEvt::IdentityResetNeedsPassword {
                request: *request,
            })]
        }
        CryptoCmd::ResetIdentityPassword { request, .. } => {
            vec![Event::Crypto(CryptoEvt::IdentityResetDone {
                request: *request,
            })]
        }
        CryptoCmd::CancelIdentityReset { request } => {
            vec![Event::Crypto(CryptoEvt::IdentityResetCancelled {
                request: *request,
            })]
        }
        _ => Vec::new(),
    }
}

/// Answers the commands queued by the dialog, round by round, and returns their log.
fn settle(state: &mut State) -> Vec<String> {
    /// Bounds the rounds, in case an answer keeps queuing commands.
    const ROUNDS: usize = 8;
    let mut log = Vec::new();
    for _ in 0..ROUNDS {
        let commands = state.take_outbox();
        if commands.is_empty() {
            break;
        }
        for command in commands {
            log.push(format!("cmd: {command:?}"));
            for event in answer(&command) {
                state.on_event(&event);
            }
        }
    }
    log
}

/// The page: the dialog, its messages wrapped as [`PageMsg`], and the log of its commands
/// and of what it asks the app to do.
struct VerificationPage {
    state: State,
    /// Commands and intents since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for VerificationPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        let settled = settle(&mut self.state);
        self.log.extend(settled);
        for intent in self.state.take_intents() {
            self.log.push(format!("intent: {intent:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// Runs `script` on the default page.
    fn scripted(script: &str) -> String {
        let mut page = build("default");
        harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn sas_shows_the_seven_emoji_names() {
        let out = dump("sas");
        for name in ["Dog", "Cat", "Lion", "Horse", "Unicorn", "Pig", "Elephant"] {
            assert!(out.contains(name), "{name} missing from:\n{out}");
        }
        assert!(out.contains("They match"), "{out}");
    }

    #[test]
    fn sas_decimals_shows_the_numbers() {
        let out = dump("sas_decimals");
        assert!(out.contains("123 456 789"), "{out}");
        assert!(!out.contains("Elephant"), "{out}");
    }

    #[test]
    fn waiting_says_the_other_device_has_not_answered() {
        let out = dump("waiting");
        assert!(
            out.contains("Waiting for the other device to accept"),
            "{out}"
        );
    }

    #[test]
    fn done_says_the_session_is_verified() {
        let out = dump("done");
        assert!(out.contains("This session is verified."), "{out}");
    }

    #[test]
    fn recovery_needed_after_verification_asks_for_the_key() {
        let out = dump("recovery_needed");
        assert!(out.contains("Enter your recovery key"), "{out}");
        assert!(!out.contains("This session is verified."), "{out}");
    }

    #[test]
    fn mismatched_warns_about_interception() {
        let out = dump("mismatched");
        assert!(out.contains("Someone may be trying to intercept"), "{out}");
    }

    #[test]
    fn cancelled_by_them_says_so() {
        let out = dump("cancelled");
        assert!(
            out.contains("The other side cancelled the verification."),
            "{out}"
        );
        assert!(out.contains("Try again"), "{out}");
    }

    #[test]
    fn ended_says_the_verification_ended() {
        let out = dump("ended");
        assert!(out.contains("The verification ended."), "{out}");
        assert!(out.contains("Try again"), "{out}");
    }

    #[test]
    fn script_try_again_restarts_the_verification() {
        let mut page = build("cancelled");
        let out =
            harness::transcript(page.as_mut(), Some("click \"Try again\"\n")).expect("script");
        assert!(out.contains("cmd: Crypto(RequestVerification"), "{out}");
        assert!(out.contains("Dog"), "{out}");
    }

    #[test]
    fn rejected_key_shows_the_error() {
        let out = dump("enter_key_error");
        assert!(out.contains("That recovery key is not valid"), "{out}");
    }

    #[test]
    fn sent_key_shows_the_restoring_line() {
        let out = dump("enter_key_restoring");
        assert!(out.contains("Restoring keys from backup"), "{out}");
        // Before the key is sent, there is no such line.
        assert!(
            !dump("enter_key").contains("Restoring keys from backup"),
            "the line shows before the key is sent"
        );
    }

    #[test]
    fn recovery_progress_counts_the_keys() {
        let out = dump("recovery_progress");
        assert!(out.contains("Backing up keys: 3 of 9"), "{out}");
    }

    #[test]
    fn recovery_key_shows_the_key_text() {
        let out = dump("recovery_key");
        assert!(out.contains(fixtures::RECOVERY_KEY), "{out}");
    }

    #[test]
    fn reset_browser_says_to_continue_in_the_browser() {
        let out = dump("reset_browser");
        assert!(
            out.contains("Continue the reset in your browser, then come back."),
            "{out}"
        );
    }

    #[test]
    fn script_verify_with_device_reaches_the_emoji() {
        let out = scripted("click \"Verify with another device\"\n");
        assert!(out.contains("cmd: Crypto(RequestVerification"), "{out}");
        assert!(out.contains("Dog"), "{out}");
    }

    #[test]
    fn script_cancel_closes_the_dialog() {
        let out = scripted("click \"Cancel\"\n");
        assert!(out.contains("intent: Close"), "{out}");
    }

    #[test]
    fn failed_says_something_went_wrong_and_closes() {
        let out = dump("failed");
        assert!(out.contains("Something went wrong. Try again."), "{out}");
        assert!(out.contains("Close"), "{out}");
        assert!(
            !out.contains("Cancel"),
            "a failed flow has no cancel: {out}"
        );
    }

    #[test]
    fn incoming_accepted_shows_the_working_step() {
        let out = dump("incoming");
        assert!(out.contains("Working…"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn script_cant_confirm_asks_for_the_password() {
        // The warning comes first; the reset starts on its button.
        let out = scripted("click \"Can't confirm?\"\nclick \"Reset identity\"\n");
        assert!(out.contains("will be kept"), "{out}");
        assert!(out.contains("cmd: Crypto(ResetIdentity"), "{out}");
        assert!(out.contains("Confirm your password"), "{out}");
    }
}
