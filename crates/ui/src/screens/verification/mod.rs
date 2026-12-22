//! Device verification and recovery dialogs (W6, 6.6): verify this device (another device or
//! the recovery key), SAS emoji, incoming requests, set up / change recovery and show the
//! recovery key, enter a recovery key, reset the identity.
//!
//! The screen never talks to the core. `update` and `on_event` queue [`Command`]s, the app
//! sends what [`State::take_outbox`] returns, and the core's answers come back to
//! [`State::on_event`]. `device` renders the verification steps, `recovery` the recovery key
//! and the identity reset.

mod device;
mod recovery;

use std::collections::HashMap;

use crate::theme::fonts::text;
use iced::widget::{Column, row};
use iced::{Color, Element, Task};
use lattice_core::api::crypto::{
    RecoveryStep, SasEmoji, SecretString, VerificationFlow, VerificationPhase,
};
use lattice_core::api::{
    Command, CryptoCmd, CryptoEvt, DeviceId, ErrorKind, Event, RequestId, UserId,
};

use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;

/// Where a flow starts when the app opens the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// Verify this device (shell banner "Verify this session").
    VerifyDevice,
    /// Set up recovery (shell banner "Set up recovery").
    SetUpRecovery,
    /// Enter the recovery key (shell banner "Enter recovery key").
    EnterRecoveryKey,
    /// Change the recovery key (user settings, Encryption).
    ChangeRecovery,
    /// Reset the cryptographic identity (user settings, Encryption; "forgot recovery key").
    ResetIdentity,
    /// Verify another user (right panel, F50): a request to the user, then the SAS.
    VerifyUser(UserId),
    /// Verify another of our devices (Sessions tab "Verify" button): a request to that device
    /// only, then the SAS. `name` is the device as the row shows it.
    VerifyOtherDevice {
        /// The device to verify.
        device: DeviceId,
        /// The device name shown in the waiting step.
        name: String,
    },
}

/// What the screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Show the dialog (an incoming request was accepted).
    Open,
    /// Hide the dialog (flow done or cancelled).
    Close,
    /// Another device or user asks to verify: show a toast whose actions send
    /// `Message::AcceptIncoming(flow)` / `Message::DeclineIncoming(flow)`.
    IncomingRequest {
        /// The flow, to send back with the toast's answer.
        flow: VerificationFlow,
        /// Who asks (user and device, as shown).
        from: String,
    },
    /// An incoming request is no longer offered (accepted, declined, or ended): the app
    /// dismisses its toast.
    DismissIncoming(VerificationFlow),
    /// Save the recovery key shown: the app asks where to save it, and reads the key with
    /// [`State::recovery_key`]. The key is not carried by the intent.
    SaveRecoveryKey,
}

/// Screen state. Not `Debug`: it holds the recovery key and the password as typed.
#[derive(Default)]
pub struct State {
    /// Where the dialog stands.
    step: Step,
    /// What the dialog was opened for (the title of the steps depends on it).
    entry: Option<Entry>,
    /// The verification flow in progress.
    flow: Option<VerificationFlow>,
    /// We sent the request, so we propose the SAS once the other side is ready.
    we_started: bool,
    /// We already accepted the SAS.
    sas_accepted: bool,
    /// The user asked to end the flow in progress (Cancel, Close, or "They don't match"),
    /// so a cancel by our side is theirs, not an automatic one (e.g. both sides starting).
    ended_by_user: bool,
    /// Requests from other devices or users, waiting for the toast's answer, by flow. A
    /// request that is cancelled before the answer leaves the map.
    incoming: HashMap<VerificationFlow, bool>,
    /// Requests we sent and then left before the core answered: their flow is cancelled
    /// when the answer (`VerificationStarted`) comes.
    cancel_on_start: Vec<RequestId>,
    /// The core request this step waits for.
    pending: Option<RequestId>,
    /// Verification succeeded, but the core says the recovery key is needed to fetch the
    /// private cross-signing keys.
    recovery_needed: bool,
    /// Progress of enabling recovery.
    progress: Option<RecoveryStep>,
    /// The new recovery key, shown once, never stored.
    recovery_key: Option<SecretString>,
    /// The recovery key as typed (the field keeps its own copy, see [`Message`]).
    key_input: String,
    /// The password as typed for the identity reset.
    password_input: String,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// What the screen asks the app to do.
    intents: Vec<Intent>,
}

