# matrix-sdk 0.19.1 — used by W4

**Contents** (line ranges in this file):
- 13-17 intro  ·  18-28 Naming collisions (read first)
- 30-48 Status and settings (4.1, 4.2)  ·  50-61 Cross-signing bootstrap and reset (4.2, 4.3)
- 63-87 Recovery (4.4)  ·  89-107 Backups (4.5)
- 109-136 Verification: requests (4.6)  ·  138-162 Verification: SAS (4.7)
- 164-178 Verification: QR (4.8)  ·  180-202 Identities and trust (4.9)
- 204-221 UTD classification (4.10)  ·  223-230 Key export and import (4.13)
- 232-255 Dehydrated devices (only if W4 lists them)  ·  257-262 Secret storage (used by 4.4 and dehydrated devices)
- 264-276 Pitfalls  ·  278-295 Test support

Source paths are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
`Result<T>` in matrix-sdk is `Result<T, matrix_sdk::Error>`. Paths: `matrix_sdk::...`,
`matrix_sdk::ruma::...` (ruma re-export), `matrix_sdk_ui::...` (timeline and UTD hook).
Each symbol is one signature line, with its `file:line` and a `4.x` task gotcha in the trailing comment.

## Naming collisions (read first)

- `matrix_sdk::encryption::{UserIdentity, Device, VerificationRequest, SasVerification,
  QrVerification, Verification, EncryptionSettings, LocalTrust}` are the **client types**. Use these.
- `matrix_sdk_crypto::{UserIdentity, Device, VerificationRequest, SasVerification, ...}` are the
  low-level state machines. Client code never names them.
- `matrix_sdk_crypto::EncryptionSettings` (`olm/group_sessions/outbound.rs:99`) is room-level. Never use it.
- `matrix_sdk` does **not** re-export `matrix_sdk_crypto`; core declares `matrix-sdk-base` (added in W0.8)
  for that: `matrix_sdk_base::crypto::{TrustRequirement, DecryptionSettings, UtdCause, DehydratedDeviceKey,
  DeviceData, UserIdentityData, …}` (`matrix_sdk_base::crypto` = `matrix_sdk_crypto`). For `QrCode`, check
  what `matrix_sdk_base::crypto` re-exports from `matrix_sdk_qrcode` before naming it.

## Status and settings (4.1, 4.2)

```rust
pub fn encryption(&self) -> Encryption                                   // client/mod.rs:923  4.1 cheap, do not cache
pub fn with_encryption_settings(mut self, settings: EncryptionSettings) -> Self   // client/builder/mod.rs:549  4.1 before build()
pub fn with_decryption_settings(mut self, settings: DecryptionSettings) -> Self   // client/builder/mod.rs:564  4.1 infer the type; default TrustRequirement::Untrusted (:175-176)
#[derive(Clone, Copy, Debug, Default)]
pub struct EncryptionSettings {                                          // encryption/mod.rs:265  4.1 build with ..Default::default()
    pub auto_enable_cross_signing: bool,
    pub backup_download_strategy: BackupDownloadStrategy,
    pub auto_enable_backups: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackupDownloadStrategy { OneShot, AfterDecryptionFailure, #[default] Manual }   // encryption/mod.rs:286  4.2 set it explicitly
pub fn verification_state(&self) -> Subscriber<VerificationState>        // encryption/mod.rs:1184  4.2 .get() then .next().await
pub enum VerificationState { Unknown, Verified, Unverified }             // encryption/mod.rs:315  4.2 Unknown = before first sync
pub async fn cross_signing_status(&self) -> Option<CrossSigningStatus>   // encryption/mod.rs:1121  4.2 None until olm machine ready
pub async fn wait_for_e2ee_initialization_tasks(&self)                   // encryption/mod.rs:2176  4.2 await before first encrypted action
```

## Cross-signing bootstrap and reset (4.2, 4.3)

