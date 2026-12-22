//! Crypto contract: verification, recovery, key backup (W4). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{DeviceId, EventId, RequestId, RoomId, UserId};

/// A secret (recovery key, passphrase). `Debug` never prints it; never log it either.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretString(pub String);

impl SecretString {
    /// The secret, for the one place that must show or send it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretString(<redacted>)")
    }
}

impl From<&str> for SecretString {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

/// Whether the account has cross-signing keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrossSigningStatus {
    /// Before the first sync: show no banner.
    Unknown,
    /// No cross-signing identity yet.
    NotSetUp,
    /// The account has a cross-signing identity.
    SetUp,
}

/// Whether this device is verified by the account's cross-signing identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceVerification {
    /// Before the first sync: show no banner.
    Unknown,
    /// This device is verified.
    Verified,
    /// This device is not verified: show "verify this device".
    Unverified,
}

/// Secret storage ("recovery") state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryStatus {
    /// Before the first sync: show no banner.
    Unknown,
    /// Recovery is set up and this device has the secrets.
    Enabled,
    /// Recovery is not set up: show "set up recovery".
    Disabled,
    /// Recovery exists but this device lacks the secrets: show "enter recovery key".
    Incomplete,
}

/// Server-side key backup state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupStatus {
    /// Before the first sync.
    Unknown,
    /// No backup is in use.
    Disabled,
    /// Creating, enabling, resuming or disabling.
    Working,
    /// Keys are backed up automatically.
    Enabled,
    /// Keys are being downloaded from the backup.
    Downloading,
}

/// Everything the "verify this device" / "set up recovery" banners need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CryptoStatus {
    /// Own cross-signing identity.
    pub cross_signing: CrossSigningStatus,
    /// This device.
    pub device: DeviceVerification,
    /// Key backup.
    pub backup: BackupStatus,
    /// Secret storage.
    pub recovery: RecoveryStatus,
}

/// A step of enabling recovery, for a progress indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryStep {
    /// Starting.
    Starting,
    /// Creating the key backup.
    CreatingBackup,
    /// Creating the recovery key.
    CreatingRecoveryKey,
    /// Uploading room keys to the backup.
    BackingUp {
        /// Keys uploaded so far.
        uploaded: u64,
        /// Keys to upload in total.
        total: u64,
    },
}

/// Why an event cannot be decrypted, as the UI words it (4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UtdReason {
    /// No known reason: "waiting for this message".
    Unknown,
    /// Sent before this device/user joined the room.
    SentBeforeJoined,
    /// Old message and no key backup to get its key from.
    HistoricalNoBackup,
    /// Old message and this device is not verified (verify to get the key).
    HistoricalUnverifiedDevice,
    /// The sender withheld the key from this unverified device.
    WithheldUnverifiedDevice,
    /// The sender withheld the key on purpose.
    WithheldBySender,
    /// The sender's identity changed since it was verified.
    SenderIdentityChanged,
    /// The sender's device is not signed by its owner.
    SenderDeviceUnsigned,
    /// The sender's device is unknown to us.
    SenderDeviceUnknown,
}

/// Identifies one verification flow (to-device or in-room). Pass it back as received.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VerificationFlow {
    /// The other user (our own id for a self-verification).
    pub user: UserId,
    /// The flow id (transaction id or request event id).
    pub flow_id: String,
}

/// Where a verification flow is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerificationPhase {
    /// We sent the request, the other side has not answered.
    Waiting,
    /// The other side asked: accept or cancel.
    Requested,
    /// Both sides agreed; start SAS (or accept the SAS the other side starts).
    Ready,
    /// SAS is running; see `SasKeys`, `ConfirmSas`.
    Sas,
    /// Verified.
    Done,
    /// Ended because the SAS did not match (`MismatchedSas`, from either side): warn that the
    /// other party may not be who they claim.
    Mismatched,
    /// A QR verification is running.
    Qr,
    /// The other side scanned our QR code: the user confirms (`ConfirmQr`) or cancels.
    QrScanned,
    /// Ended without success.
    Cancelled {
        /// Why, for the UI copy and logs.
        reason: String,
        /// The SDK cancel code (for example `m.user` or `m.timeout`), for the UI copy.
        code: String,
        /// `true`: we cancelled.
        by_us: bool,
    },
}

