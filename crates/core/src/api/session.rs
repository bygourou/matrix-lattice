//! Session contract: login, logout, session restore, server info (W1). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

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
