//! User settings tab "Encryption" (6.12b): this device's verification, the recovery and key backup
//! state with the action it calls for, turning recovery off (asked in place), the identity reset,
//! the "exclude insecure devices" switch, and the export and import of the room keys.
//!
//! The crypto state is given by the app ([`State::set_status`]). The switch is a Device setting,
//! read when the tab is entered: a choice shows at once, and the core's answer confirms it; a
//! refused write shows the stored value again. Turning recovery off goes out with its request,
//! kept until the answer. An answer the tab does not wait for is ignored. The room keys travel
//! through a file the app picks: the export is asked for when the passphrase is set, the import
//! when the file is chosen. Passphrases are [`SecretString`]s, dropped on close and after success.

use std::path::PathBuf;

use iced::widget::{column, progress_bar, row};
use iced::{Element, Length};
use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
    SecretString,
};
use lattice_core::api::settings::{
    EXCLUDE_INSECURE_DEVICES, SettingLevel, SettingsCmd, SettingsEvt,
};
use lattice_core::api::{Command, CryptoCmd, CryptoEvt, Event, RequestId};
use serde_json::{Value, json};

use super::{Intent, heading, line, loading};
use crate::screens::verification::Entry;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::text_field;
use crate::widgets::{button, toggle};

/// Tab state.
#[derive(Debug, Default)]
pub struct State {
    /// The crypto state as the app last sent it. `None` until it is known.
    crypto: Option<CryptoStatus>,
    /// The room keys being uploaded to the key backup, as `(uploaded, total)`. `None` when no
    /// upload runs (the core sends `uploaded >= total` when it ends or stops).
    upload: Option<(u64, u64)>,
    /// Where turning recovery off stands.
    turn_off: TurnOff,
    /// The switch as shown: `None` until it is read. A choice shows at once, before the core
    /// answers it.
    exclude: Option<bool>,
    /// The switch as the core stores it, from its answers and changes only. `None` until read.
    confirmed: Option<bool>,
    /// The reads of the switch sent by [`State::load`] and not answered yet.
    loads: Vec<RequestId>,
    /// The writes of the switch sent and not done yet.
    pending: Vec<RequestId>,
    /// Whether the core refused a change of the switch: shows the error line.
    save_failed: bool,
    /// Whether the core refused the read of the switch: shows the error line.
    read_failed: bool,
    /// The room keys export form.
    export: ExportForm,
    /// The room keys import form.
    import: ImportForm,
}

/// Where turning recovery off stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum TurnOff {
    /// Not asked.
    #[default]
    Idle,
    /// The confirmation is shown.
    Confirming,
    /// The request is sent and not answered yet.
    Disabling {
        /// The `DisableRecovery` request.
        request: RequestId,
    },
    /// The core refused it.
    Failed,
}

/// The room keys export form.
#[derive(Debug)]
struct ExportForm {
    /// The passphrase the file is encrypted with.
    passphrase: SecretString,
    /// The same passphrase, typed again.
    confirm: SecretString,
    /// Where the export stands.
    step: ExportStep,
}

impl Default for ExportForm {
    fn default() -> Self {
        Self {
            passphrase: SecretString::from(""),
            confirm: SecretString::from(""),
            step: ExportStep::Idle,
        }
    }
}

impl ExportForm {
    /// Whether the form takes input: nothing is being chosen or written.
    fn editable(&self) -> bool {
        matches!(self.step, ExportStep::Idle | ExportStep::Failed)
    }

    /// Whether the export can start: both passphrases are set and equal.
    fn ready(&self) -> bool {
        self.editable() && !self.passphrase.expose().is_empty() && self.passphrase == self.confirm
    }

    /// Drops both passphrases.
    fn clear(&mut self) {
        self.passphrase = SecretString::from("");
        self.confirm = SecretString::from("");
    }
}

/// Where the export of the room keys stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ExportStep {
    /// Waiting for the passphrases.
    #[default]
    Idle,
    /// The save dialog is open.
    Choosing,
    /// The command is sent and not answered yet.
    Working {
        /// The `ExportRoomKeys` request.
        request: RequestId,
    },
    /// The core refused it. The passphrases are kept for another try.
    Failed,
    /// The keys are exported; the form is cleared.
    Done,
}

