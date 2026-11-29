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
    /// Requests from other devices or users, waiting for the toast's answer, by flow. A
    /// request that is cancelled before the answer leaves the map.
    incoming: HashMap<VerificationFlow, bool>,
    /// Requests we sent and then left before the core answered: their flow is cancelled
    /// when the answer (`VerificationStarted`) comes.
    cancel_on_start: Vec<RequestId>,
    /// The core request this step waits for.
    pending: Option<RequestId>,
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
        /// `true`: we cancelled.
        by_us: bool,
    },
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
                    self.queue_on_flow(|flow| CryptoCmd::SasMismatch { flow });
                    self.step = Step::Working;
                }
            }
            Message::SaveRecoveryKey => self.save_key(),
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
                ) {
                    self.incoming.remove(flow);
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
                // The core cannot go on with this flow: release it.
                self.queue_on_flow(|flow| CryptoCmd::CancelVerification { flow });
                self.step = Step::Failed;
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
            }
            VerificationPhase::Mismatched => self.step = Step::Mismatched,
            VerificationPhase::Cancelled { by_us, .. } => {
                self.step = Step::Cancelled { by_us: *by_us };
            }
            // QR verification is not offered by this dialog.
            VerificationPhase::Requested | VerificationPhase::Qr | VerificationPhase::QrScanned => {
            }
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
        if self.locked() || !self.incoming.contains_key(flow) {
            return;
        }
        let self_verification = self.incoming.remove(flow).unwrap_or(false);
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
        self.intents.push(Intent::Open);
    }

    /// Declines the request of `flow`: the core is told, the request leaves the list.
    fn decline_incoming(&mut self, flow: &VerificationFlow) {
        if self.incoming.remove(flow).is_some() {
            self.outbox
                .push(Command::Crypto(CryptoCmd::CancelVerification {
                    flow: flow.clone(),
                }));
        }
    }

    /// Asks to verify with `user`, or with our other devices when `user` is `None`; with only
    /// `device` (our own) when it is `Some`. The caller ends what was running first: the entry it
    /// sets must survive this request.
    fn request_verification(&mut self, user: Option<UserId>, device: Option<DeviceId>) {
        self.we_started = true;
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
        self.pending = None;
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
mod tests {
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
        assert_eq!(state.take_intents(), vec![Intent::Open]);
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
        assert_eq!(state.take_intents(), vec![Intent::Open]);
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
                by_us: false,
            },
        }));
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
        let _ = state.update(Message::DeclineIncoming(flow()));
        assert!(state.take_outbox().is_empty(), "declined once");
    }

    #[test]
    fn stale_flow_events_are_ignored() {
        let mut state = in_sas();
        state.on_event(&Event::Crypto(CryptoEvt::VerificationState {
            flow: other_flow(),
            phase: VerificationPhase::Cancelled {
                reason: "user".to_owned(),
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
}
