//! Crypto contract: verification, recovery, key backup (W4). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{EventId, RequestId, RoomId};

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
    /// Answer to `RecoverWithKey`: secrets imported.
    Recovered {
        /// The request being answered.
        request: RequestId,
    },
    /// Room keys uploaded to the backup (`uploaded == total` when done).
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
}