/// Where the dialog stands.
#[derive(Debug, Clone, Default)]
enum Step {
    /// No flow.
    #[default]
    Idle,
    /// Verify this device: pick another device or the recovery key.
    Choose,
    /// Our request waits for the other side to accept.
    Waiting,
    /// The other side accepted: the SAS is being set up or confirmed.
    Working,
    /// Comparing the SAS: emoji, or decimals when the other side has no emoji.
    Sas {
        /// The seven emoji, when both sides support them.
        emojis: Option<Vec<SasEmoji>>,
        /// The three decimal numbers.
        decimals: (u16, u16, u16),
    },
    /// The flow or the step ended well.
    Done(Finished),
    /// The SAS did not match: the other party may not be who they claim.
    Mismatched,
    /// Ended without success.
    Cancelled {
        /// Why the SDK cancelled it, for when the code is unknown.
        reason: String,
        /// The SDK cancel code (for example `m.user` or `m.timeout`).
        code: String,
        /// `true`: we cancelled.
        by_us: bool,
        /// `true`: our side cancelled because the user asked (Cancel, Close, mismatch),
        /// not because the SDK cancelled both requests on its own.
        by_user: bool,
    },
    /// The flow ended before the step could go on (`ErrorKind::NotFound`).
    Ended,
    /// The core failed the step.
    Failed,
    /// The recovery key is entered, and the core refused it or failed.
    EnterKey {
        /// What went wrong with the last try, if anything.
        problem: Option<KeyProblem>,
    },
    /// Enabling or changing recovery: progress is shown.
    RecoveryWorking,
    /// The new recovery key, to copy before closing.
    ShowKey,
    /// Resetting the identity: waiting for the server.
    ResetWorking,
    /// Resetting the identity: the server wants the account password.
    ResetPassword {
        /// The server refused the password last time.
        rejected: bool,
    },
    /// Resetting the identity: approval is done in the browser.
    ResetBrowser,
    /// Before an identity reset asked from the dialog ("Can't confirm?", "Forgot recovery key?"):
    /// what the reset keeps and loses, with the destructive button.
    ResetConfirm,
}

/// What a finished step achieved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finished {
    /// This session is verified.
    Verified,
    /// The recovery key was accepted: secrets imported.
    Recovered,
    /// The recovery key unlocked the backup, but this device is still not cross-signed: the
    /// key storage does not match the account's current identity. Offers the identity reset.
    RecoveredUnverified,
    /// The identity was reset.
    Reset,
}

/// What went wrong with a recovery key try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyProblem {
    /// The core does not accept the key.
    Wrong,
    /// The key could not be checked (network, server).
    Other,
}

/// Screen messages.
///
/// Typed secrets travel as [`SecretString`], whose `Debug` does not print them. The text
/// fields get a copy of the text: iced's `text_input` keeps its own copy in the widget tree
/// (and the clipboard), which this screen cannot wipe. The copies held here are cleared when
/// the step ends.
#[derive(Debug, Clone)]
pub enum Message {
    /// The incoming request's "Verify" action, for its flow.
    AcceptIncoming(VerificationFlow),
    /// The incoming request's "Ignore" action, for its flow.
    DeclineIncoming(VerificationFlow),
    /// "Verify with another device" was pressed.
    VerifyWithDevice,
    /// "Use recovery key" was pressed.
    UseRecoveryKey,
    /// "Can't confirm?" was pressed: the reset warning is shown.
    CantConfirm,
    /// "Forgot recovery key?" was pressed under the key field: the reset warning is shown.
    ForgotRecoveryKey,
    /// The reset warning was confirmed: the identity reset starts.
    ConfirmReset,
    /// The recovery key field changed.
    RecoveryKeyChanged(SecretString),
    /// The recovery key was submitted (Continue, or Enter in the field).
    SubmitRecoveryKey,
    /// The password field changed.
    PasswordChanged(SecretString),
    /// The password was submitted (Continue, or Enter in the field).
    SubmitPassword,
    /// "They match": the SAS is confirmed.
    SasMatch,
    /// "They don't match": the SAS is rejected.
    SasMismatch,
    /// "Save" the recovery key: asks the app to save it to a file.
    SaveRecoveryKey,
    /// Cancel the step in progress: ends the flow or the reset, then closes.
    Cancel,
    /// Restarts the verification after a cancelled or ended flow, with the same target.
    TryAgain,
    /// Close the dialog.
    Close,
}

