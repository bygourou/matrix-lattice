//! Session contract: login, logout, session restore, server info (W1). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::crypto::DeviceVerification;
use super::{DeviceId, MxcUri, RequestId, UserId};

/// A password. `Debug` never prints it, so logging a command cannot leak it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Password(pub String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

/// Commands for the session area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SessionCmd {
    /// Health check: the area handler answers [`SessionEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Reads the spec versions and login flows of a homeserver, before any login.
    FetchServerInfo {
        /// Echoed back in the answer.
        request: RequestId,
        /// A server name (`matrix.org`) or a homeserver URL.
        server: String,
    },
    /// Logs in with a username and password. The answer is [`SessionEvt::LoggedIn`].
    LoginPassword {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
        /// A user ID (`@alice:example.org`) or just the local part.
        username: String,
        /// The account password.
        password: Password,
    },
    /// Re-authenticates the soft-logged-out account (see [`SessionEvt::SoftLogout`]) with its
    /// password, keeping its store and device ID. The answer is [`SessionEvt::LoggedIn`].
    ReauthPassword {
        /// Echoed back in the answer.
        request: RequestId,
        /// The account password.
        password: Password,
    },
    /// Re-authenticates a soft-logged-out OIDC account through the browser, keeping its store and
    /// device ID. Same answers as [`SessionCmd::LoginOidc`].
    ReauthOidc {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Opens `url` in the system browser (links in messages, w6-4). Only `http`, `https` and
    /// `mailto` are accepted. No answer; a refused or failed open is an `Event::Error`.
    OpenUrl {
        /// The link target.
        url: String,
    },
    /// Restores the saved session at app start. The answer is [`SessionEvt::Restored`] or
    /// [`SessionEvt::LoginRequired`].
    RestoreSession {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Logs in through the browser with an SSO identity provider. The core opens the
    /// browser, then answers [`SessionEvt::LoggedIn`], an error, or [`SessionEvt::LoginCancelled`].
    LoginSso {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
        /// The chosen [`SsoProvider::id`], or `None` for the server's default.
        provider_id: Option<String>,
    },
    /// Logs in through the browser with the homeserver's OIDC provider (MAS). Same answers as
    /// [`SessionCmd::LoginSso`].
    LoginOidc {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
        /// Opens the provider's account-creation page first (OAuth `prompt=create`). `false`
        /// for a sign-in.
        sign_up: bool,
    },
    /// Logs this device in by showing a QR code for another device to scan (MSC4108). The core
    /// answers with [`SessionEvt::QrLoginProgress`] events, then [`SessionEvt::LoggedIn`],
    /// [`SessionEvt::LoginCancelled`] or an error. Progress [`QrLoginProgress::QrScanned`] is
    /// followed by the check code to send with [`SessionCmd::QrLoginCheckCode`].
    LoginQrGenerate {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
    },
    /// Logs this device in by scanning the QR code shown by another device (MSC4108). Same
    /// answers as [`SessionCmd::LoginQrGenerate`], with [`QrLoginProgress::ShowCheckCode`] for
    /// the code to show to the other device. An unreadable `qr` is answered with an error.
    LoginQrScan {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
        /// The raw bytes read from the QR code, as the QR decoder returns them.
        qr: Vec<u8>,
    },
    /// Sends the check code typed by the user to a [`SessionCmd::LoginQrGenerate`] waiting for
    /// it. No answer: a code for an unknown or finished login is ignored, and a code above 99
    /// (check codes are two digits) is ignored too, so the login keeps waiting for a valid one.
    QrLoginCheckCode {
        /// The `request` of the `LoginQrGenerate` waiting for the code.
        login: RequestId,
        /// The code shown on the other device, 0 to 99.
        code: u8,
    },
    /// Grants a login to a new device by scanning the QR code it shows (MSC4108). This device
    /// is already logged in. The core answers with [`SessionEvt::QrGrantProgress`] events, then
    /// [`SessionEvt::QrGrantDone`], [`SessionEvt::LoginCancelled`] or an error. Progress
    /// [`QrGrantProgress::ShowCheckCode`] carries the code to show, which the user types on the
    /// new device. Then [`QrGrantProgress::WaitingForAuth`] asks the user to approve in the
    /// browser, and [`SessionCmd::GrantQrContinue`] is sent once that page is open.
    GrantQrScan {
        /// Echoed back in the answers.
        request: RequestId,
        /// The raw bytes read from the QR code of the new device, as the QR decoder returns them.
        qr: Vec<u8>,
    },
    /// Grants a login to a new device that scans a QR code shown here (MSC4108). This device is
    /// already logged in. Same answers as [`SessionCmd::GrantQrScan`], with
    /// [`QrGrantProgress::QrReady`] for the code to show and [`QrGrantProgress::QrScanned`] when
    /// the new device scanned it: the code the new device shows is then sent with
    /// [`SessionCmd::GrantQrCheckCode`].
    GrantQrGenerate {
        /// Echoed back in the answers.
        request: RequestId,
    },
    /// Sends the check code typed by the user to a [`SessionCmd::GrantQrGenerate`] waiting for
    /// it. No answer: a code for an unknown or finished grant is ignored, and a code above 99 is
    /// ignored too, so the grant keeps waiting for a valid one.
    GrantQrCheckCode {
        /// The `request` of the `GrantQrGenerate` waiting for the code.
        login: RequestId,
        /// The code shown on the new device, 0 to 99.
        code: u8,
    },
    /// Confirms that the approval page of a [`SessionCmd::GrantQrScan`] or
    /// [`SessionCmd::GrantQrGenerate`] is open in the browser ([`QrGrantProgress::WaitingForAuth`]),
    /// so the grant goes on and waits for the new device to finish. No answer: a grant that is not
    /// waiting for it ignores it.
    GrantQrContinue {
        /// The `request` of the grant waiting for the approval.
        login: RequestId,
    },
    /// Cancels a browser or QR login in progress. The cancelled login is answered with
    /// [`SessionEvt::LoginCancelled`]; cancelling nothing is a no-op. Also cancels a QR grant
    /// ([`SessionCmd::GrantQrScan`], [`SessionCmd::GrantQrGenerate`]), answered the same way.
    CancelLogin {
        /// The `request` of the `LoginSso`, `LoginOidc`, `LoginQrGenerate`, `LoginQrScan` or QR
        /// grant to cancel.
        login: RequestId,
    },
    /// Logs out of the current session and erases its local data. The answer is [`SessionEvt::LoggedOut`].
    Logout {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Reads our own display name and avatar. Answered by [`SessionEvt::OwnProfile`].
    GetOwnProfile {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Sets our display name, trimmed; a blank name removes it. Answered by [`SessionEvt::OwnProfile`]
    /// (read again after the write).
    SetDisplayName {
        /// Echoed back in the answer.
        request: RequestId,
        /// The new name.
        name: String,
    },
    /// Uploads a new avatar, or removes it with `None`. Answered by [`SessionEvt::OwnProfile`]
    /// (read again after the write).
    SetOwnAvatar {
        /// Echoed back in the answer.
        request: RequestId,
        /// The picture, `None` to remove the avatar.
        image: Option<AvatarImage>,
    },
    /// Lists the account's third-party IDs. Answered by [`SessionEvt::Threepids`].
    GetThreepids {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Asks the server to send a validation link to `email`, first step of adding it.
    /// Answered by [`SessionEvt::EmailValidationSent`].
    AddEmail {
        /// Echoed back in the answer.
        request: RequestId,
        /// The address to add.
        email: String,
    },
    /// Adds the email once its link was clicked; the password answers the server's
    /// user-interactive auth. Answered by [`SessionEvt::AccountDone`].
    ConfirmEmail {
        /// Echoed back in the answer.
        request: RequestId,
        /// What [`SessionEvt::EmailValidationSent`] returned.
        validation: EmailValidation,
        /// The account password.
        password: Password,
    },
    /// Removes a third-party ID from the account. Answered by [`SessionEvt::AccountDone`].
    RemoveThreepid {
        /// Echoed back in the answer.
        request: RequestId,
        /// The ID to remove.
        threepid: Threepid,
    },
    /// Changes the password; the server logs the other devices out. Answered by
    /// [`SessionEvt::AccountDone`]; a wrong current password is `ErrorKind::Auth`.
    ChangePassword {
        /// Echoed back in the answer.
        request: RequestId,
        /// The current password.
        current: Password,
        /// The new password.
        new: Password,
    },
    /// Deactivates the account for good, then erases the local session like
    /// [`SessionCmd::Logout`]. Answered by [`SessionEvt::LoggedOut`] with this request; a wrong
    /// password is `ErrorKind::Auth`.
    DeactivateAccount {
        /// Echoed back in the answer.
        request: RequestId,
        /// The account password.
        password: Password,
        /// Also ask the server to forget the messages we sent.
        erase: bool,
    },
    /// Lists our own devices (sessions). Answered by [`SessionEvt::Devices`].
    GetDevices {
        /// Echoed back in the answer.
        request: RequestId,
    },
    /// Renames one of our devices (trimmed; blank is refused as `ErrorKind::Other`). Answered by
    /// [`SessionEvt::Devices`] (read again after the write).
    RenameDevice {
        /// Echoed back in the answer.
        request: RequestId,
        /// The device to rename.
        device: DeviceId,
        /// Its new name.
        name: String,
    },
    /// Signs out other devices; the password answers the server's user-interactive auth.
    /// Answered by [`SessionEvt::Devices`] (read again); a wrong password is `ErrorKind::Auth`.
    /// Our own device in the list is refused (`ErrorKind::Other`): use [`SessionCmd::Logout`].
    SignOutDevices {
        /// Echoed back in the answer.
        request: RequestId,
        /// The devices to sign out, at least one.
        devices: Vec<DeviceId>,
        /// The account password.
        password: Password,
    },
    /// Starts a password registration, or restarts it (the pending one is dropped). The server's
    /// user-interactive auth stages are answered one by one: the answer is
    /// [`SessionEvt::RegisterStage`] for the next stage, [`SessionEvt::LoggedIn`] when the account
    /// is created, [`SessionEvt::RegisterRefused`] or an error. Needs [`ServerInfo::registration()`]
    /// to be [`Registration::Password`].
    Register {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL from [`ServerInfo::homeserver_url`].
        homeserver_url: String,
        /// The local part of the user ID to create.
        username: String,
        /// The password of the new account.
        password: Password,
    },
    /// Answers the stage the last [`SessionEvt::RegisterStage`] asked for. Same answers as
    /// [`SessionCmd::Register`]. Without a pending registration, or with an answer the pending stage
    /// does not take, it is an error (`ErrorKind::Other`).
    RegisterContinue {
        /// Echoed back in the answer.
        request: RequestId,
        /// What the user did at the stage.
        auth: RegisterAuth,
    },
    /// Drops the pending registration. No answer.
    RegisterCancel,
    /// Asks the server to send a password reset link to `email`. Answered by
    /// [`SessionEvt::PasswordResetEmailSent`], [`SessionEvt::PasswordResetRefused`] (no account
    /// with this email) or an error.
    RequestPasswordReset {
        /// Echoed back in the answer.
        request: RequestId,
        /// The homeserver URL the account lives on.
        homeserver_url: String,
        /// The email address of the account.
        email: String,
    },
    /// Sets the new password, once the link of the last [`SessionCmd::RequestPasswordReset`] was
    /// clicked. Does not log in. Answered by [`SessionEvt::PasswordResetDone`], by
    /// [`SessionEvt::PasswordResetRefused`] (`NotConfirmed` while the link is not clicked,
    /// `WeakPassword`) or an error.
    ResetPassword {
        /// Echoed back in the answer.
        request: RequestId,
        /// The new password.
        new_password: Password,
        /// Also sign the other devices out.
        logout_devices: bool,
    },
    /// Sets our own presence, with an optional status message. Sent to the server at once. Answered
    /// by [`SessionEvt::AccountDone`].
    SetPresence {
        /// Echoed back in the answer.
        request: RequestId,
        /// The state to show to others.
        state: PresenceState,
        /// The status message, `None` for none.
        status_msg: Option<String>,
    },
    /// Reads the presence of one user. Answered by [`SessionEvt::Presence`] with this request.
    GetPresence {
        /// Echoed back in the answer.
        request: RequestId,
        /// The user to read.
        user: UserId,
    },
    /// Watches the presence of these users: the core reads them periodically and emits
    /// [`SessionEvt::Presence`] (without a request) on the first read and on each change. Replaces
    /// the previous watch; an empty list stops it. No answer. Logout stops it too.
    WatchPresence {
        /// The users to watch.
        users: Vec<UserId>,
    },
}

/// Error message of a QR login that the homeserver does not support (no MSC4108 rendezvous, or no
/// device authorization grant). Sent as `ErrorKind::Other` with this exact text, so the UI can say
/// "not supported by this server".
pub const QR_LOGIN_UNSUPPORTED: &str = "QR login is not supported by this server";

/// Error message of a QR code this client cannot read: bad bytes, or a protocol version it does not
/// support. Sent as `ErrorKind::Other` with this exact text.
pub const QR_LOGIN_INVALID_CODE: &str = "invalid QR code";

/// Error message of a QR login whose check code did not match the one shown on the other device.
/// Sent as `ErrorKind::Other` with this exact text.
pub const QR_LOGIN_WRONG_CHECK_CODE: &str = "the check code does not match";

/// Error message of a QR login grant (this device grants a login to a new device) that cannot share
/// this device's cross-signing keys: they, or the secrets backup, are missing here. Sent as
/// `ErrorKind::Other` with this exact text.
pub const QR_GRANT_NEEDS_CROSS_SIGNING: &str =
    "this device has no cross-signing keys to share with the new device";

/// Steps of a QR login (MSC4108), in [`SessionEvt::QrLoginProgress`] order. The last step of a
/// successful login is followed by [`SessionEvt::LoggedIn`], not by a progress event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum QrLoginProgress {
    /// The login has started.
    Starting,
    /// This device shows the QR code: draw `data` as a QR code (`qr_code::Data::new`), the bytes
    /// the other device scans.
    QrReady {
        /// The QR code bytes.
        data: Vec<u8>,
    },
    /// The other device scanned our QR code. The check code is typed in by the user, then sent
    /// with [`SessionCmd::QrLoginCheckCode`].
    QrScanned,
    /// This device scanned the other device's QR code: show `code` to the user, who types it on
    /// the other device to confirm the link.
    ShowCheckCode {
        /// The check code to show.
        code: u8,
    },
    /// Waiting for the approval on the other device (the device authorization grant).
    WaitingForApproval {
        /// The code to enter on the approval page.
        user_code: String,
    },
    /// Fetching the encryption secrets from the other device.
    SyncingSecrets,
}

/// Steps of a QR grant (this device logs a new device in, MSC4108), in
/// [`SessionEvt::QrGrantProgress`] order. The last step is followed by [`SessionEvt::QrGrantDone`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QrGrantProgress {
    /// The grant has started.
    Starting,
    /// This device shows the QR code: draw `data` as a QR code (`qr_code::Data::new`), the bytes
    /// the new device scans.
    QrReady {
        /// The QR code bytes.
        data: Vec<u8>,
    },
    /// The new device scanned our QR code. The check code it shows is typed in by the user, then
    /// sent with [`SessionCmd::GrantQrCheckCode`].
    QrScanned,
    /// This device scanned the new device's QR code: show `code` to the user, who types it on the
    /// new device to confirm the link.
    ShowCheckCode {
        /// The check code to show.
        code: u8,
    },
    /// The check code matched: the user must approve the new login in the browser, at `uri`. Once
    /// that page is open, send [`SessionCmd::GrantQrContinue`].
    WaitingForAuth {
        /// The approval page to open in the browser.
        uri: String,
    },
    /// Sending the encryption secrets to the new device.
    SyncingSecrets,
}

/// Events from the session area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SessionEvt {
    /// Answer to [`SessionCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`SessionCmd::FetchServerInfo`].
    ServerInfo {
        /// The request being answered.
        request: RequestId,
        /// What the homeserver supports.
        info: ServerInfo,
    },
    /// What the homeserver of the logged-in session supports, probed at login and restore.
    /// Sent without a request, right after [`SessionEvt::LoggedIn`] / [`SessionEvt::Restored`]
    /// (the probe runs in the background, so either order is possible); absent while the
    /// probe could not read the server, in which case the UI assumes every feature is
    /// supported and hides nothing.
    Capabilities {
        /// What the homeserver supports.
        capabilities: ServerCapabilities,
    },
    /// A login succeeded; the session is stored and the core now has a client.
    LoggedIn {
        /// The login request being answered.
        request: RequestId,
        /// Who is logged in.
        account: Account,
    },
    /// Answer to [`SessionCmd::RestoreSession`]: the saved session is back and the core has a client.
    Restored {
        /// The restore request being answered.
        request: RequestId,
        /// Who is logged in.
        account: Account,
    },
    /// Answer to [`SessionCmd::RestoreSession`] when the user must log in: nothing saved, or the
    /// saved session was rejected for good (its local data is erased).
    LoginRequired {
        /// The restore request being answered.
        request: RequestId,
    },
    /// The server invalidated the token but kept the device (soft logout): the store is kept.
    /// Answer with [`SessionCmd::ReauthPassword`], or [`SessionCmd::ReauthOidc`] when `oidc` is
    /// set. Sent in answer to a restore (instead of `Restored`) or at any time while running.
    SoftLogout {
        /// The restore request, when this answers one.
        request: Option<RequestId>,
        /// The account to re-authenticate.
        account: Account,
        /// The account signs in through the browser (OIDC): a password cannot re-authenticate it.
        oidc: bool,
    },
    /// A browser login is waiting for the user to finish in the browser: show a waiting
    /// screen with a Cancel button ([`SessionCmd::CancelLogin`]).
    LoginWaitingForBrowser {
        /// The login request.
        request: RequestId,
    },
    /// The system browser could not be opened: show the URL so the user can copy it.
    LoginBrowserOpenFailed {
        /// The login request.
        request: RequestId,
        /// The URL to open by hand.
        url: String,
    },
    /// A browser login was cancelled by [`SessionCmd::CancelLogin`] (the login's answer).
    LoginCancelled {
        /// The login request.
        request: RequestId,
    },
    /// A step of the QR login [`SessionCmd::LoginQrGenerate`] or [`SessionCmd::LoginQrScan`].
    QrLoginProgress {
        /// The login request.
        request: RequestId,
        /// The step reached.
        progress: QrLoginProgress,
    },
    /// A step of the QR grant [`SessionCmd::GrantQrScan`] or [`SessionCmd::GrantQrGenerate`].
    QrGrantProgress {
        /// The grant request.
        request: RequestId,
        /// The step reached.
        progress: QrGrantProgress,
    },
    /// The new device was granted its login: it now has its own device on the account. Answer to
    /// [`SessionCmd::GrantQrScan`] and [`SessionCmd::GrantQrGenerate`]. This device stays logged in.
    QrGrantDone {
        /// The grant request being answered.
        request: RequestId,
    },
    /// The session ended and its local data (keyring entries, store) is gone. Without a request,
    /// the server rejected the session for good (hard logout), or a restore found that a saved
    /// account is gone (after its `LoginRequired`): the UI says why and offers the sign-in.
    LoggedOut {
        /// The logout request, if the user asked for it.
        request: Option<RequestId>,
    },
    /// Our own profile: answer to [`SessionCmd::GetOwnProfile`], [`SessionCmd::SetDisplayName`]
    /// and [`SessionCmd::SetOwnAvatar`].
    OwnProfile {
        /// The request being answered.
        request: RequestId,
        /// Display name, `None` when unset.
        display_name: Option<String>,
        /// Avatar, `None` when unset.
        avatar: Option<MxcUri>,
    },
    /// Answer to [`SessionCmd::GetThreepids`].
    Threepids {
        /// The request being answered.
        request: RequestId,
        /// The account's third-party IDs, in the server's order.
        threepids: Vec<Threepid>,
    },
    /// Answer to [`SessionCmd::AddEmail`]: the link is sent.
    EmailValidationSent {
        /// The request being answered.
        request: RequestId,
        /// Pass it back in [`SessionCmd::ConfirmEmail`].
        validation: EmailValidation,
    },
    /// An account change succeeded (no other data to return).
    AccountDone {
        /// The request being answered.
        request: RequestId,
    },
    /// Answer to [`SessionCmd::GetDevices`], [`SessionCmd::RenameDevice`] and
    /// [`SessionCmd::SignOutDevices`].
    Devices {
        /// The request being answered.
        request: RequestId,
        /// Our devices.
        devices: OwnDevices,
    },
    /// The homeserver asks for a stage of the registration in progress: show its screen, then send
    /// the matching [`SessionCmd::RegisterContinue`].
    RegisterStage {
        /// The request being answered.
        request: RequestId,
        /// The stage to show.
        stage: RegisterStage,
    },
    /// The registration was refused. A refused stage keeps the pending registration (retry it, or
    /// [`SessionCmd::RegisterCancel`]); a refused start leaves none. `UserInUse`, `InvalidUsername`,
    /// `Exclusive` and `WeakPassword` end the registration too: the UI must send a new
    /// [`SessionCmd::Register`] (with another username or password) to try again.
    RegisterRefused {
        /// The request being answered.
        request: RequestId,
        /// Why.
        reason: RegisterRefusal,
    },
    /// Answer to [`SessionCmd::RequestPasswordReset`]: the reset link is sent.
    PasswordResetEmailSent {
        /// The request being answered.
        request: RequestId,
    },
    /// The password reset was refused: see the reason in [`SessionCmd::ResetPassword`].
    PasswordResetRefused {
        /// The request being answered.
        request: RequestId,
        /// Why.
        reason: RegisterRefusal,
    },
    /// Answer to [`SessionCmd::ResetPassword`]: the password is changed. Nothing is logged in.
    PasswordResetDone {
        /// The request being answered.
        request: RequestId,
    },
    /// The presence of a user: answer to [`SessionCmd::GetPresence`] (with its request), or a
    /// change seen by [`SessionCmd::WatchPresence`] (without one).
    Presence {
        /// The request being answered, `None` for a watch update.
        request: Option<RequestId>,
        /// The user the presence belongs to.
        user: UserId,
        /// Its presence.
        presence: Presence,
    },
}

/// Our own devices, for the Sessions settings tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnDevices {
    /// The device this session runs as.
    pub current: DeviceId,
    /// Every device of the account, the current one included, most recently seen first.
    pub devices: Vec<OwnDevice>,
    /// OIDC accounts: the provider's sessions page. Sign-out and rename happen there, not
    /// through [`SessionCmd::SignOutDevices`]. `None` for password accounts.
    pub manage_url: Option<String>,
}