```rust
pub async fn bootstrap_cross_signing(&self, auth_data: Option<AuthData>) -> Result<()>   // encryption/mod.rs:1527  4.3 call with None first, then UIA password
pub async fn reset_cross_signing(&self) -> Result<Option<CrossSigningResetHandle>>   // encryption/mod.rs:1593  4.3 None = done; Some = follow auth_type()
pub struct CrossSigningResetHandle { /* private */ }                    // encryption/mod.rs:336
pub fn auth_type(&self) -> &CrossSigningResetAuthType                   // encryption/mod.rs:363
pub async fn auth(&self, auth: Option<AuthData>) -> Result<()>          // encryption/mod.rs:370  4.3 auth(None) polls OAuth 500 ms, 2 min timeout: run in a task
pub async fn cancel(&self)                                              // encryption/mod.rs:425  4.3 call when the user dismisses
pub enum CrossSigningResetAuthType { Uiaa(UiaaInfo), OAuth(OAuthCrossSigningResetInfo) }   // encryption/mod.rs:433  4.3 OAuth: open approval_url via crates/platform
pub struct OAuthCrossSigningResetInfo { pub approval_url: Url, pub session: Option<String> }   // encryption/mod.rs:458  4.3 Url opened by platform
```

## Recovery (4.4)

```rust
pub fn recovery(&self) -> Recovery                                       // encryption/mod.rs:1941  4.4 entry point
pub fn state(&self) -> RecoveryState                                     // encryption/recovery/mod.rs:144  4.4 one-shot read
pub fn state_stream(&self) -> impl Stream<Item = RecoveryState> + use<>  // encryption/recovery/mod.rs:176  4.4 use for the UI; cancel on logout
pub enum RecoveryState { Unknown, Enabled, Disabled, Incomplete }        // encryption/recovery/types.rs:87  4.4 Incomplete = secrets exist, this device lacks them
pub fn enable(&self) -> Enable<'_>                                       // encryption/recovery/mod.rs:235  4.4 IntoFuture, Output = Result<String>
pub fn subscribe_to_progress(&self) -> impl Stream<Item = Result<EnableProgress, BroadcastStreamRecvError>> + use<>   // recovery/futures.rs:53  4.4 on Enable
pub fn wait_for_backups_to_upload(mut self) -> Self                      // recovery/futures.rs:66  4.4 on Enable
pub fn with_passphrase(mut self, passphrase: &str) -> Self               // recovery/futures.rs:75  4.4 on Enable/Reset/RecoverAndReset (:82, :160, :209)
pub enum EnableProgress { Starting, CreatingBackup, CreatingRecoveryKey, BackingUp(RoomKeyCounts), RoomKeyUploadError, Done { recovery_key: String } }   // recovery/types.rs:51  4.4 Done holds the key: never log it
pub async fn recover(&self, recovery_key: &str) -> Result<()>            // encryption/recovery/mod.rs:489  4.4 key or passphrase; no retry loop
pub fn reset_key(&self) -> Reset<'_>                                     // encryption/recovery/mod.rs:359  4.4 output Result<String>, the new key
pub fn recover_and_reset<'a>(&'a self, old_key: &'a str) -> RecoverAndReset<'a>   // encryption/recovery/mod.rs:386  4.4 output Result<String>
pub async fn recover_and_fix_backup(&self, recovery_key: &str) -> Result<()>     // encryption/recovery/mod.rs:528  4.4
pub async fn is_last_device(&self) -> Result<bool>                       // encryption/recovery/mod.rs:566  4.4
pub async fn disable(&self) -> Result<()>                                // encryption/recovery/mod.rs:302  4.4
pub async fn reset_identity(&self) -> Result<Option<IdentityResetHandle>>   // encryption/recovery/mod.rs:438  4.4 deletes the backup first: confirm
pub struct IdentityResetHandle { /* private */ }                         // encryption/recovery/mod.rs:777  4.4 same UIA/OAuth flow
pub fn auth_type(&self) -> &CrossSigningResetAuthType                    // encryption/recovery/mod.rs:785  4.4
pub async fn reset(&self, auth: Option<AuthData>) -> Result<()>          // encryption/recovery/mod.rs:791  4.4
pub async fn cancel(&self)                                               // encryption/recovery/mod.rs:802  4.4
pub enum RecoveryError { BackupExistsOnServer, Sdk, SecretStorage }   // encryption/recovery/types.rs:32  4.4 BackupExistsOnServer: call recover, not enable
```