/// The room keys import form.
#[derive(Debug)]
struct ImportForm {
    /// The file chosen, `None` until one is.
    path: Option<PathBuf>,
    /// The passphrase the file is decrypted with.
    passphrase: SecretString,
    /// Where the import stands.
    step: ImportStep,
}

impl Default for ImportForm {
    fn default() -> Self {
        Self {
            path: None,
            passphrase: SecretString::from(""),
            step: ImportStep::Idle,
        }
    }
}

impl ImportForm {
    /// Whether a file can be chosen: the file dialog is not open and nothing is written.
    fn can_choose(&self) -> bool {
        matches!(
            self.step,
            ImportStep::Idle | ImportStep::Failed | ImportStep::Done { .. }
        )
    }

    /// Whether the form takes input: a file is chosen and nothing is written.
    fn editable(&self) -> bool {
        self.path.is_some() && matches!(self.step, ImportStep::Idle | ImportStep::Failed)
    }

    /// Whether the import can start: a file is chosen and a passphrase is typed.
    fn ready(&self) -> bool {
        self.editable() && !self.passphrase.expose().is_empty()
    }
}

/// Where the import of the room keys stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ImportStep {
    /// Waiting for a file or for the passphrase.
    #[default]
    Idle,
    /// The file dialog is open.
    Choosing,
    /// The command is sent and not answered yet.
    Working {
        /// The `ImportRoomKeys` request.
        request: RequestId,
    },
    /// The core refused it (a wrong passphrase is a crypto error). The file and the passphrase
    /// are kept for another try.
    Failed,
    /// The keys are imported: how many were new, out of how many in the file.
    Done {
        /// Keys that were new to this device.
        imported: u64,
        /// Keys in the file.
        total: u64,
    },
}

/// Tab messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Starts the verification of this device.
    VerifyDevice,
    /// Starts the set up of recovery.
    SetUpRecovery,
    /// Starts the entry of the recovery key.
    EnterRecoveryKey,
    /// Starts the change of the recovery key.
    ChangeRecovery,
    /// Asks to confirm the turning off of recovery.
    AskTurnOff,
    /// Gives up turning recovery off.
    CancelTurnOff,
    /// Turns recovery off.
    ConfirmTurnOff,
    /// Starts the reset of the cryptographic identity.
    ResetIdentity,
    /// Turns the "exclude insecure devices" switch on or off.
    ExcludeInsecure(bool),
    /// Types the passphrase of the export.
    ExportPassphrase(SecretString),
    /// Types the passphrase of the export again.
    ExportConfirm(SecretString),
    /// Starts the export: asks where to save the file.
    ExportKeys,
    /// Starts the import: asks for the file.
    ChooseImportFile,
    /// Types the passphrase of the import.
    ImportPassphrase(SecretString),
    /// Starts the import of the chosen file.
    ImportKeys,
}

/// The buttons the tab offers for `status`: the verification of this device, then the recovery
/// action. Nothing before the crypto state is known.
fn actions(status: Option<CryptoStatus>) -> Vec<Message> {
    let Some(status) = status else {
        return Vec::new();
    };
    let mut offered = Vec::new();
    if status.device == DeviceVerification::Unverified
        && status.cross_signing != CrossSigningStatus::NotSetUp
    {
        offered.push(Message::VerifyDevice);
    }
    offered.extend(recovery_action(status));
    offered
}

/// The action the recovery state calls for, the same as the shell banner. Without cross-signing
/// the recovery is set up first.
fn recovery_action(status: CryptoStatus) -> Option<Message> {
    if status.cross_signing == CrossSigningStatus::NotSetUp {
        return Some(Message::SetUpRecovery);
    }
    match status.recovery {
        RecoveryStatus::Unknown => None,
        RecoveryStatus::Enabled => Some(Message::ChangeRecovery),
        RecoveryStatus::Disabled => Some(Message::SetUpRecovery),
        RecoveryStatus::Incomplete => Some(Message::EnterRecoveryKey),
    }
}