impl State {
    /// Starts a flow at `entry` (the app then shows the dialog). What was running is ended.
    pub fn start(&mut self, entry: Entry) {
        self.abandon();
        self.entry = Some(entry.clone());
        match entry {
            Entry::VerifyDevice => self.step = Step::Choose,
            Entry::VerifyUser(user) => self.request_verification(Some(user), None),
            Entry::VerifyOtherDevice { device, .. } => {
                self.request_verification(None, Some(device));
            }
            Entry::SetUpRecovery => self.request(
                |request| CryptoCmd::EnableRecovery {
                    request,
                    passphrase: None,
                },
                Step::RecoveryWorking,
            ),
            Entry::ChangeRecovery => self.request(
                |request| CryptoCmd::ChangeRecoveryKey {
                    request,
                    passphrase: None,
                },
                Step::RecoveryWorking,
            ),
            Entry::EnterRecoveryKey => self.step = Step::EnterKey { problem: None },
            Entry::ResetIdentity => self.request(
                |request| CryptoCmd::ResetIdentity { request },
                Step::ResetWorking,
            ),
        }
    }

    /// Title of the dialog for the current step.
    pub fn title(&self) -> String {
        match &self.step {
            Step::Idle => String::new(),
            Step::Sas { .. } => t!("w6-verify-emoji-title"),
            Step::ShowKey => t!("w6-recovery-key-title"),
            Step::Done(Finished::Recovered | Finished::RecoveredUnverified) => {
                t!("w6-recovery-enter-title")
            }
            Step::ResetConfirm => t!("w6-recovery-reset-title"),
            _ => entry_title(self.entry.as_ref()),
        }
    }

    /// Applies a core event (crypto status, verification and recovery progress, errors).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Crypto(evt) => self.on_crypto(evt),
            Event::Error { request, kind, .. } => self.on_error(*request, kind),
            _ => {}
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the screen asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// The new recovery key, while the step that shows it is on screen. `None` otherwise.
    pub fn recovery_key(&self) -> Option<&str> {
        match (&self.step, &self.recovery_key) {
            (Step::ShowKey, Some(key)) => Some(key.expose()),
            _ => None,
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AcceptIncoming(flow) => self.accept_incoming(&flow),
            Message::DeclineIncoming(flow) => self.decline_incoming(&flow),
            Message::VerifyWithDevice => {
                self.abandon();
                self.request_verification(None, None);
            }
            Message::UseRecoveryKey => self.step = Step::EnterKey { problem: None },
            Message::CantConfirm | Message::ForgotRecoveryKey => {
                self.abandon();
                self.key_input.clear();
                self.step = Step::ResetConfirm;
            }
            Message::ConfirmReset => {
                if matches!(self.step, Step::ResetConfirm) {
                    self.start(Entry::ResetIdentity);
                }
            }
            Message::RecoveryKeyChanged(key) => self.key_input = key.expose().to_owned(),
            Message::SubmitRecoveryKey => self.submit_recovery_key(),
            Message::PasswordChanged(password) => {
                self.password_input = password.expose().to_owned();
            }
            Message::SubmitPassword => self.submit_password(),
            Message::SasMatch => {
                if matches!(self.step, Step::Sas { .. }) {
                    self.queue_on_flow(|flow| CryptoCmd::ConfirmSas { flow });
                    self.step = Step::Working;
                }
            }
            Message::SasMismatch => {
                if matches!(self.step, Step::Sas { .. }) {
                    self.ended_by_user = true;
                    self.queue_on_flow(|flow| CryptoCmd::SasMismatch { flow });
                    self.step = Step::Working;
                }
            }
            Message::SaveRecoveryKey => self.save_key(),
            Message::TryAgain => self.try_again(),
            Message::Cancel | Message::Close => self.close(),
        }
        Task::none()
    }