/// One of our devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnDevice {
    /// Device ID.
    pub id: DeviceId,
    /// Display name, `None` when unset.
    pub name: Option<String>,
    /// Last IP address the server saw it on.
    pub last_seen_ip: Option<String>,
    /// When the server last saw it, in ms since the Unix epoch.
    pub last_seen_ms: Option<u64>,
    /// Whether our cross-signing identity verified it (`Unknown` when the keys are not known yet).
    pub verification: DeviceVerification,
}

/// A picture to upload as an avatar.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarImage {
    /// MIME type of `data`, e.g. `image/png`.
    pub mime: String,
    /// Image bytes.
    pub data: Vec<u8>,
}

impl std::fmt::Debug for AvatarImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AvatarImage({}, {} bytes)", self.mime, self.data.len())
    }
}

/// A third-party ID bound to the account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Threepid {
    /// Email or phone number.
    pub medium: ThreepidMedium,
    /// The address (lower-case email, or international phone number without `+`).
    pub address: String,
}

/// The kind of a third-party ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThreepidMedium {
    /// An email address.
    Email,
    /// A phone number.
    Msisdn,
}

/// A pending email validation, from [`SessionEvt::EmailValidationSent`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailValidation {
    /// The address being added.
    pub email: String,
    /// Secret generated for this validation.
    pub client_secret: String,
    /// Session ID the server gave for it.
    pub sid: String,
}

