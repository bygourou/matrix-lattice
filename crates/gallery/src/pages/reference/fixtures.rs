//! Fixtures of the server-info page: plain `lattice_core::api` data, no network.

use lattice_core::api::ErrorKind;
use lattice_core::api::session::{LoginFlow, ServerCapabilities, ServerInfo, SsoProvider};

/// A small homeserver: three spec versions, password and SSO with two providers.
pub fn loaded() -> ServerInfo {
    ServerInfo {
        oidc_issuer: None,
        homeserver_url: "https://matrix.example.org".to_owned(),
        versions: ["v1.9", "v1.10", "v1.11"]
            .map(str::to_owned)
            .into_iter()
            .collect(),
        login_flows: vec![
            LoginFlow::Password,
            LoginFlow::Sso {
                providers: vec![provider("github", "GitHub"), provider("google", "Google")],
            },
        ],
        capabilities: ServerCapabilities::default(),
    }
}

/// A large homeserver: 20 spec versions, SSO with 5 providers, and a flow with a very long
/// name.
pub fn loaded_long() -> ServerInfo {
    ServerInfo {
        oidc_issuer: None,
        homeserver_url: "https://matrix.long-example-organisation.example.net:8448".to_owned(),
        versions: (1..=20).map(|minor| format!("v1.{minor}")).collect(),
        login_flows: vec![
            LoginFlow::Password,
            LoginFlow::Sso {
                providers: (1..=5)
                    .map(|number| {
                        provider(
                            &format!("provider-{number}"),
                            &format!("Identity provider number {number} with a long name"),
                        )
                    })
                    .collect(),
            },
            LoginFlow::Other(
                "com.example.experimental.login.flow.with.a.very.long.name.that.keeps.going.on"
                    .to_owned(),
            ),
        ],
        capabilities: ServerCapabilities::default(),
    }
}

/// A homeserver that lists no spec version and no login flow.
pub fn loaded_empty() -> ServerInfo {
    ServerInfo {
        oidc_issuer: None,
        homeserver_url: "https://matrix.example.org".to_owned(),
        versions: Vec::new(),
        login_flows: Vec::new(),
        capabilities: ServerCapabilities::default(),
    }
}

/// A homeserver whose only login flow is SSO, with no identity provider listed.
pub fn sso_no_providers() -> ServerInfo {
    ServerInfo {
        oidc_issuer: None,
        homeserver_url: "https://matrix.example.org".to_owned(),
        versions: vec!["v1.11".to_owned()],
        login_flows: vec![LoginFlow::Sso {
            providers: Vec::new(),
        }],
        capabilities: ServerCapabilities::default(),
    }
}

/// The error of a check that could not reach the server.
pub fn network_error() -> ErrorKind {
    ErrorKind::Network
}

/// An error that is not a network failure.
pub fn other_error() -> ErrorKind {
    ErrorKind::Other("unexpected response from the server".to_owned())
}

fn provider(id: &str, name: &str) -> SsoProvider {
    SsoProvider {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}