impl State {
    /// Sets the crypto state shown by the tab. `None` while it is not known. Turning recovery off
    /// is over once recovery is no longer on, so its confirmation or error is dropped then.
    pub fn set_status(&mut self, status: Option<CryptoStatus>) {
        self.crypto = status;
        if !matches!(
            status,
            Some(CryptoStatus {
                recovery: RecoveryStatus::Enabled,
                ..
            })
        ) {
            self.turn_off = TurnOff::Idle;
        }
    }

    /// Sets the upload progress shown by the tab, from the last `CryptoEvt::BackupProgress` the app
    /// saw (the dialog may open in the middle of an upload).
    pub fn set_upload(&mut self, upload: Option<(u64, u64)>) {
        self.upload = upload;
    }

    /// Queues the read of the "exclude insecure devices" setting.
    pub fn load(&mut self, outbox: &mut Vec<Command>) {
        let request = RequestId::next();
        self.loads.push(request);
        self.read_failed = false;
        outbox.push(Command::Settings(SettingsCmd::Get {
            request,
            key: EXCLUDE_INSECURE_DEVICES.to_owned(),
            level: SettingLevel::Device,
        }));
    }

    /// Applies a core event: the answers to the read and the writes of the switch, the
    /// outcome of turning recovery off and of the room keys, and the errors.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Settings(SettingsEvt::Value {
                request,
                key,
                level: SettingLevel::Device,
                value,
            }) if key.as_str() == EXCLUDE_INSECURE_DEVICES && self.loads.contains(request) => {
                self.loads.retain(|load| load != request);
                self.confirm(value.as_ref());
            }
            Event::Settings(SettingsEvt::Changed {
                key,
                level: SettingLevel::Device,
                value,
            }) if key.as_str() == EXCLUDE_INSECURE_DEVICES => {
                self.confirm(value.as_ref());
            }
            Event::Settings(SettingsEvt::Done { request }) => {
                self.pending.retain(|write| write != request);
            }
            Event::Crypto(CryptoEvt::BackupProgress { uploaded, total }) => {
                self.upload = upload_of(*uploaded, *total);
            }
            Event::Crypto(CryptoEvt::RecoveryDisabled { request })
                if self.turn_off == (TurnOff::Disabling { request: *request }) =>
            {
                self.turn_off = TurnOff::Idle;
            }
            Event::Crypto(CryptoEvt::RoomKeysExported { request })
                if self.export.step == (ExportStep::Working { request: *request }) =>
            {
                self.export.clear();
                self.export.step = ExportStep::Done;
            }
            Event::Crypto(CryptoEvt::RoomKeysImported {
                request,
                imported,
                total,
            }) if self.import.step == (ImportStep::Working { request: *request }) => {
                self.import.passphrase = SecretString::from("");
                self.import.path = None;
                self.import.step = ImportStep::Done {
                    imported: *imported,
                    total: *total,
                };
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Records the stored value of the switch. The shown choice keeps while a write is pending:
    /// it changes when the core answers that write.
    fn confirm(&mut self, value: Option<&Value>) {
        self.read_failed = false;
        self.confirmed = Some(value.and_then(Value::as_bool).unwrap_or(false));
        if self.pending.is_empty() {
            self.exclude = self.confirmed;
        }
    }

    /// An error for `request`: a read is dropped and shows its line, a refused write shows the
    /// stored value again, and a refused turning off of recovery or room keys shows its line.
    fn on_error(&mut self, request: RequestId) {
        if let Some(index) = self.loads.iter().position(|load| *load == request) {
            self.loads.remove(index);
            self.read_failed = true;
        }
        if let Some(index) = self.pending.iter().position(|write| *write == request) {
            self.pending.remove(index);
            self.exclude = self.confirmed;
            self.save_failed = true;
        }
        if self.turn_off == (TurnOff::Disabling { request }) {
            self.turn_off = TurnOff::Failed;
        }
        if self.export.step == (ExportStep::Working { request }) {
            self.export.step = ExportStep::Failed;
        }
        if self.import.step == (ImportStep::Working { request }) {
            self.import.step = ImportStep::Failed;
        }
    }

    /// Handles a message, queuing commands in `outbox`. Returns what the dialog asks the app to
    /// do: the verification flows open their own dialog, the file dialogs are the app's.
    pub fn update(&mut self, message: Message, outbox: &mut Vec<Command>) -> Option<Intent> {
        match message {
            Message::VerifyDevice => Some(Intent::OpenVerification(Entry::VerifyDevice)),
            Message::SetUpRecovery => Some(Intent::OpenVerification(Entry::SetUpRecovery)),
            Message::EnterRecoveryKey => Some(Intent::OpenVerification(Entry::EnterRecoveryKey)),
            Message::ChangeRecovery => Some(Intent::OpenVerification(Entry::ChangeRecovery)),
            Message::ResetIdentity => Some(Intent::OpenVerification(Entry::ResetIdentity)),
            Message::AskTurnOff => {
                if matches!(self.turn_off, TurnOff::Idle | TurnOff::Failed) {
                    self.turn_off = TurnOff::Confirming;
                }
                None
            }
            Message::CancelTurnOff => {
                if self.turn_off == TurnOff::Confirming {
                    self.turn_off = TurnOff::Idle;
                }
                None
            }
            Message::ConfirmTurnOff => {
                self.confirm_turn_off(outbox);
                None
            }
            Message::ExcludeInsecure(on) => {
                self.choose(on, outbox);
                None
            }
            Message::ExportPassphrase(passphrase) => {
                if self.export.editable() {
                    self.export.passphrase = passphrase;
                }
                None
            }
            Message::ExportConfirm(passphrase) => {
                if self.export.editable() {
                    self.export.confirm = passphrase;
                }
                None
            }
            Message::ExportKeys => {
                if !self.export.ready() {
                    return None;
                }
                self.export.step = ExportStep::Choosing;
                Some(Intent::SaveKeysFile)
            }
            Message::ChooseImportFile => {
                if !self.import.can_choose() {
                    return None;
                }
                self.import.step = ImportStep::Choosing;
                Some(Intent::PickKeysFile)
            }
            Message::ImportPassphrase(passphrase) => {
                if self.import.editable() {
                    self.import.passphrase = passphrase;
                }
                None
            }
            Message::ImportKeys => {
                self.import_keys(outbox);
                None
            }
        }
    }

    /// Sends the turning off of recovery, once, after the confirmation.
    fn confirm_turn_off(&mut self, outbox: &mut Vec<Command>) {
        if self.turn_off != TurnOff::Confirming {
            return;
        }
        let request = RequestId::next();
        self.turn_off = TurnOff::Disabling { request };
        outbox.push(Command::Crypto(CryptoCmd::DisableRecovery { request }));
    }

    /// Shows the switch at `on` at once and queues its write. A choice that changes nothing
    /// queues nothing, and a choice before the switch is read is ignored. Any failure line is
    /// dropped with the choice.
    fn choose(&mut self, on: bool, outbox: &mut Vec<Command>) {
        self.save_failed = false;
        if self.exclude.is_none() || self.exclude == Some(on) {
            return;
        }
        self.exclude = Some(on);
        let request = RequestId::next();
        self.pending.push(request);
        outbox.push(Command::Settings(SettingsCmd::Set {
            request,
            key: EXCLUDE_INSECURE_DEVICES.to_owned(),
            level: SettingLevel::Device,
            value: json!(on),
        }));
    }

    /// Answers the save dialog of the export. `None` when it was cancelled: nothing is sent.
    /// Otherwise the export is sent to `path`.
    pub fn set_export_path(&mut self, path: Option<PathBuf>, outbox: &mut Vec<Command>) {
        if self.export.step != ExportStep::Choosing {
            return;
        }
        let Some(path) = path else {
            self.export.step = ExportStep::Idle;
            return;
        };
        let request = RequestId::next();
        self.export.step = ExportStep::Working { request };
        outbox.push(Command::Crypto(CryptoCmd::ExportRoomKeys {
            request,
            path: path.to_string_lossy().into_owned(),
            passphrase: self.export.passphrase.clone(),
        }));
    }

    /// Answers the file dialog of the import. `None` when it was cancelled: the file chosen
    /// before, if any, stays.
    pub fn set_import_path(&mut self, path: Option<PathBuf>) {
        if self.import.step != ImportStep::Choosing {
            return;
        }
        self.import.step = ImportStep::Idle;
        if path.is_some() {
            self.import.path = path;
        }
    }

    /// Sends the import of the chosen file, once a passphrase is typed.
    fn import_keys(&mut self, outbox: &mut Vec<Command>) {
        if !self.import.ready() {
            return;
        }
        let Some(path) = self.import.path.as_ref() else {
            return;
        };
        let path = path.to_string_lossy().into_owned();
        let request = RequestId::next();
        self.import.step = ImportStep::Working { request };
        outbox.push(Command::Crypto(CryptoCmd::ImportRoomKeys {
            request,
            path,
            passphrase: self.import.passphrase.clone(),
        }));
    }

    /// Renders the tab: this device, the recovery, then the advanced settings.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let status: Vec<Element<'_, Message>> = match self.crypto {
            None => vec![loading_line(&tokens)],
            Some(status) => {
                let offered = actions(self.crypto);
                let mut items = device_items(
                    status.device,
                    offered.contains(&Message::VerifyDevice),
                    &tokens,
                );
                items.extend(recovery_items(status, self.upload, self.turn_off, &tokens));
                items
            }
        };
        let sections: Vec<Element<'_, Message>> = vec![
            heading(&tokens, t!("w11-encryption-title")),
            column(status)
                .spacing(tokens.space.x2)
                .width(Length::Fill)
                .into(),
            column(advanced_items(self, &tokens))
                .spacing(tokens.space.x2)
                .width(Length::Fill)
                .into(),
        ];
        column(sections)
            .spacing(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }
}