    /// Renders the current step (the app wraps it in a modal titled [`State::title`]).
    pub fn view(&self) -> Element<'_, Message> {
        match &self.step {
            Step::Idle => Column::new().into(),
            Step::Failed if self.recovery_entry() => recovery::view(self),
            Step::EnterKey { .. }
            | Step::RecoveryWorking
            | Step::ShowKey
            | Step::ResetWorking
            | Step::ResetPassword { .. }
            | Step::ResetBrowser
            | Step::ResetConfirm
            | Step::Done(Finished::Recovered | Finished::RecoveredUnverified | Finished::Reset) => {
                recovery::view(self)
            }
            _ => device::view(self),
        }
    }

    /// The user closes the dialog (Escape, the window's close button). Refused while the new
    /// recovery key is shown or being created: the key has to be saved first, and the progress
    /// cannot be stopped. Otherwise the same as Cancel.
    pub fn dismiss(&mut self) {
        if !self.locked() {
            self.close();
        }
    }

    /// Applies a crypto event. Answers count only for the pending request or the flow in
    /// progress; anything else is ignored.
    fn on_crypto(&mut self, evt: &CryptoEvt) {
        match evt {
            CryptoEvt::VerificationRequested {
                flow,
                we_started: false,
                self_verification,
                other_device,
                ..
            } => {
                let from = incoming_text(&flow.user, other_device.as_ref());
                self.incoming.insert(flow.clone(), *self_verification);
                self.intents.push(Intent::IncomingRequest {
                    flow: flow.clone(),
                    from,
                });
            }
            // We left the request before the core answered: cancel the flow it opened.
            CryptoEvt::VerificationStarted { request, flow }
                if self.cancel_on_start.contains(request) =>
            {
                self.cancel_on_start.retain(|id| id != request);
                self.outbox
                    .push(Command::Crypto(CryptoCmd::CancelVerification {
                        flow: flow.clone(),
                    }));
            }
            CryptoEvt::VerificationStarted { request, flow } if self.pending == Some(*request) => {
                self.pending = None;
                self.flow = Some(flow.clone());
            }
            CryptoEvt::VerificationState { flow, phase } => {
                // A request that ended before we answered it is no longer offered.
                if matches!(
                    phase,
                    VerificationPhase::Done
                        | VerificationPhase::Mismatched
                        | VerificationPhase::Cancelled { .. }
                ) && self.incoming.remove(flow).is_some()
                {
                    self.intents.push(Intent::DismissIncoming(flow.clone()));
                }
                if self.is_flow(flow) {
                    self.on_phase(phase);
                }
            }
            CryptoEvt::SasKeys {
                flow,
                emojis,
                decimals,
            } if self.is_flow(flow) => {
                self.step = Step::Sas {
                    emojis: emojis.clone(),
                    decimals: *decimals,
                };
            }
            CryptoEvt::RecoveryProgress { request, step } if self.pending == Some(*request) => {
                self.progress = Some(*step);
            }
            CryptoEvt::RecoveryKey { request, key } if self.pending == Some(*request) => {
                self.pending = None;
                self.progress = None;
                self.recovery_key = Some(key.clone());
                self.step = Step::ShowKey;
            }
            // A backup is on the server (set up elsewhere): the existing key is asked for, as Element
            // does. "Forgot recovery key?" on that step leads to the identity reset.
            CryptoEvt::RecoveryExists { request } if self.pending == Some(*request) => {
                self.pending = None;
                self.progress = None;
                self.entry = Some(Entry::EnterRecoveryKey);
                self.key_input.clear();
                self.step = Step::EnterKey { problem: None };
            }
            CryptoEvt::Recovered { request } if self.pending == Some(*request) => {
                self.pending = None;
                self.key_input.clear();
                self.step = Step::Done(Finished::Recovered);
            }
            CryptoEvt::RecoveredUnverified { request } if self.pending == Some(*request) => {
                self.pending = None;
                self.key_input.clear();
                self.step = Step::Done(Finished::RecoveredUnverified);
            }
            CryptoEvt::RecoveryKeyNeeded { flow } if self.is_flow(flow) => {
                self.recovery_needed = true;
                self.prompt_recovery_key();
            }
            CryptoEvt::IdentityResetNeedsPassword { request } if self.pending == Some(*request) => {
                self.step = Step::ResetPassword { rejected: false };
            }
            CryptoEvt::IdentityResetNeedsBrowser { request } if self.pending == Some(*request) => {
                self.step = Step::ResetBrowser;
            }
            CryptoEvt::IdentityResetDone { request } if self.pending == Some(*request) => {
                self.pending = None;
                self.password_input.clear();
                self.step = Step::Done(Finished::Reset);
            }
            CryptoEvt::IdentityResetCancelled { request } if self.pending == Some(*request) => {
                self.reset_flow();
                self.intents.push(Intent::Close);
            }
            _ => {}
        }
    }

    /// Applies a core error. It answers the pending request, or fails the flow in progress
    /// when it has no request. Errors of other requests are ignored.
    fn on_error(&mut self, request: Option<RequestId>, kind: &ErrorKind) {
        match request {
            Some(request) if self.pending == Some(request) => {
                // A wrong password: the reset asks for it again, on the same request.
                if matches!(kind, ErrorKind::Auth) && matches!(self.step, Step::ResetWorking) {
                    self.step = Step::ResetPassword { rejected: true };
                    return;
                }
                self.pending = None;
                self.progress = None;
                self.step = match (&self.step, kind) {
                    (Step::EnterKey { .. }, ErrorKind::Crypto) => Step::EnterKey {
                        problem: Some(KeyProblem::Wrong),
                    },
                    (Step::EnterKey { .. }, _) => Step::EnterKey {
                        problem: Some(KeyProblem::Other),
                    },
                    _ => Step::Failed,
                };
            }
            None if self.flow_open() => {
                if matches!(kind, ErrorKind::NotFound) {
                    // The SDK no longer knows the flow: it is over, nothing to cancel.
                    self.step = Step::Ended;
                } else {
                    // The core cannot go on with this flow: release it.
                    self.queue_on_flow(|flow| CryptoCmd::CancelVerification { flow });
                    self.step = Step::Failed;
                }
            }
            _ => {}
        }
    }

    /// Applies the phase of the flow in progress.
    fn on_phase(&mut self, phase: &VerificationPhase) {
        match phase {
            VerificationPhase::Waiting => self.step = Step::Waiting,
            VerificationPhase::Ready => {
                // We asked for the verification: we propose the SAS, once.
                if std::mem::take(&mut self.we_started) {
                    self.queue_on_flow(|flow| CryptoCmd::StartSas { flow });
                }
                self.working();
            }
            VerificationPhase::Sas => {
                // The SAS is running: accept it, once. The core and matrix-sdk settle which SAS
                // stands when both sides start one, so the phase alone decides here. The keys
                // follow in `SasKeys`.
                if !self.sas_accepted {
                    self.sas_accepted = true;
                    self.queue_on_flow(|flow| CryptoCmd::AcceptSas { flow });
                }
                self.working();
            }
            VerificationPhase::Done => {
                self.pending = None;
                self.step = Step::Done(Finished::Verified);
                self.prompt_recovery_key();
            }
            VerificationPhase::Mismatched => self.step = Step::Mismatched,
            VerificationPhase::Cancelled {
                reason,
                code,
                by_us,
            } => {
                let by_user = self.ended_by_user;
                self.step = Step::Cancelled {
                    reason: reason.clone(),
                    code: code.clone(),
                    by_us: *by_us,
                    by_user,
                };
            }
            // QR verification is not offered by this dialog.
            VerificationPhase::Requested | VerificationPhase::Qr | VerificationPhase::QrScanned => {
            }
        }
    }

    /// After verifying this device, asks for the recovery key when the core reported that
    /// the private cross-signing keys are missing (secret storage exists to fetch them).
    fn prompt_recovery_key(&mut self) {
        if !self.recovery_needed
            || !matches!(self.entry, None | Some(Entry::VerifyDevice))
            || !matches!(self.step, Step::Done(Finished::Verified))
        {
            return;
        }
        self.recovery_needed = false;
        self.entry = Some(Entry::EnterRecoveryKey);
        self.key_input.clear();
        self.step = Step::EnterKey { problem: None };
    }

    /// Restarts the verification with the same target after a cancelled or ended flow.
    fn try_again(&mut self) {
        if !matches!(self.step, Step::Cancelled { .. } | Step::Ended) {
            return;
        }
        match self.entry.clone() {
            Some(Entry::VerifyUser(user)) => {
                self.abandon();
                self.entry = Some(Entry::VerifyUser(user.clone()));
                self.request_verification(Some(user), None);
            }
            Some(Entry::VerifyOtherDevice { device, name }) => {
                self.abandon();
                self.entry = Some(Entry::VerifyOtherDevice {
                    device: device.clone(),
                    name,
                });
                self.request_verification(None, Some(device));
            }
            None | Some(Entry::VerifyDevice) => {
                self.abandon();
                self.entry = Some(Entry::VerifyDevice);
                self.request_verification(None, None);
            }
            _ => {}
        }
    }

    /// Shows the working step, unless the SAS is on screen (a repeated phase must not hide it).
    fn working(&mut self) {
        if !matches!(self.step, Step::Sas { .. }) {
            self.step = Step::Working;
        }
    }

    /// Accepts the request of `flow` and opens the dialog on its first step. An open flow is
    /// cancelled first. Refused while a recovery key is shown or created, and ignored when the
    /// request is not waiting (its toast is stale).
    fn accept_incoming(&mut self, flow: &VerificationFlow) {
        if self.locked() {
            return;
        }
        let Some(self_verification) = self.incoming.remove(flow) else {
            return;
        };
        self.intents.push(Intent::DismissIncoming(flow.clone()));
        self.abandon();
        // Another user's request is a user verification (its title and done line name them);
        // a request from our own other device is the device flow.
        self.entry = Some(if self_verification {
            Entry::VerifyDevice
        } else {
            Entry::VerifyUser(flow.user.clone())
        });
        self.outbox
            .push(Command::Crypto(CryptoCmd::AcceptVerification {
                flow: flow.clone(),
            }));
        self.flow = Some(flow.clone());
        self.step = Step::Working;
        self.ended_by_user = false;
        self.intents.push(Intent::Open);
    }

    /// Declines the request of `flow`: the core is told, the request leaves the list.
    fn decline_incoming(&mut self, flow: &VerificationFlow) {
        if self.incoming.remove(flow).is_some() {
            self.outbox
                .push(Command::Crypto(CryptoCmd::CancelVerification {
                    flow: flow.clone(),
                }));
            self.intents.push(Intent::DismissIncoming(flow.clone()));
        }
    }

    /// Asks to verify with `user`, or with our other devices when `user` is `None`; with only
    /// `device` (our own) when it is `Some`. The caller ends what was running first: the entry it
    /// sets must survive this request.
    fn request_verification(&mut self, user: Option<UserId>, device: Option<DeviceId>) {
        self.we_started = true;
        self.ended_by_user = false;
        self.request(
            |request| CryptoCmd::RequestVerification {
                request,
                user,
                device,
            },
            Step::Waiting,
        );
    }

    /// Sends the typed recovery key, unless one is in flight or the field is blank.
    fn submit_recovery_key(&mut self) {
        let key = self.key_input.trim().to_owned();
        if key.is_empty() || self.pending.is_some() {
            return;
        }
        self.request(
            |request| CryptoCmd::RecoverWithKey {
                request,
                key: SecretString(key),
            },
            Step::EnterKey { problem: None },
        );
    }

    /// Sends the typed password for the reset in progress.
    fn submit_password(&mut self) {
        let Some(request) = self.pending else {
            return;
        };
        if self.password_input.is_empty() {
            return;
        }
        let password = std::mem::take(&mut self.password_input);
        self.outbox
            .push(Command::Crypto(CryptoCmd::ResetIdentityPassword {
                request,
                password: SecretString(password),
            }));
        self.step = Step::ResetWorking;
    }

    /// Ends the dialog's step, then asks the app to hide the dialog.
    fn close(&mut self) {
        self.abandon();
        self.intents.push(Intent::Close);
    }

    /// Ends what is running as the user leaves it: cancels the verification flow and the
    /// identity reset on the core, then forgets the step. A request still waiting for its
    /// answer is cancelled when the answer comes.
    fn abandon(&mut self) {
        if self.flow_open() {
            self.ended_by_user = true;
            self.queue_on_flow(|flow| CryptoCmd::CancelVerification { flow });
        }
        if let Some(request) = self.pending {
            match self.step {
                Step::Waiting if self.flow.is_none() => self.cancel_on_start.push(request),
                Step::ResetWorking | Step::ResetPassword { .. } | Step::ResetBrowser => {
                    self.outbox
                        .push(Command::Crypto(CryptoCmd::CancelIdentityReset { request }));
                }
                _ => {}
            }
        }
        self.reset_flow();
    }

    /// Whether closing or accepting must wait: a recovery key is being created or shown.
    fn locked(&self) -> bool {
        matches!(self.step, Step::RecoveryWorking | Step::ShowKey)
    }

    /// Whether the dialog was opened for recovery or the identity reset (not verification).
    fn recovery_entry(&self) -> bool {
        !matches!(
            self.entry,
            None | Some(
                Entry::VerifyDevice | Entry::VerifyUser(_) | Entry::VerifyOtherDevice { .. }
            )
        )
    }

    /// Asks the app to save the recovery key shown. Nothing is queued while no key is shown.
    fn save_key(&mut self) {
        if self.recovery_key().is_some() {
            self.intents.push(Intent::SaveRecoveryKey);
        }
    }

    /// Queues a request-correlated command and waits for its answer in `step`.
    fn request(&mut self, command: impl FnOnce(RequestId) -> CryptoCmd, step: Step) {
        let request = RequestId::next();
        self.pending = Some(request);
        self.outbox.push(Command::Crypto(command(request)));
        self.step = step;
    }

    /// Queues a command on the flow in progress. Nothing happens without a flow.
    fn queue_on_flow(&mut self, command: impl FnOnce(VerificationFlow) -> CryptoCmd) {
        if let Some(flow) = self.flow.clone() {
            self.outbox.push(Command::Crypto(command(flow)));
        }
    }

    /// Whether `flow` is the flow in progress.
    fn is_flow(&self, flow: &VerificationFlow) -> bool {
        self.flow.as_ref() == Some(flow)
    }

    /// Whether a verification flow is running and not finished yet.
    fn flow_open(&self) -> bool {
        self.flow.is_some() && matches!(self.step, Step::Waiting | Step::Working | Step::Sas { .. })
    }

    /// Forgets the step, the flow, the recovery key and the typed secrets. Requests waiting for
    /// the toast's answer, and the cancels still due, are kept.
    fn reset_flow(&mut self) {
        self.step = Step::Idle;
        self.entry = None;
        self.flow = None;
        self.we_started = false;
        self.sas_accepted = false;
        self.ended_by_user = false;
        self.pending = None;
        self.recovery_needed = false;
        self.progress = None;
        self.recovery_key = None;
        self.key_input.clear();
        self.password_input.clear();
    }
}

