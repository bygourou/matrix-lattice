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
    },
    /// Cancels a browser login in progress. The cancelled login is answered with
    /// [`SessionEvt::LoginCancelled`]; cancelling nothing is a no-op.
    CancelLogin {
        /// The `request` of the `LoginSso` or `LoginOidc` to cancel.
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
    /// Answer with [`SessionCmd::ReauthPassword`]. Sent in answer to a restore (instead of
    /// `Restored`) or at any time while running.
    SoftLogout {
        /// The restore request, when this answers one.
        request: Option<RequestId>,
        /// The account to re-authenticate.
        account: Account,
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
    /// The session ended and its local data (keyring entries, store) is gone.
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
