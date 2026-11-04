//! Session contract: login, logout, session restore, server info (W1). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::{DeviceId, RequestId, UserId};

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
    /// Logs out of the current session and erases its local data. The answer is [`SessionEvt::LoggedOut`].
    Logout {
        /// Echoed back in the answer.
        request: RequestId,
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
    /// The session ended and its local data (keyring entries, store) is gone.
    LoggedOut {
        /// The logout request, if the user asked for it.
        request: Option<RequestId>,
    },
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