/// The title of the dialog an entry opened.
fn entry_title(entry: Option<&Entry>) -> String {
    match entry {
        Some(Entry::SetUpRecovery) => t!("w6-recovery-set-up-title"),
        Some(Entry::ChangeRecovery) => t!("w6-recovery-change-title"),
        Some(Entry::EnterRecoveryKey) => t!("w6-recovery-enter-title"),
        Some(Entry::ResetIdentity) => t!("w6-recovery-reset-title"),
        Some(Entry::VerifyUser(user)) => t!("w11-verify-user-title", user = user.as_str()),
        Some(Entry::VerifyDevice | Entry::VerifyOtherDevice { .. }) | None => t!("w6-verify-title"),
    }
}

/// What an incoming request says about its sender: the user, and the device when known.
fn incoming_text(user: &UserId, device: Option<&DeviceId>) -> String {
    match device {
        Some(device) => t!(
            "w6-verify-from-device",
            user = user.as_str(),
            device = device.as_str(),
        ),
        None => user.to_string(),
    }
}

/// The Cancel button of a step in progress.
fn cancel<'a>() -> Element<'a, Message> {
    button::tertiary(&t!("w6-verify-cancel"), Some(Message::Cancel)).into()
}

/// The button that ends the step. `primary` marks the successful outcome.
fn close<'a>(primary: bool) -> Element<'a, Message> {
    let label = t!("w6-verify-close");
    if primary {
        button::primary(&label, Some(Message::Close)).into()
    } else {
        button::secondary(&label, Some(Message::Close)).into()
    }
}

/// A row of buttons.
fn actions<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    row(items).spacing(theme::active().space.x2).into()
}

/// A line of body text.
fn line<'a>(content: String) -> Element<'a, Message> {
    styled(content, |tokens| tokens.colors.text_primary)
}

/// A line of secondary text: hints and explanations.
fn hint<'a>(content: String) -> Element<'a, Message> {
    styled(content, |tokens| tokens.colors.text_secondary)
}

/// A line that warns the user.
fn warning<'a>(content: String) -> Element<'a, Message> {
    styled(content, |tokens| tokens.colors.text_critical_primary)
}

/// A line of text in the colour `colour` picks from the active tokens.
fn styled<'a>(content: String, colour: fn(&Tokens) -> Color) -> Element<'a, Message> {
    let tokens = theme::active();
    text(content)
        .size(tokens.font.size_root)
        .color(colour(&tokens))
        .into()
}

#[cfg(test)]
mod tests;