impl std::fmt::Debug for EmailValidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EmailValidation({}, <redacted>)", self.email)
    }
}

/// A logged-in account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The account's Matrix user ID.
    pub user_id: UserId,
    /// The device this session runs as.
    pub device_id: DeviceId,
    /// The homeserver URL the session talks to.
    pub homeserver_url: String,
}

/// What a homeserver supports, read before logging in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// The homeserver URL the server name resolved to.
    pub homeserver_url: String,
    /// Spec versions the server supports, such as `v1.11`, sorted ascending.
    pub versions: Vec<String>,
    /// Login flows the server offers.
    pub login_flows: Vec<LoginFlow>,
    /// Issuer URL of the OIDC provider (MAS) when the server delegates auth to one.
    pub oidc_issuer: Option<String>,
    /// The features this client probes on the server. Read before login,
    /// [`ServerCapabilities::livekit_focus`] is not probed then and stays `true` (unknown).
    pub capabilities: ServerCapabilities,
}

/// What the homeserver supports, feature by feature. The UI hides the entries a server
/// cannot serve instead of showing dead buttons; a feature nobody could read counts as
/// supported, so nothing is hidden on a transient failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCapabilities {
    /// Simplified sliding sync is offered (`org.matrix.simplified_msc3575`).
    pub sliding_sync: bool,
    /// Thread subscriptions are offered (MSC4306, `org.matrix.msc4306`).
    pub thread_subscriptions: bool,
    /// The server holds delayed events (MSC4140, `org.matrix.msc4140`).
    pub delayed_events: bool,
    /// Authenticated media (MSC3916) is served: the server supports spec v1.11 or newer.
    pub authenticated_media: bool,
    /// The server advertises a LiveKit focus for MatrixRTC group calls (the `m.rtc_foci`
    /// well-known or the MSC4143 transports endpoint). Legacy 1:1 calls need no focus.
    pub livekit_focus: bool,
    /// QR login / device linking works (MSC4108): the authorization server offers the
    /// device authorization grant.
    pub qr_login: bool,
    /// The server delegates auth to an OIDC provider (MAS).
    pub oidc: bool,
}