## Backups (4.5)

```rust
pub fn backups(&self) -> Backups                                         // encryption/mod.rs:1936  4.5 entry point
pub async fn create(&self) -> Result<(), Error>                          // encryption/backups/mod.rs:97  4.5 prefer recovery().enable()
pub async fn disable(&self) -> Result<(), Error>                         // encryption/backups/mod.rs:213  4.5
pub async fn disable_and_delete(&self) -> Result<(), Error>              // encryption/backups/mod.rs:276  4.5 destructive: confirm
pub async fn are_enabled(&self) -> bool                                  // encryption/backups/mod.rs:398  4.5 local check
pub async fn fetch_exists_on_server(&self) -> Result<bool, Error>        // encryption/backups/mod.rs:412  4.5 asks the server
pub fn state(&self) -> BackupState                                       // encryption/backups/mod.rs:390  4.5 one-shot
pub fn state_stream(&self) -> impl Stream<Item = Result<BackupState, BroadcastStreamRecvError>> + use<>   // encryption/backups/mod.rs:383  4.5 Err = Lagged: keep consuming
pub enum BackupState { Unknown, Creating, Enabling, Resuming, Enabled, Downloading, Disabling }   // encryption/backups/types.rs:122  4.5 Downloading also during restore
pub enum UploadState { Idle, Uploading(RoomKeyCounts), Error, Done }     // encryption/backups/types.rs:37  4.5
pub fn wait_for_steady_state(&self) -> WaitForSteadyState<'_>           // encryption/backups/mod.rs:345  4.5 before bulk actions (logout)
pub enum SteadyStateError { BackupDisabled, Connection, Lagged }   // encryption/backups/futures.rs  4.5 output Result<(), SteadyStateError>
pub async fn download_room_keys_for_room(&self, room_id: &RoomId) -> Result<(), Error>   // encryption/backups/mod.rs:469  4.5 network: run in a task
pub async fn download_room_key(&self, room_id: &RoomId, session_id: &str) -> Result<bool, Error>   // encryption/backups/mod.rs:501  4.5 false = server has no key
pub fn room_keys_for_room_stream(&self, room_id: &RoomId) -> impl Stream<Item = Result<BTreeMap<String, BTreeSet<String>>, BroadcastStreamRecvError>> + use<>   // encryption/backups/mod.rs:441  4.5
```

## Verification: requests (4.6)