/// The trust of one room member (4.10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberIdentity {
    /// The member.
    pub user: UserId,
    /// Their trust.
    pub trust: IdentityTrust,
}

/// One emoji of the short authentication string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SasEmoji {
    /// The emoji.
    pub symbol: String,
    /// Its English name (translated by the UI through the spec table).
    pub description: String,
}

/// How much the user trusts a user identity (4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdentityTrust {
    /// No cross-signing identity known for this user.
    NoIdentity,
    /// Not verified by us.
    Unverified,
    /// Verified by us.
    Verified,
    /// Verified before, but the identity changed: warn, then `PinIdentity` or
    /// `WithdrawVerification`.
    VerificationViolation,
}

/// Why an event gets a shield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShieldReason {
    /// Not enough information to check the authenticity.
    AuthenticityNotGuaranteed,
    /// The sending device is unknown to us.
    UnknownDevice,
    /// The sending device is not verified by its owner.
    UnsignedDevice,
    /// The sender is not verified by us.
    UnverifiedIdentity,
    /// The sender was verified and changed identity.
    VerificationViolation,
    /// The event sender does not match the key owner.
    MismatchedSender,
    /// Sent in clear text in an encrypted room.
    SentInClear,
}

/// The shield drawn next to an event (4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventShield {
    /// No shield.
    None,
    /// Grey shield: informational.
    Grey(ShieldReason),
    /// Red shield: untrusted.
    Red(ShieldReason),
}

/// The dehydrated device (MSC3814, `DEHYDRATED_DEVICES`) after a start or a stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DehydrationState {
    /// The device is up after a start. `device_id` is the one uploaded now, when the SDK reported it.
    Started {
        /// The uploaded dehydrated device, `None` when the SDK did not report its id.
        device_id: Option<String>,
    },
    /// Turned off: the dehydrated device is deleted from the homeserver.
    Stopped,
    /// The homeserver does not support dehydrated devices: nothing was done, no error to show.
    Unsupported,
    /// The start or the delete failed. The reason is only in the logs.
    Failed,
}