impl Default for ServerCapabilities {
    /// The unknown server: everything assumed supported, so the UI hides nothing.
    fn default() -> Self {
        Self {
            sliding_sync: true,
            thread_subscriptions: true,
            delayed_events: true,
            authenticated_media: true,
            livekit_focus: true,
            qr_login: true,
            oidc: true,
        }
    }
}

impl ServerInfo {
    /// How people sign up. A server that delegates auth to an OIDC provider (MAS) signs up in the
    /// provider's page. Otherwise a server offering the password flow takes a password. Other
    /// servers have sign-up closed or not offered. Whether a password server accepts sign-ups at
    /// all is only known from the first registration call.
    pub fn registration(&self) -> Registration {
        if self.oidc_issuer.is_some() {
            Registration::Oidc
        } else if self.login_flows.contains(&LoginFlow::Password) {
            Registration::Password
        } else {
            Registration::Disabled
        }
    }
}

/// How people can create an account on a homeserver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Registration {
    /// The server takes a username and a password (the user-interactive auth stages apply).
    Password,
    /// Sign-up happens in the OIDC provider's browser page.
    Oidc,
    /// Sign-up is closed, or not offered by this server.
    Disabled,
}

/// One login flow offered by a homeserver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoginFlow {
    /// `m.login.password`: username and password.
    Password,
    /// `m.login.sso`: browser login, with the identity providers the server lists (may be empty).
    Sso {
        /// Identity providers to offer as buttons.
        providers: Vec<SsoProvider>,
    },
    /// `m.login.token`: login with a token obtained elsewhere.
    Token,
    /// Any other flow type, named as the server sent it.
    Other(String),
}