```rust
pub async fn request_verification(&self) -> Result<VerificationRequest, RequestVerificationError>   // encryption/identities/users.rs:187  4.6 may create a DM room
pub async fn request_verification(&self) -> Result<VerificationRequest>  // encryption/identities/devices.rs:142  4.6 no room creation
pub enum RequestVerificationError { Sdk, RoomCreation(OwnedUserId) }   // encryption/identities/mod.rs:108  4.6
pub async fn get_verification_request(&self, user_id: &UserId, flow_id: impl AsRef<str>) -> Option<VerificationRequest>   // encryption/mod.rs:1207  4.6 re-attach to a sync'd request
pub async fn get_verification(&self, user_id: &UserId, flow_id: &str) -> Option<Verification>   // encryption/mod.rs:1189  4.6
pub async fn accept(&self) -> Result<()>                                 // encryption/verification/requests.rs:148  4.6
pub async fn accept_with_methods(&self, methods: Vec<VerificationMethod>) -> Result<()>   // requests.rs:162  4.6
pub async fn generate_qr_code(&self) -> Result<Option<QrVerification>>   // requests.rs:172  4.6 None = other side cannot: show "not supported"
pub async fn scan_qr_code(&self, data: QrVerificationData) -> Result<Option<QrVerification>>   // requests.rs:189  4.6
pub async fn start_sas(&self) -> Result<Option<SasVerification>>         // requests.rs:199  4.6 None = not supported
pub async fn cancel(&self) -> Result<()>                                 // requests.rs:207  4.6
pub fn changes(&self) -> impl Stream<Item = VerificationRequestState> + use<>   // requests.rs:250  4.6 use for the UI
pub fn state(&self) -> VerificationRequestState                          // requests.rs:260  4.6 sync, no await
pub fn room_id(&self) -> Option<&RoomId>                                 // requests.rs:265  4.6 sync
pub enum VerificationRequestState {                                      // encryption/verification/requests.rs:35  4.6
    Created { our_methods: Vec<VerificationMethod> },
    Requested { their_methods: Vec<VerificationMethod>, other_device_data: DeviceData },
    Ready { their_methods: Vec<VerificationMethod>, our_methods: Vec<VerificationMethod>, other_device_data: DeviceData },
    Transitioned { verification: Verification, other_device_data: DeviceData },   // match SasV1 / QrV1
    Done,
    Cancelled(CancelInfo),
}
// Sync getters (no await): is_done, is_cancelled, is_ready, is_passive, we_started, flow_id,
// other_user_id, own_user_id, is_self_verification, their_supported_methods, cancel_info.
```

## Verification: SAS (4.7)

```rust
pub async fn accept(&self) -> Result<()>                                 // encryption/verification/sas.rs:32  4.7
pub async fn accept_with_settings(&self, settings: AcceptSettings) -> Result<()>   // sas.rs:73  4.7
pub async fn confirm(&self) -> Result<()>                                // sas.rs:81  4.7 only after the user matches emoji
pub async fn mismatch(&self) -> Result<()>                               // sas.rs:97  4.7 sends mismatched-SAS code: not cancel
pub async fn cancel(&self) -> Result<()>                                 // sas.rs:106  4.7 aborts without that code
pub fn emoji(&self) -> Option<[Emoji; 7]>                                // sas.rs:155  4.7 None until KeysExchanged
pub fn decimals(&self) -> Option<(u16, u16, u16)>                        // sas.rs:160  4.7 None until KeysExchanged
pub fn supports_emoji(&self) -> bool                                     // sas.rs:166  4.7
pub fn can_be_presented(&self) -> bool                                   // sas.rs:176  4.7 check before the comparison UI
pub fn other_device(&self) -> &DeviceData                                // sas.rs:197  4.7 DeviceData = matrix_sdk_base::crypto::DeviceData
pub fn changes(&self) -> impl Stream<Item = SasState> + use<>           // sas.rs:320  4.7
pub fn state(&self) -> SasState                                          // sas.rs:328  4.7 sync
pub enum SasState {                                                      // matrix-sdk-crypto verification/sas/mod.rs:118  4.7
    Created { protocols: SasV1Content }, Started { protocols: SasV1Content },
    Accepted { accepted_protocols: AcceptedProtocols },
    KeysExchanged { emojis: Option<EmojiShortAuthString>, decimals: (u16, u16, u16) },
    Confirmed,
    Done { verified_devices: Vec<DeviceData>, verified_identities: Vec<UserIdentityData> },   // only success state
    Cancelled(CancelInfo),
}
pub fn cancel_code(&self) -> &CancelCode                                 // matrix-sdk-crypto verification/mod.rs:330  4.7 CancelInfo; reason() :325, cancelled_by_us() :335
```

## Verification: QR (4.8)