/// Commands for the crypto area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CryptoCmd {
    /// Health check: the area handler answers [`CryptoEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Starts (or restarts) the status watcher: [`CryptoEvt::Status`] now and on each change.
    /// Send it after login or session restore.
    WatchStatus,
    /// Starts (or restarts) the backup progress watcher ([`CryptoEvt::BackupProgress`]).
    WatchBackupProgress,
    /// Sets up recovery (secret storage and backup). Answers [`CryptoEvt::RecoveryKey`].
    EnableRecovery {
        /// Correlates the answer.
        request: RequestId,
        /// Derive the key from this passphrase instead of generating one.
        passphrase: Option<SecretString>,
    },
    /// Replaces the recovery key. Answers [`CryptoEvt::RecoveryKey`].
    ChangeRecoveryKey {
        /// Correlates the answer.
        request: RequestId,
        /// Derive the key from this passphrase instead of generating one.
        passphrase: Option<SecretString>,
    },
    /// Turns recovery off (deletes the secret storage). Answers [`CryptoEvt::RecoveryDisabled`].
    DisableRecovery {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Unlocks secret storage with a recovery key or passphrase and imports the secrets.
    /// Answers [`CryptoEvt::Recovered`]; a wrong key is `Event::Error` kind `Crypto`.
    RecoverWithKey {
        /// Correlates the answer.
        request: RequestId,
        /// Recovery key or passphrase.
        key: SecretString,
    },
    /// Fetches one room key from the backup (after an undecryptable event).
    /// Answers [`CryptoEvt::RoomKeyDownloaded`].
    DownloadRoomKey {
        /// Correlates the answer.
        request: RequestId,
        /// Room of the event.
        room: RoomId,
        /// Megolm session id of the event.
        session_id: String,
    },
    /// 4.2b: reset the cross-signing identity (and the server backup: confirm first). Answers
    /// `IdentityResetDone`, or `IdentityResetNeedsPassword` / `IdentityResetNeedsBrowser`.
    ResetIdentity {
        /// The request; the follow-up commands and events carry the same id.
        request: RequestId,
    },
    /// 4.2b: the password asked by `IdentityResetNeedsPassword`.
    ResetIdentityPassword {
        /// The `ResetIdentity` request.
        request: RequestId,
        /// The account password.
        password: SecretString,
    },
    /// 4.2b: abandon a pending identity reset (dialog dismissed).
    CancelIdentityReset {
        /// The `ResetIdentity` request.
        request: RequestId,
    },
    /// 4.4: start emitting `VerificationRequested` for requests from other devices and users.
    WatchVerification,
    /// 4.4: ask to verify. `user: None` verifies this device against our other devices
    /// (self-verification). Answers `VerificationStarted`.
    RequestVerification {
        /// The request being answered.
        request: RequestId,
        /// The user to verify, or `None` for our own other devices.
        user: Option<UserId>,
        /// Only for our own user: request verification with this device alone (`user` must be
        /// `None` or our own id). `None` asks all the devices of `user`.
        device: Option<DeviceId>,
    },
    /// 4.4: accept an incoming request.
    AcceptVerification {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.4: cancel a flow at any stage (also "decline").
    CancelVerification {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.4: propose SAS once the flow is `Ready` (we start it).
    StartSas {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.4: accept the SAS the other side started.
    AcceptSas {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.4: the emoji/decimals match.
    ConfirmSas {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.4: the emoji/decimals do not match (not the same as `CancelVerification`).
    SasMismatch {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.7: read the trust of a user identity. Answers `UserIdentity`.
    GetUserIdentity {
        /// The request being answered.
        request: RequestId,
        /// The user.
        user: UserId,
    },
    /// 4.7: accept a changed identity (pin it). Answers `UserIdentity`.
    PinIdentity {
        /// The request being answered.
        request: RequestId,
        /// The user.
        user: UserId,
    },
    /// 4.7: withdraw our verification of a user. Answers `UserIdentity`.
    WithdrawVerification {
        /// The request being answered.
        request: RequestId,
        /// The user.
        user: UserId,
    },
    /// 4.9: export the room keys to an encrypted file. Answers `RoomKeysExported`.
    ExportRoomKeys {
        /// The request being answered.
        request: RequestId,
        /// The file to write.
        path: String,
        /// Encrypts the file.
        passphrase: SecretString,
    },
    /// 4.9: import room keys from an encrypted file. Answers `RoomKeysImported`.
    ImportRoomKeys {
        /// The request being answered.
        request: RequestId,
        /// The file to read.
        path: String,
        /// Decrypts the file.
        passphrase: SecretString,
    },
    /// 4.10: trust of every member of a room. Answers `RoomIdentities`.
    GetRoomIdentities {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
    },
    /// 4.5: the flow is `Ready`: produce our QR code. Answers `QrCode` (or an error when the
    /// other side cannot scan).
    ShowQr {
        /// The flow.
        flow: VerificationFlow,
    },
    /// 4.5: we scanned the other side's QR code (payload bytes decoded by the platform).
    ScanQrBytes {
        /// The flow.
        flow: VerificationFlow,
        /// The decoded payload.
        data: Vec<u8>,
    },
    /// 4.5: we have a screenshot or photo of the other side's QR code: decode and scan it.
    ScanQrImage {
        /// The flow.
        flow: VerificationFlow,
        /// The image file.
        path: String,
    },
    /// 4.5: the other side scanned our code and the user confirms it matches.
    ConfirmQr {
        /// The flow.
        flow: VerificationFlow,
    },
}

/// Events from the crypto area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CryptoEvt {
    /// Answer to [`CryptoCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// The own crypto state (first value right after `WatchStatus`, then on change).
    Status(CryptoStatus),
    /// Progress of `EnableRecovery`.
    RecoveryProgress {
        /// The request being served.
        request: RequestId,
        /// Where it is.
        step: RecoveryStep,
    },
    /// The new recovery key: show it once, never store it.
    RecoveryKey {
        /// The request being answered.
        request: RequestId,
        /// The key (or the passphrase-derived key).
        key: SecretString,
    },
    /// Answer to `DisableRecovery`.
    RecoveryDisabled {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to `EnableRecovery` when a key backup already exists on the server (set up
    /// elsewhere): recovery cannot be enabled over it. The UI asks for the existing recovery key,
    /// and offers the identity reset from there.
    RecoveryExists {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to `RecoverWithKey`: secrets imported and this device is verified.
    Recovered {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to `RecoverWithKey` when the secrets were imported (backup unlocked) but this device
    /// is still not verified: the key storage does not hold the account's cross-signing keys. The
    /// UI should offer to reset the identity.
    RecoveredUnverified {
        /// The request being answered.
        request: RequestId,
    },
    /// Room keys uploaded to the backup. `uploaded >= total` means nothing is being uploaded: the
    /// round is done, or it stopped on an error (`(0, 0)`; the SDK retries by itself).
    BackupProgress {
        /// Keys uploaded so far.
        uploaded: u64,
        /// Keys to upload in total.
        total: u64,
    },
    /// Answer to `DownloadRoomKey`.
    RoomKeyDownloaded {
        /// The request being answered.
        request: RequestId,
        /// `false`: the backup has no such key.
        found: bool,
    },
    /// An event could not be decrypted (from the timeline hook, 4.8).
    UnableToDecrypt {
        /// The event.
        event: EventId,
        /// Why, for the placeholder copy.
        reason: UtdReason,
    },
    /// 4.2b: the server wants the account password (user-interactive auth).
    IdentityResetNeedsPassword {
        /// The `ResetIdentity` request.
        request: RequestId,
    },
    /// 4.2b: approval is done in the browser; the page was opened through the URL opener.
    /// The reset completes by itself (`IdentityResetDone`) or ends with an error.
    IdentityResetNeedsBrowser {
        /// The `ResetIdentity` request.
        request: RequestId,
    },
    /// 4.2b: the identity was reset.
    IdentityResetDone {
        /// The `ResetIdentity` request.
        request: RequestId,
    },
    /// 4.2b: answer to `CancelIdentityReset`.
    IdentityResetCancelled {
        /// The `ResetIdentity` request.
        request: RequestId,
    },
    /// 4.4: a verification request exists (incoming, or ours after `RequestVerification`).
    VerificationRequested {
        /// The flow.
        flow: VerificationFlow,
        /// `true`: we sent it.
        we_started: bool,
        /// `true`: between our own devices.
        self_verification: bool,
        /// The other device, when the flow is to-device.
        other_device: Option<DeviceId>,
    },
    /// 4.4: answer to `RequestVerification`.
    VerificationStarted {
        /// The request being answered.
        request: RequestId,
        /// The new flow.
        flow: VerificationFlow,
    },
    /// 4.4: a flow changed phase.
    VerificationState {
        /// The flow.
        flow: VerificationFlow,
        /// The new phase.
        phase: VerificationPhase,
    },
    /// 4.4: the SAS to compare. `emojis` is `None` when the other side only supports decimals.
    SasKeys {
        /// The flow.
        flow: VerificationFlow,
        /// The seven emoji.
        emojis: Option<Vec<SasEmoji>>,
        /// The three decimal numbers.
        decimals: (u16, u16, u16),
    },
    /// 4.7: trust of a user identity (answer to `GetUserIdentity`, `PinIdentity`,
    /// `WithdrawVerification`).
    UserIdentity {
        /// The request being answered.
        request: RequestId,
        /// The user.
        user: UserId,
        /// Their trust now.
        trust: IdentityTrust,
    },
    /// 4.9: answer to `ExportRoomKeys`.
    RoomKeysExported {
        /// The request being answered.
        request: RequestId,
    },
    /// 4.9: answer to `ImportRoomKeys`.
    RoomKeysImported {
        /// The request being answered.
        request: RequestId,
        /// Keys that were new to this device.
        imported: u64,
        /// Keys in the file.
        total: u64,
    },
    /// 4.10: answer to `GetRoomIdentities`.
    RoomIdentities {
        /// The request being answered.
        request: RequestId,
        /// The room.
        room: RoomId,
        /// One entry per joined or invited member.
        members: Vec<MemberIdentity>,
    },
    /// 4.5: our QR code, to render (answer to `ShowQr`).
    QrCode {
        /// The flow.
        flow: VerificationFlow,
        /// The QR payload bytes.
        data: Vec<u8>,
    },
    /// Answer to a verification of this device that just succeeded: the account's private
    /// self-signing or user-signing key is missing locally and secret storage exists. The UI
    /// should prompt for the recovery key or passphrase to fetch them.
    RecoveryKeyNeeded {
        /// The verification flow that just ended successfully.
        flow: VerificationFlow,
    },
    /// The dehydrated device started or stopped (`DEHYDRATED_DEVICES`). Sent in the background
    /// after a key entry (restore, enable, change of key) or when the setting is turned off; it
    /// answers no command. Never sent when the setting is off, except on turning it off.
    Dehydration {
        /// What happened.
        state: DehydrationState,
    },
}