/// An identity provider offered by an SSO login flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SsoProvider {
    /// Provider ID, sent back to the server to pick it.
    pub id: String,
    /// Display name, for the button label.
    pub name: String,
}

/// What the user did at a registration stage, sent with [`SessionCmd::RegisterContinue`].
/// `Debug` hides the email address and the token, like [`Password`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegisterAuth {
    /// Accepts the terms of service shown at [`RegisterStage::Terms`].
    AcceptTerms,
    /// The email address to verify, at [`RegisterStage::Email`] (or to send again at
    /// [`RegisterStage::EmailSent`]).
    Email {
        /// The address the server sends the verification link to.
        email: String,
    },
    /// The verification link was clicked, at [`RegisterStage::EmailSent`].
    EmailConfirmed,
    /// The registration token, at [`RegisterStage::Token`].
    Token {
        /// The token the server gave the user.
        token: String,
    },
    /// The captcha was solved in the browser, at [`RegisterStage::Captcha`].
    CaptchaDone,
}

impl std::fmt::Debug for RegisterAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AcceptTerms => f.write_str("AcceptTerms"),
            Self::Email { .. } => f.write_str("Email { email: <redacted> }"),
            Self::EmailConfirmed => f.write_str("EmailConfirmed"),
            Self::Token { .. } => f.write_str("Token { token: <redacted> }"),
            Self::CaptchaDone => f.write_str("CaptchaDone"),
        }
    }
}