```rust
pub fn to_bytes(&self) -> Result<Vec<u8>, EncodingError>                 // encryption/verification/qrcode.rs:94  4.8 QR payload, sync
pub fn to_qr_code(&self) -> Result<QrCode, EncodingError>                // qrcode.rs:85  4.5 QrCode: check `matrix_sdk_base::crypto` re-exports; render the bytes in ui
pub fn has_been_scanned(&self) -> bool                                   // qrcode.rs:48  4.8 sync
pub async fn confirm(&self) -> Result<()>                                // qrcode.rs:99  4.8 only after on-screen confirm
pub async fn cancel(&self) -> Result<()>                                 // qrcode.rs:108  4.8
pub fn changes(&self) -> impl Stream<Item = QrVerificationState> + use<>   // qrcode.rs:210  4.8
pub fn state(&self) -> QrVerificationState                               // qrcode.rs:218  4.8 sync
pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Result<Self, DecodingError>   // matrix-sdk-qrcode types.rs:134  4.8 parse scanned payload (QrVerificationData)
pub enum QrVerificationState { Started, Scanned, Confirmed, Reciprocated,   // matrix-sdk-crypto verification/qrcode.rs:97  4.8
    Done { verified_devices: Vec<DeviceData>, verified_identities: Vec<UserIdentityData> }, Cancelled(CancelInfo) }
pub enum Verification { SasV1(SasVerification), QrV1(QrVerification) }   // encryption/verification/mod.rs:56  4.8
```

## Identities and trust (4.9)

```rust
pub async fn get_user_identity(&self, user_id: &UserId) -> Result<Option<UserIdentity>, CryptoStoreError>   // encryption/mod.rs:1349  4.9 LOCAL store only
pub async fn request_user_identity(&self, user_id: &UserId) -> Result<Option<UserIdentity>>   // encryption/mod.rs:1397  4.9 NETWORK keys query
pub async fn get_device(&self, user_id: &UserId, device_id: &DeviceId) -> Result<Option<Device>, CryptoStoreError>   // encryption/mod.rs:1252  4.9 LOCAL
pub async fn get_own_device(&self) -> Result<Option<Device>, CryptoStoreError>   // encryption/mod.rs:1269  4.9 LOCAL
pub fn user_id(&self) -> &UserId                                         // encryption/identities/users.rs:132  4.9
pub fn is_verified(&self) -> bool                                        // users.rs:407  4.9
pub fn was_previously_verified(&self) -> bool                            // users.rs:415  4.9 pinned identity hint
pub fn has_verification_violation(&self) -> bool                         // users.rs:429  4.9 identity changed after verify: warn
pub async fn verify(&self) -> Result<(), ManualVerifyError>              // users.rs:358  4.9 needs cross-signing
pub async fn withdraw_verification(&self) -> Result<(), CryptoStoreError>   // users.rs:424  4.9 confirm first
pub async fn pin(&self) -> Result<(), CryptoStoreError>                  // users.rs:447  4.9 accept changed identity
pub enum ManualVerifyError { Http, Signature }                 // encryption/identities/mod.rs:97  4.9
pub fn is_verified(&self) -> bool                                        // encryption/identities/devices.rs:421  4.9 legacy: prefer the next line
pub fn is_verified_with_cross_signing(&self) -> bool                     // devices.rs:536  4.9
pub fn is_cross_signed_by_owner(&self) -> bool                           // devices.rs:553  4.9
pub async fn verify(&self) -> Result<(), ManualVerifyError>              // devices.rs:291  4.9
pub async fn set_local_trust(&self, trust_state: LocalTrust) -> Result<(), CryptoStoreError>   // devices.rs:548  4.9 local trust only, not verification
pub async fn start_verification(&self) -> Result<SasVerification>        // devices.rs:235  4.9 legacy: use request_verification
pub enum LocalTrust { Verified, BlackListed, Ignored, Unset }            // matrix-sdk-crypto identities/device.rs:611  4.9 Verified=0 .. Unset=3
```

## UTD classification (4.10)