/// The line shown while the crypto state is not known.
fn loading_line<'a>(tokens: &Tokens) -> Element<'a, Message> {
    loading(tokens, t!("w11-encryption-loading"))
}

/// This device: verified, or not with the button that starts the verification when it is
/// offered.
fn device_items<'a>(
    device: DeviceVerification,
    verify_offered: bool,
    tokens: &Tokens,
) -> Vec<Element<'a, Message>> {
    let mut items = vec![heading(tokens, t!("w11-encryption-device-title"))];
    match device {
        DeviceVerification::Verified => items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!("w11-encryption-device-verified"),
        )),
        DeviceVerification::Unverified => {
            items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-encryption-device-unverified"),
            ));
            if verify_offered {
                items.push(
                    button::primary(&t!("w11-encryption-verify"), Some(Message::VerifyDevice))
                        .into(),
                );
            }
        }
        DeviceVerification::Unknown => items.push(loading_line(tokens)),
    }
    items
}

/// The recovery: its state, the key backup, the action the state calls for, and turning it
/// off when it is on.
fn recovery_items<'a>(
    status: CryptoStatus,
    upload: Option<(u64, u64)>,
    turn_off: TurnOff,
    tokens: &Tokens,
) -> Vec<Element<'a, Message>> {
    let mut items = vec![heading(tokens, t!("w11-encryption-recovery-title"))];
    if status.cross_signing == CrossSigningStatus::NotSetUp {
        items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!("w11-encryption-not-set-up"),
        ));
    } else {
        match status.recovery {
            RecoveryStatus::Unknown => items.push(loading_line(tokens)),
            RecoveryStatus::Enabled => items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-encryption-recovery-enabled"),
            )),
            RecoveryStatus::Disabled => items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-encryption-recovery-disabled"),
            )),
            RecoveryStatus::Incomplete => items.push(line(
                tokens,
                tokens.colors.text_primary,
                t!("w11-encryption-recovery-incomplete"),
            )),
        }
    }
    items.extend(backup_items(status.backup, upload, tokens));
    match recovery_action(status) {
        Some(Message::ChangeRecovery) => items.push(
            button::secondary(
                &t!("w11-encryption-change-key"),
                Some(Message::ChangeRecovery),
            )
            .into(),
        ),
        Some(Message::EnterRecoveryKey) => items.push(
            button::primary(
                &t!("w11-encryption-enter-key"),
                Some(Message::EnterRecoveryKey),
            )
            .into(),
        ),
        Some(action) => {
            items.push(button::primary(&t!("w11-encryption-set-up-recovery"), Some(action)).into())
        }
        None => {}
    }
    if status.recovery == RecoveryStatus::Enabled {
        items.extend(turn_off_items(turn_off, tokens));
    }
    items
}