/// A registration stage the homeserver asks the user to complete, in [`SessionEvt::RegisterStage`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegisterStage {
    /// Terms of service to accept: answer [`RegisterAuth::AcceptTerms`].
    Terms {
        /// The policies to show, one link each.
        policies: Vec<TermsPolicy>,
    },
    /// An email address to verify: answer [`RegisterAuth::Email`].
    Email,
    /// The verification link is sent to `email`: answer [`RegisterAuth::EmailConfirmed`] once it
    /// was clicked (or [`RegisterAuth::Email`] to send it again).
    EmailSent {
        /// The address the link was sent to.
        email: String,
    },
    /// A registration token: answer [`RegisterAuth::Token`].
    Token,
    /// A captcha: open `fallback_url` in the browser, then answer [`RegisterAuth::CaptchaDone`].
    Captcha {
        /// The page that solves the captcha for this registration.
        fallback_url: String,
    },
    /// The server asks for stages this client cannot complete: the registration is over.
    Unsupported,
}

/// One policy of the terms of service at registration, in its English version when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermsPolicy {
    /// The name of the document, for the link label.
    pub name: String,
    /// The link to the document.
    pub url: String,
}

/// Why a registration or a password reset was refused, in [`SessionEvt::RegisterRefused`] and
/// [`SessionEvt::PasswordResetRefused`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegisterRefusal {
    /// The username is taken.
    UserInUse,
    /// The username is not allowed by the server.
    InvalidUsername,
    /// The password is too weak for the server.
    WeakPassword,
    /// The username is reserved for an application service.
    Exclusive,
    /// Sign-up is closed on this server.
    Disabled,
    /// The email address is already used by another account.
    EmailInUse,
    /// No account has this email address (password reset).
    EmailNotFound,
    /// The link was not clicked yet (email stage, or password reset).
    NotConfirmed,
    /// Any other refusal, such as a wrong registration token.
    Other,
}

/// A user's connectivity, as the homeserver reports it. An unknown state reads as `Offline`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresenceState {
    /// Connected and available.
    Online,
    /// Connected but not available for chat (away).
    Unavailable,
    /// Not connected.
    Offline,
}

/// The presence of a user, from [`SessionEvt::Presence`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Connectivity of the user.
    pub state: PresenceState,
    /// The user's status message, `None` when unset.
    pub status_msg: Option<String>,
    /// Milliseconds since the user last did something, `None` when the server does not say.
    pub last_active_ago_ms: Option<u64>,
    /// Whether the user is active right now, `None` when the server does not say.
    pub currently_active: Option<bool>,
}
