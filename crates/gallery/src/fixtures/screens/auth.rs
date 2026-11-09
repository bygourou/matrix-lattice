//! Fixtures for the auth page (W6): plain `lattice_core::api` data, no network.

use lattice_core::api::session::{Account, LoginFlow, ServerInfo, SsoProvider, TermsPolicy};
use lattice_core::api::{DeviceId, ErrorKind, UserId};

/// The homeserver of the default fixtures.
pub const HOMESERVER: &str = "https://matrix.org";

/// What the homeserver offers, in the named fixture: `login` has password and SSO with two
/// providers, `login_long` a long URL and five providers, `login_oidc` an OIDC issuer only,
/// `login_empty` no flow at all, `login_sso` SSO without providers. Every other fixture
/// gets the `login` server.
pub fn info(fixture: &str) -> ServerInfo {
    let (homeserver_url, oidc_issuer, login_flows) = match fixture {
        "login_long" => (
            "https://matrix.long-example-organisation.example.net:8448".to_owned(),
            None,
            vec![
                LoginFlow::Password,
                LoginFlow::Sso {
                    providers: (1..=5)
                        .map(|n| {
                            provider(
                                &format!("idp{n}"),
                                &format!("Identity provider number {n} with a long name"),
                            )
                        })
                        .collect(),
                },
            ],
        ),
        "login_oidc" => (
            HOMESERVER.to_owned(),
            Some("https://account.matrix.org".to_owned()),
            vec![LoginFlow::Password],
        ),
        "login_empty" => (HOMESERVER.to_owned(), None, Vec::new()),
        "login_sso" => (
            HOMESERVER.to_owned(),
            None,
            vec![LoginFlow::Sso {
                providers: Vec::new(),
            }],
        ),
        _ => (
            HOMESERVER.to_owned(),
            None,
            vec![
                LoginFlow::Password,
                LoginFlow::Sso {
                    providers: vec![provider("github", "GitHub"), provider("google", "Google")],
                },
            ],
        ),
    };
    ServerInfo {
        homeserver_url,
        versions: vec!["v1.10".to_owned(), "v1.11".to_owned()],
        login_flows,
        oidc_issuer,
    }
}

/// The account of the soft-logout fixtures.
pub fn account() -> Account {
    Account {
        user_id: UserId::from("@alice:matrix.org"),
        device_id: DeviceId::from("LATTICE01"),
        homeserver_url: HOMESERVER.to_owned(),
    }
}

/// The policies the `register_terms` fixture asks the user to accept.
pub fn terms() -> Vec<TermsPolicy> {
    vec![
        TermsPolicy {
            name: "Privacy policy".to_owned(),
            url: "https://matrix.org/privacy".to_owned(),
        },
        TermsPolicy {
            name: "Terms of service".to_owned(),
            url: "https://matrix.org/terms".to_owned(),
        },
    ]
}

/// The failure of a wrong username or password.
pub fn wrong_credentials() -> ErrorKind {
    ErrorKind::Auth
}

/// The failure of a server that cannot be reached.
pub fn unreachable() -> ErrorKind {
    ErrorKind::Network
}

fn provider(id: &str, name: &str) -> SsoProvider {
    SsoProvider {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}