```rust
pub enum UtdCause { Unknown, SentBeforeWeJoined, VerificationViolation, UnsignedDevice,   // matrix-sdk-crypto types/events/utd_cause.rs:24  4.10
    UnknownDevice, HistoricalMessageAndBackupIsDisabled, WithheldForUnverifiedOrInsecureDevice,
    WithheldBySender, HistoricalMessageAndDeviceIsUnverified }   // not re-exported: reach it via info.cause
pub trait UnableToDecryptHook: std::fmt::Debug + SendOutsideWasm + SyncOutsideWasm {   // matrix-sdk-ui unable_to_decrypt_hook.rs:41  4.10 derive Debug
    fn on_utd(&self, info: UnableToDecryptInfo);                         // 4.10 runs on the timeline path: never block, send over a channel
}
pub struct UnableToDecryptInfo {                                         // unable_to_decrypt_hook.rs:53  4.10
    pub event_id: OwnedEventId, pub time_to_decrypt: Option<Duration>, pub cause: UtdCause,
    pub event_local_age_millis: i64, pub user_trusts_own_identity: bool, pub sender_homeserver: OwnedServerName,
    // more fields in the struct: read it before using them
}
pub fn new(parent: Arc<dyn UnableToDecryptHook>, client: Client) -> Self   // unable_to_decrypt_hook.rs:137  4.10 wrap: Arc::new(...)
pub fn with_max_delay(mut self, delay: Duration) -> Self                 // unable_to_decrypt_hook.rs:193  4.10 delays report: late keys are not UTDs
pub fn with_unable_to_decrypt_hook(mut self, hook: Arc<UtdHookManager>) -> Self   // matrix-sdk-ui timeline/builder.rs:83  4.10
```

## Key export and import (4.13)

```rust
pub async fn export_room_keys(&self, path: PathBuf, passphrase: &str, predicate: impl FnMut(&InboundGroupSession) -> bool) -> Result<()>   // encryption/mod.rs:1765  4.13 infer the closure type; |_| true exports all
pub async fn import_room_keys(&self, path: PathBuf, passphrase: &str) -> Result<RoomKeyImportResult, RoomKeyImportError>   // encryption/mod.rs:1827  4.13 off the UI thread
pub struct RoomKeyImportResult { pub imported_count: usize, pub total_count: usize, pub keys: BTreeMap<OwnedRoomId, BTreeMap<String, BTreeSet<String>>> }   // matrix-sdk-crypto lib.rs:60  4.13
pub enum RoomKeyImportError { SerdeJson, StoreClosed, Io, CryptoStore, Export }   // matrix-sdk error.rs:551  4.13 Export: generic "wrong passphrase or file" message
```

## Dehydrated devices (only if W4 lists them)

```rust
pub fn dehydrated_devices(&self) -> DehydratedDevices                    // encryption/mod.rs:1952  DehydratedDeviceKey via matrix_sdk_base::crypto
pub async fn is_supported(&self) -> Result<bool, DehydratedDeviceError>  // encryption/dehydrated_devices.rs:314
pub async fn create(&self, display_name: Option<&str>, pickle_key: &DehydratedDeviceKey) -> Result<OwnedDeviceId, DehydratedDeviceError>   // dehydrated_devices.rs:358
pub async fn rehydrate(&self, pickle_key: &DehydratedDeviceKey) -> Result<bool, DehydratedDeviceError>   // dehydrated_devices.rs:416
pub async fn delete(&self) -> Result<(), DehydratedDeviceError>          // dehydrated_devices.rs:737
pub fn start<'a>(&'a self, secret_store: &'a SecretStore) -> StartDehydration<'a>   // dehydrated_devices.rs:645  output Result<(), DehydratedDeviceError> (:920)
pub enum DehydratedDeviceError { Http, Crypto, Olm }      // dehydrated_devices.rs:120
```

Behaviour to know (matrix-sdk 0.19.1, `encryption/dehydrated_devices.rs`):
- `start` swallows a rehydration failure: it emits `DehydratedDeviceEvent::RehydrationError` and
  goes on, then `schedule_dehydration` calls `create`, which replaces the device on the server.
  Room keys queued for the old device can be lost. `start` returns `Ok`, so the caller must read
  the state stream for `RehydrationError`. No public API rehydrates with the stored pickle key
  without `start`, so there is no retry of the rehydration alone.
