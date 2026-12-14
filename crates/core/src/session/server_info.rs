//! Server info: the spec versions and login flows of a homeserver, read before logging in.
//! Uses a throwaway client with no store and no login.

use std::collections::BTreeSet;

use matrix_sdk::Client;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::MatrixVersion;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;

use matrix_sdk::ruma::api::SupportedVersions;

use crate::api::session::{LoginFlow, ServerInfo, SsoProvider};
use crate::api::{Area, Event, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::capabilities;
use super::store::with_proxy;

/// Version reported for `MatrixVersion::V1_0`, which the SDK does not name.
const V1_0: &str = "v1.0";

/// Reads the server info of `server` (a server name or a homeserver URL), through `proxy` (see
/// [`super::store::client_builder`]).
pub(super) async fn fetch(server: &str, proxy: Option<&str>) -> Result<ServerInfo, SessionError> {
    let client = with_proxy(Client::builder(), proxy)
        .server_name_or_homeserver_url(server)
        .request_config(RequestConfig::new().disable_retry())
        .build()
        .await?;
    let supported = client.supported_versions().await?;
    let versions = versions_to_vm(&supported.versions);
    let login = client.matrix_auth().get_login_types().await?;
    let (oidc_issuer, device_authorization_grant) = oauth_probe(&client).await;
    Ok(to_vm(
        client.homeserver().to_string(),
        &supported,
        versions,
        &login.flows,
        oidc_issuer,
        device_authorization_grant,
    ))
}

/// Names the SDK versions, ascending and without duplicates.
/// The set is ordered by `MatrixVersion`'s `Ord` (release order), not by the names, so
/// `v1.9` comes before `v1.10`. Several legacy `r0.*` versions share `V1_0`, and the set
/// keeps it once.
fn versions_to_vm(versions: &BTreeSet<MatrixVersion>) -> Vec<String> {
    versions
        .iter()
        .map(|version| version.as_str().unwrap_or(V1_0).to_owned())
        .collect()
}

/// Reads the issuer of the OIDC provider (MAS) the server delegates auth to, and whether
/// the provider offers the device authorization grant QR login needs (MSC4108).
/// Any failure, including a server without OAuth support, means neither: detection
/// never fails the fetch.
async fn oauth_probe(client: &Client) -> (Option<String>, bool) {
    match client.oauth().server_metadata().await {
        Ok(metadata) => (
            Some(metadata.issuer.to_string()),
            metadata.device_authorization_endpoint.is_some(),
        ),
        Err(err) => {
            tracing::debug!(error = %err, "no OIDC issuer advertised");
            (None, false)
        }
    }
}

/// Builds the view-model of a server info. The capabilities are read off the same probe;
/// the LiveKit focus is not probed before login (`None`: unknown, counts as supported).
fn to_vm(
    homeserver_url: String,
    supported: &SupportedVersions,
    versions: Vec<String>,
    flows: &[LoginType],
    oidc_issuer: Option<String>,
    device_authorization_grant: bool,
) -> ServerInfo {
    ServerInfo {
        capabilities: capabilities::from_parts(
            &supported.versions,
            &supported.features,
            oidc_issuer.is_some(),
            device_authorization_grant,
            None,
        ),
        homeserver_url,
        versions,
        login_flows: flows.iter().map(flow_to_vm).collect(),
        oidc_issuer,
    }
}

/// Maps one SDK login flow. Unknown types keep their name in [`LoginFlow::Other`].
fn flow_to_vm(flow: &LoginType) -> LoginFlow {
    match flow {
        LoginType::Password(_) => LoginFlow::Password,
        LoginType::Sso(sso) => LoginFlow::Sso {
            providers: sso
                .identity_providers
                .iter()
                .map(|idp| SsoProvider {
                    id: idp.id.clone(),
                    name: idp.name.clone(),
                })
                .collect(),
        },
        LoginType::Token(_) => LoginFlow::Token,
        other => LoginFlow::Other(other.login_type().to_owned()),
    }
}

/// Handles `SessionCmd::FetchServerInfo`: answers with the server info or an error.
pub(super) async fn handle(request: RequestId, server: String, ctx: &CoreCtx) {
    match fetch(&server, ctx.config().proxy.as_deref()).await {
        Ok(info) => ctx.emit(Event::Session(SessionEvt::ServerInfo { request, info })),
        Err(err) => {
            tracing::warn!(error = %err, "server info failed");
            ctx.error(Area::Session, Some(request), err.kind());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::api::FeatureFlag;
    use matrix_sdk::ruma::api::client::session::get_login_types::v3::{
        IdentityProvider, PasswordLoginType, SsoLoginType, TokenLoginType,
    };
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::Core;
    use crate::api::session::Registration;
    use crate::api::{Command, ErrorKind, SessionCmd};
    use crate::test_util::{self, await_event};

    /// A port nothing listens on, so connecting fails at once.
    const UNREACHABLE: &str = "http://127.0.0.1:9";

    /// Mounts `GET /_matrix/client/v3/login` with the four flow kinds the tests expect.
    async fn mock_login_flows(server: &MatrixMockServer) {
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/login"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "flows": [
                    {"type": "m.login.password"},
                    {
                        "type": "m.login.sso",
                        "identity_providers": [{"id": "oidc-github", "name": "GitHub"}]
                    },
                    {"type": "m.login.token"},
                    {"type": "org.example.custom"}
                ]
            })))
            .mount(server.server())
            .await;
    }

    #[tokio::test]
    async fn fetch_lists_versions_and_login_flows() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        mock_login_flows(&server).await;
        let uri = server.server().uri();

        let info = fetch(&uri, None).await.unwrap();

        assert_eq!(info.homeserver_url.trim_end_matches('/'), uri);
        // The SDK maps the `r0.*` entries of the mock to `v1.0`.
        let versions: Vec<String> = (0..=11).map(|minor| format!("v1.{minor}")).collect();
        assert_eq!(info.versions, versions);
        assert_eq!(
            info.login_flows,
            vec![
                LoginFlow::Password,
                LoginFlow::Sso {
                    providers: vec![SsoProvider {
                        id: "oidc-github".to_owned(),
                        name: "GitHub".to_owned(),
                    }],
                },
                LoginFlow::Token,
                LoginFlow::Other("org.example.custom".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn fetch_fails_with_network_on_unreachable_server() {
        let err = fetch(UNREACHABLE, None).await.unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Network);
    }

    #[test]
    fn versions_to_vm_sorted_ascending_for_double_digit_minor() {
        let versions = BTreeSet::from([
            MatrixVersion::V1_11,
            MatrixVersion::V1_2,
            MatrixVersion::V1_10,
            MatrixVersion::V1_0,
            MatrixVersion::V1_9,
        ]);

        assert_eq!(
            versions_to_vm(&versions),
            vec!["v1.0", "v1.2", "v1.9", "v1.10", "v1.11"]
        );
    }

    #[test]
    fn versions_to_vm_legacy_r0_versions_collapse_to_v1_0() {
        let versions = BTreeSet::from([
            MatrixVersion::try_from("r0.6.1").unwrap(),
            MatrixVersion::try_from("r0.5.0").unwrap(),
            MatrixVersion::try_from("r0.2.0").unwrap(),
            MatrixVersion::V1_1,
        ]);

        assert_eq!(versions_to_vm(&versions), vec!["v1.0", "v1.1"]);
    }

    #[test]
    fn flow_to_vm_maps_unknown_types_to_other() {
        let custom = LoginType::new("org.example.custom", serde_json::Map::new()).unwrap();

        assert_eq!(
            flow_to_vm(&custom),
            LoginFlow::Other("org.example.custom".to_owned())
        );
        assert_eq!(
            flow_to_vm(&LoginType::Password(PasswordLoginType::new())),
            LoginFlow::Password
        );
        assert_eq!(
            flow_to_vm(&LoginType::Token(TokenLoginType::new())),
            LoginFlow::Token
        );
    }

    /// No versions and no features, for the `registration()` tests below.
    fn no_supported() -> SupportedVersions {
        SupportedVersions {
            versions: BTreeSet::new(),
            features: BTreeSet::new(),
        }
    }

    #[test]
    fn registration_is_oidc_when_the_server_delegates_auth() {
        let flows = [LoginType::Password(PasswordLoginType::new())];

        let info = to_vm(
            String::new(),
            &no_supported(),
            vec![],
            &flows,
            Some("https://auth".to_owned()),
            false,
        );
        assert_eq!(info.registration(), Registration::Oidc);
        assert!(info.capabilities.oidc);
        assert!(!info.capabilities.qr_login);
    }

    #[test]
    fn registration_is_password_when_a_password_flow_is_offered() {
        let flows = [
            LoginType::Token(TokenLoginType::new()),
            LoginType::Password(PasswordLoginType::new()),
        ];

        let info = to_vm(String::new(), &no_supported(), vec![], &flows, None, false);
        assert_eq!(info.registration(), Registration::Password);
    }

    #[test]
    fn registration_is_disabled_without_password_or_delegation() {
        let flows = [LoginType::Token(TokenLoginType::new())];

        let info = to_vm(String::new(), &no_supported(), vec![], &flows, None, false);
        assert_eq!(info.registration(), Registration::Disabled);
        let info = to_vm(String::new(), &no_supported(), vec![], &[], None, false);
        assert_eq!(info.registration(), Registration::Disabled);
    }

    #[test]
    fn capabilities_come_from_the_versions_probe() {
        let supported = SupportedVersions {
            versions: BTreeSet::from([MatrixVersion::V1_11]),
            features: BTreeSet::from([
                FeatureFlag::from("org.matrix.simplified_msc3575"),
                FeatureFlag::from("org.matrix.msc4140"),
            ]),
        };

        let info = to_vm(String::new(), &supported, vec![], &[], None, true);

        assert!(info.capabilities.sliding_sync);
        assert!(info.capabilities.delayed_events);
        assert!(!info.capabilities.thread_subscriptions);
        assert!(info.capabilities.authenticated_media);
        assert!(info.capabilities.livekit_focus);
        assert!(info.capabilities.qr_login);
        assert!(!info.capabilities.oidc);
    }

    #[test]
    fn flow_to_vm_keeps_sso_providers() {
        let mut sso = SsoLoginType::new();
        sso.identity_providers = vec![IdentityProvider::new(
            "google".to_owned(),
            "Google".to_owned(),
        )];

        assert_eq!(
            flow_to_vm(&LoginType::Sso(sso)),
            LoginFlow::Sso {
                providers: vec![SsoProvider {
                    id: "google".to_owned(),
                    name: "Google".to_owned(),
                }],
            }
        );
    }

    #[tokio::test]
    async fn fetch_server_info_command_emits_server_info() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        mock_login_flows(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Session(SessionCmd::FetchServerInfo {
                request,
                server: server.server().uri(),
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Session(SessionEvt::ServerInfo { request: got, .. }) if *got == request)
        })
        .await;

        let Some(Event::Session(SessionEvt::ServerInfo { info, .. })) = got else {
            panic!("no ServerInfo event: {got:?}");
        };
        assert_eq!(info.login_flows.len(), 4);
    }

    #[tokio::test]
    async fn fetch_server_info_command_emits_error_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Core::start(test_util::test_config(dir.path()));
        let mut rx = handle.subscribe();
        let request = RequestId::next();

        handle
            .send(Command::Session(SessionCmd::FetchServerInfo {
                request,
                server: UNREACHABLE.to_owned(),
            }))
            .unwrap();
        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Error { area: Area::Session, request: Some(got), .. } if *got == request)
        })
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Network,
            })
        );
    }

    #[tokio::test]
    async fn fetch_reports_feature_capabilities() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_versions(vec!["v1.5"])
            .with_simplified_sliding_sync()
            .ok()
            .mount()
            .await;
        mock_login_flows(&server).await;

        let info = fetch(&server.uri(), None).await.unwrap();

        assert!(info.capabilities.sliding_sync);
        assert!(!info.capabilities.delayed_events);
        assert!(!info.capabilities.authenticated_media);
        assert!(!info.capabilities.qr_login);
        assert!(!info.capabilities.oidc);
    }

    #[tokio::test]
    async fn fetch_reports_oidc_issuer_when_server_has_metadata() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        mock_login_flows(&server).await;
        // The SDK checks the metadata URLs are https; the mock serves https URLs.
        server
            .oauth()
            .mock_server_metadata()
            .ok_https()
            .mount()
            .await;
        let issuer = format!("{}/", server.uri().replace("http://", "https://"));

        let info = fetch(&server.uri(), None).await.unwrap();

        assert_eq!(info.oidc_issuer, Some(issuer));
    }

    #[tokio::test]
    async fn fetch_has_no_oidc_issuer_when_server_lacks_it() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        mock_login_flows(&server).await;
        // No auth_metadata mock: the server answers 404, which the SDK reports as not supported.

        let info = fetch(&server.uri(), None).await.unwrap();

        assert_eq!(info.oidc_issuer, None);
        assert_eq!(info.login_flows.len(), 4);
    }

    #[tokio::test]
    async fn fetch_follows_well_known_delegation() {
        let delegated = MatrixMockServer::new().await;
        delegated.mock_versions().ok().mount().await;
        mock_login_flows(&delegated).await;
        let front = MatrixMockServer::new().await;
        front
            .mock_well_known()
            .ok_with_homeserver_url(&delegated.uri())
            .mount()
            .await;
        // The SDK treats the input as a server name first and looks up its well-known
        // over http, because of the `http://` prefix.
        let server_name = front.uri();

        let info = fetch(&server_name, None).await.unwrap();

        assert_eq!(info.homeserver_url.trim_end_matches('/'), delegated.uri());
    }
}
