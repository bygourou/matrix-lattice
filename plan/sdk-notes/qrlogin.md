# QR login (MSC4108), matrix-sdk 0.19.1, for F67

**Contents** (line ranges in this file):
- 8-12 intro  ·  13-24 New device (logs in)
- 26-35 Existing device (grants)  ·  37-40 QR data and image
- 42-43 Our code

Paths relative to `matrix-sdk-0.19.1/src/authentication/oauth/`. Feature `qrcode` is already on (root Cargo.toml:23).
Needs: homeserver rendezvous (`/_matrix/client/unstable/org.matrix.msc4108/rendezvous`) and MAS with `device_authorization_grant`
(`login.rs:392`, `NoDeviceAuthorizationEndpoint` mod.rs:1118). Not usable on a password-only server. MSC4388 QRs are rejected
(`qrcode/secure_channel/mod.rs:199`). Not verified against our testing/ stack (no live run yet).

## New device (logs in)
```rust
pub fn login_with_qr_code(&self, registration_data: Option<&ClientRegistrationData>) -> LoginWithQrCodeBuilder   // mod.rs:409
LoginWithQrCodeBuilder::scan(self, data: &QrCodeData) -> LoginWithQrCode                // mod.rs:1481  new device scans the existing device's QR
LoginWithQrCodeBuilder::generate(self) -> LoginWithGeneratedQrCode                      // mod.rs:1562  new device SHOWS a QR
// both are futures, Output = Result<(), QRCodeLoginError>; progress: .subscribe_to_progress() (login.rs:285, :364)
enum LoginProgress<Q> { Starting, EstablishingSecureChannel(Q), WaitingForToken{user_code}, SyncingSecrets, Done }   // login.rs:247
struct QrProgress { check_code: u8 }                                                    // mod.rs:320  (scan flow: show the code)
enum GeneratedQrProgress { QrReady(QrCodeData), QrScanned(CheckCodeSender) }            // mod.rs:334  (generate flow)
CheckCodeSender::send(&self, code: u8)                                                  // mod.rs:356  user types the code shown on the other device
enum QRCodeLoginError { OAuth, LoginFailure, UnexpectedMessage, SecureChannel, NotFound, CrossProcessRefreshLock, UserIdDiscovery, SessionTokens, DeviceKeyUpload, SecretImport, ServerReset }   // mod.rs:61
```

## Existing device (grants)
```rust
pub fn grant_login_with_qr_code(&self) -> GrantLoginWithQrCodeBuilder                   // mod.rs:418
GrantLoginWithQrCodeBuilder::scan(self, data) -> GrantLoginWithScannedQrCode            // mod.rs:1676
GrantLoginWithQrCodeBuilder::generate(self) -> GrantLoginWithGeneratedQrCode            // mod.rs:1757
// Output = Result<(), QRCodeGrantLoginError> (grant.rs:274, :364); progress grant.rs:266, :356
enum GrantLoginProgress<Q> { .., WaitingForAuth{verification_uri, continuation_sender}, .. }   // grant.rs:209
enum QRCodeGrantLoginError { InvalidCheckCode, UnsupportedProtocol, DeviceIDAlreadyInUse, DeviceNotFound, .. }   // mod.rs:141
```
Pairings: new-device `generate` <-> existing-device `scan`; new-device `scan` <-> existing-device `generate`. Grant device-creation timeout 10 s.

## QR data and image
- `matrix_sdk_base::crypto::types::qr_login::QrCodeData`: `from_bytes` :204, `to_bytes` :218, `from_base64` :226, `to_base64` :232 (matrix-sdk-crypto-0.19.1/src/types/qr_login/mod.rs). No image method.
- Display: iced feature `qr_code` already on (`qr_code::Data::new(bytes)`, used in ui screens/dialogs/share_room.rs:226).
- Decode an image: core/src/crypto/qr.rs `decode_qr_image` (rqrr, image already declared in core). Camera frames: platform `camera` feature (off by default), not reachable from core.

## Our code
core/src/session/{login.rs,oidc.rs,browser_login.rs,sso.rs}; commands `SessionCmd::{LoginPassword,LoginSso,LoginOidc,CancelLogin}` core/src/api/session.rs; events `SessionEvt::{LoggedIn,LoginWaitingForBrowser,LoginCancelled}`. No QR command or event yet.