/// The upload shown for the counts of `CryptoEvt::BackupProgress`: `None` once all keys are up, or
/// when the upload stopped (`total == 0`).
pub fn upload_of(uploaded: u64, total: u64) -> Option<(u64, u64)> {
    (uploaded < total).then_some((uploaded, total))
}

/// The key backup: its state line, and while room keys are uploaded the count with a bar. The
/// SDK gives counts for the upload only; creating the backup and restoring keys from it show their
/// line without numbers.
fn backup_items<'a>(
    backup: BackupStatus,
    upload: Option<(u64, u64)>,
    tokens: &Tokens,
) -> Vec<Element<'a, Message>> {
    let secondary = tokens.colors.text_secondary;
    let mut items = Vec::new();
    match (backup, upload) {
        (BackupStatus::Enabled, Some((uploaded, total))) => {
            items.push(line(
                tokens,
                secondary,
                t!(
                    "w11-encryption-backup-uploading",
                    uploaded = uploaded,
                    total = total
                ),
            ));
            items.push(
                progress_bar(
                    0.0..=1.0,
                    (uploaded as f32 / total.max(1) as f32).clamp(0.0, 1.0),
                )
                .length(Length::Fill)
                .girth(4.0)
                .into(),
            );
        }
        _ => {
            if let Some(text) = backup_line(backup) {
                items.push(line(tokens, secondary, text));
            }
        }
    }
    items
}