- `start` needs a `SecretStore`, which only `open_secret_store(recovery_key)` builds (private
  fields). So the start cannot run at launch.
- `delete` returns `Ok` when the server answers 404 or unrecognized; it emits `Deleted` only when
  it removed a device. Use `is_supported` to tell an unsupported server apart.
- The device id is not returned by `start`; read `DehydratedDeviceEvent::Uploaded` from the
  state stream, subscribed before `start`. `state_stream` is a broadcast: a lagged item drops events.

## Secret storage (used by 4.4 and dehydrated devices)

```rust
pub fn secret_storage(&self) -> SecretStorage                            // encryption/mod.rs:1931  storage key from the recovery flow, never persisted
pub async fn open_secret_store(&self, secret_storage_key: &str) -> Result<SecretStore>   // encryption/secret_storage/mod.rs:263
```

## Pitfalls

- Crypto types missing from `matrix_sdk::encryption` are reached through `matrix_sdk_base::crypto::…` (core
  dependency since W0.8). Don't add another crate for them.
- `matrix_sdk::encryption::EncryptionSettings` (client) and `matrix_sdk_crypto::EncryptionSettings` (room) share a name. Use the client one.
- `request_user_identity` goes to the network; `get_user_identity`, `get_device` and `get_own_device` read the local store only.
- `reset_identity` destroys the server backup first: confirm with the user.
- `auth(None)` on an OAuth reset polls for up to 2 minutes: run it in a task and offer cancel.
- `mismatch` is not `cancel`: they send different codes. Use `mismatch` when emoji or decimals differ.
- `on_utd` runs on the timeline path: never block or do I/O in it.
- Defaults are product decisions: `EncryptionSettings::default()` disables auto cross-signing and auto backups; `BackupDownloadStrategy` defaults to `Manual`; `TrustRequirement` defaults to `Untrusted`.
- `RecoveryState::Unknown`, `VerificationState::Unknown` and `BackupState::Unknown` happen before the first sync: do not show "unverified" or "disabled" for them.
- Recovery keys, passphrases and `AuthData` must never reach logs or `Debug` output.

## Test support

`test_utils` is behind `#[cfg(any(test, feature = "testing"))]` (`matrix-sdk-0.19.1/src/test_utils/mod.rs`, `lib.rs:105-109`);
core dev-deps enable `testing`. The encryption mocks are behind `#[cfg(feature = "e2e-encryption")]` (`mocks/mod.rs:76-77`).

```rust
impl MatrixMockServer {                                                  // test_utils/mocks/mod.rs:160 (struct), encryption.rs:80 (impl)
    pub async fn mock_crypto_endpoints_preset(&self);                    // encryption.rs:244
    pub async fn exchange_e2ee_identities(&self, alice: &Client, bob: &Client);   // encryption.rs:116
    pub async fn set_up_alice_and_bob_for_encryption(&self) -> (Client, Client);  // encryption.rs:142
    pub async fn mock_capture_put_to_device(&self, sender_user_id: &UserId) -> (MockGuard, impl Future<Output = Raw<EncryptedToDeviceEvent>> + use<>);   // encryption.rs:343
    pub async fn mock_capture_put_to_device_then_sync_back<'a>(&'a self, sender_user_id: &UserId, recipient: &'a Client) -> impl Future<Output = Raw<EncryptedToDeviceEvent>> + 'a;   // encryption.rs:409
}
```
Endpoint mocks in `mocks/mod.rs` (read the line before calling): room keys version (`881, 888, 895`),
upload and query keys (`1124, 1131`), cross-signing upload (`1145, 1155`), dehydrated device
(`1166, 1175, 1184, 1195`), secret storage and master key (`1339, 1392, 1427`). If a mock you need is
not listed, stop and report it. Do not write raw HTTP mocks by guessing paths.