/// The line of the key backup, `None` before the state is known.
fn backup_line(backup: BackupStatus) -> Option<String> {
    match backup {
        BackupStatus::Unknown => None,
        BackupStatus::Disabled => Some(t!("w11-encryption-backup-disabled")),
        BackupStatus::Working => Some(t!("w11-encryption-backup-working")),
        BackupStatus::Enabled => Some(t!("w11-encryption-backup-enabled")),
        BackupStatus::Downloading => Some(t!("w11-encryption-backup-downloading")),
    }
}

/// Turning recovery off: the button, the confirmation in place, the request in flight (the
/// buttons are disabled) or its error.
fn turn_off_items<'a>(turn_off: TurnOff, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    let ask = || -> Element<'a, Message> {
        button::destructive_secondary(&t!("w11-encryption-turn-off"), Some(Message::AskTurnOff))
            .into()
    };
    let warning = || {
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-encryption-turn-off-warning"),
        )
    };
    match turn_off {
        TurnOff::Idle => vec![ask()],
        TurnOff::Failed => vec![error_text(t!("w11-encryption-turn-off-failed")), ask()],
        TurnOff::Confirming => vec![
            warning(),
            row![
                button::destructive_primary(
                    &t!("w11-encryption-turn-off-confirm"),
                    Some(Message::ConfirmTurnOff),
                ),
                button::secondary(
                    &t!("w11-encryption-turn-off-cancel"),
                    Some(Message::CancelTurnOff),
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ],
        TurnOff::Disabling { .. } => vec![
            warning(),
            row![
                button::destructive_primary(&t!("w11-encryption-turn-off-busy"), None::<Message>),
                button::secondary(&t!("w11-encryption-turn-off-cancel"), None::<Message>),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ],
    }
}

/// Advanced: the identity reset, the switch of the insecure devices with its caption, and the
/// export and import of the room keys.
fn advanced_items<'a>(state: &State, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    // Before the read is answered the switch is disabled: a choice needs the stored value.
    let on_toggle = state
        .exclude
        .map(|_| Message::ExcludeInsecure as fn(bool) -> Message);
    let mut items = vec![
        heading(tokens, t!("w11-encryption-advanced-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-encryption-reset-warning"),
        ),
        button::destructive_secondary(&t!("w11-encryption-reset"), Some(Message::ResetIdentity))
            .into(),
        toggle::toggle(
            t!("w11-encryption-exclude-insecure"),
            state.exclude.unwrap_or(false),
            on_toggle,
        ),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-encryption-exclude-insecure-caption"),
        ),
    ];
    if state.exclude.is_none() {
        items.push(if state.read_failed {
            line(
                tokens,
                tokens.colors.text_critical_primary,
                t!("w11-encryption-exclude-read-failed"),
            )
        } else {
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("w11-encryption-exclude-loading"),
            )
        });
    }
    if state.save_failed {
        items.push(error_text(t!("w11-encryption-exclude-failed")));
    }
    items.extend(export_items(&state.export, tokens));
    items.extend(import_items(&state.import, tokens));
    items
}

/// Export of the room keys: the title, the passphrase typed twice, the button and its outcome.
fn export_items<'a>(form: &ExportForm, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    let editable = form.editable();
    let mismatch = !form.confirm.expose().is_empty() && form.confirm != form.passphrase;
    let passphrase = text_field(
        None,
        form.passphrase.expose(),
        &t!("w11-encryption-passphrase"),
        |value| Message::ExportPassphrase(SecretString(value)),
    )
    .secure();
    let passphrase = if editable {
        passphrase
    } else {
        passphrase.disabled()
    };
    let confirm = text_field(
        None,
        form.confirm.expose(),
        &t!("w11-encryption-passphrase-confirm"),
        |value| Message::ExportConfirm(SecretString(value)),
    )
    .secure()
    .on_submit(Message::ExportKeys);
    let confirm = if mismatch {
        confirm.error(&t!("w11-encryption-passphrase-mismatch"))
    } else {
        confirm
    };
    let confirm = if editable {
        confirm
    } else {
        confirm.disabled()
    };
    let mut items = vec![
        heading(tokens, t!("w11-encryption-export-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-encryption-export-help"),
        ),
        passphrase.into(),
        confirm.into(),
        button::primary(
            &t!("w11-encryption-export-submit"),
            form.ready().then_some(Message::ExportKeys),
        )
        .into(),
    ];
    match form.step {
        ExportStep::Done => items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!("w11-encryption-keys-exported"),
        )),
        ExportStep::Failed => items.push(error_text(t!("w11-encryption-export-failed"))),
        ExportStep::Idle | ExportStep::Choosing | ExportStep::Working { .. } => {}
    }
    items
}

/// Import of the room keys: the title, the button that chooses the file, the file and the
/// passphrase once it is chosen, and the outcome.
fn import_items<'a>(form: &ImportForm, tokens: &Tokens) -> Vec<Element<'a, Message>> {
    let mut items = vec![
        heading(tokens, t!("w11-encryption-import-title")),
        line(
            tokens,
            tokens.colors.text_secondary,
            t!("w11-encryption-import-help"),
        ),
        button::secondary(
            &t!("w11-encryption-import-choose"),
            form.can_choose().then_some(Message::ChooseImportFile),
        )
        .into(),
    ];
    if let Some(path) = form.path.as_ref() {
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!("w11-encryption-import-file", file = file),
        ));
        let field = text_field(
            None,
            form.passphrase.expose(),
            &t!("w11-encryption-passphrase"),
            |value| Message::ImportPassphrase(SecretString(value)),
        )
        .secure()
        .on_submit(Message::ImportKeys);
        let field = if form.editable() {
            field
        } else {
            field.disabled()
        };
        items.push(field.into());
        items.push(
            button::primary(
                &t!("w11-encryption-import-submit"),
                form.ready().then_some(Message::ImportKeys),
            )
            .into(),
        );
    }
    match form.step {
        ImportStep::Done { imported, total } => items.push(line(
            tokens,
            tokens.colors.text_primary,
            t!(
                "w11-encryption-keys-imported",
                imported = imported.to_string(),
                total = total.to_string()
            ),
        )),
        ImportStep::Failed => items.push(error_text(t!("w11-encryption-import-failed"))),
        ImportStep::Idle | ImportStep::Choosing | ImportStep::Working { .. } => {}
    }
    items
}

#[cfg(test)]
mod tests;
