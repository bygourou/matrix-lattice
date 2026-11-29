//! The LiveKit focus of a call: the service the homeserver advertises, and the JWT that joins a
//! room on it.

use std::future::Future;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::rtc::RtcTransport;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::CallsError;
use crate::api::settings::{ProxyError, check_proxy_url};

/// The slot of a room call, as the LiveKit JWT service expects it.
const SLOT_ID: &str = "m.call#ROOM";
/// Ceiling of one request to the JWT service.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Ceiling of the transport discovery (the homeserver's well-known and RTC transports).
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(8);
/// Ceiling of the OpenID token request.
const OPENID_TIMEOUT: Duration = Duration::from_secs(8);
/// How long the join may spend before it writes its membership: the locks of the room, the
/// transport discovery and the grant. The LiveKit connect that follows has its own ceiling.
pub(crate) const PRE_JOIN_BUDGET: Duration = Duration::from_secs(15);

/// Runs `step` until `deadline`: a step that is not done by then fails with
/// [`CallsError::Timeout`] naming `stage`. Only for steps that change nothing, so dropping one
/// leaves nothing to undo.
pub(crate) async fn before<T>(
    deadline: tokio::time::Instant,
    stage: &'static str,
    step: impl Future<Output = T>,
) -> Result<T, CallsError> {
    tokio::time::timeout_at(deadline, step)
        .await
        .map_err(|_| CallsError::Timeout(stage))
}

/// The identity a grant is asked for: a member of a room, seen from one device.
#[derive(Clone, Copy, Debug)]
pub struct GrantRequest<'a> {
    /// The room of the call.
    pub room_id: &'a str,
    /// The user joining.
    pub user_id: &'a str,
    /// The device joining.
    pub device_id: &'a str,
    /// The member ID of the membership, which the JWT service turns into the LiveKit identity.
    pub member_id: &'a str,
}

/// An OpenID token of the account, handed to the JWT service. Debug hides the access token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OpenIdToken {
    /// The token the homeserver checks.
    pub access_token: String,
    /// The token type, `Bearer`.
    pub token_type: String,
    /// The homeserver the token is valid for.
    pub matrix_server_name: String,
    /// Seconds until the token expires.
    pub expires_in: u64,
}

impl std::fmt::Debug for OpenIdToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenIdToken")
            .field("access_token", &"<redacted>")
            .field("token_type", &self.token_type)
            .field("matrix_server_name", &self.matrix_server_name)
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// The LiveKit grant of a call: the SFU URL and the JWT to join it with. Debug hides the JWT.
#[derive(Clone, PartialEq, Eq)]
pub struct LiveKitGrant {
    /// The WebSocket URL of the LiveKit SFU.
    pub url: String,
    /// The signed token that joins the room.
    pub jwt: String,
}

impl std::fmt::Debug for LiveKitGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveKitGrant")
            .field("url", &self.url)
            .field("jwt", &"<redacted>")
            .finish()
    }
}

/// The LiveKit service URL the homeserver advertises in its RTC transports.
pub async fn service_url(client: &Client) -> Result<String, CallsError> {
    let discovery = tokio::time::Instant::now() + DISCOVERY_TIMEOUT;
    let transports = before(
        discovery,
        "transport discovery",
        client.discover_rtc_transports(),
    )
    .await??
    .unwrap_or_default();
    livekit_url(&transports).ok_or(CallsError::NoLiveKitTransport)
}

/// The URL of the first LiveKit transport in `transports`.
fn livekit_url(transports: &[RtcTransport]) -> Option<String> {
    transports.iter().find_map(|transport| match transport {
        RtcTransport::LiveKit(livekit) => Some(livekit.service_url.clone()),
        _ => None,
    })
}

/// Asks the LiveKit JWT service at `service_url` for a grant to join the room of `request`.
///
/// The OpenID token comes from the account. The legacy endpoint `/sfu/get` is tried first, as
/// Element Call does, so the LiveKit identity matches; a 404 from it means a service without the
/// legacy endpoint, so `/get_token` is asked instead. Other refusals are final, and a redirect is
/// never followed: the OpenID token goes to `service_url` only. `proxy` is the device proxy
/// setting, see [`http_client`].
pub async fn fetch_grant(
    client: &Client,
    service_url: &str,
    request: GrantRequest<'_>,
    proxy: Option<&str>,
) -> Result<LiveKitGrant, CallsError> {
    let http = http_client(proxy)?;
    let openid = openid_token(client).await?;
    let base = service_url.trim_end_matches('/');
    match post_grant(
        &http,
        &format!("{base}/sfu/get"),
        &legacy_body(&request, &openid),
    )
    .await
    {
        Err(CallsError::GrantRejected { status: 404 }) => {
            post_grant(
                &http,
                &format!("{base}/get_token"),
                &get_token_body(&request, &openid),
            )
            .await
        }
        result => result,
    }
}

/// Requests an OpenID token for the account and copies it into [`OpenIdToken`].
async fn openid_token(client: &Client) -> Result<OpenIdToken, CallsError> {
    let deadline = tokio::time::Instant::now() + OPENID_TIMEOUT;
    let response = before(
        deadline,
        "OpenID token",
        client.account().request_openid_token(),
    )
    .await??;
    Ok(OpenIdToken {
        access_token: response.access_token,
        token_type: response.token_type.to_string(),
        matrix_server_name: response.matrix_server_name.to_string(),
        expires_in: response.expires_in.as_secs(),
    })
}

/// Posts `body` to a JWT service endpoint and reads the grant of a success answer.
async fn post_grant(
    http: &reqwest::Client,
    url: &str,
    body: &Value,
) -> Result<LiveKitGrant, CallsError> {
    let response = http
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|err| CallsError::Transport(err.without_url().to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(CallsError::GrantRejected {
            status: status.as_u16(),
        });
    }
    let text = response
        .text()
        .await
        .map_err(|err| CallsError::Transport(err.without_url().to_string()))?;
    parse_grant(&text)
}

/// The HTTP client of one grant request. Redirects are not followed, so the OpenID token is never
/// re-sent elsewhere. `proxy` is the device proxy: `None` or a blank value means no proxy, and a
/// value that is not usable fails the request. Errors never carry a URL, which may hold a password.
fn http_client(proxy: Option<&str>) -> Result<reqwest::Client, CallsError> {
    let builder = reqwest::Client::builder()
        .user_agent(format!("{}/{}", brand::APP_NAME, env!("CARGO_PKG_VERSION")))
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    let builder = match proxy.map(str::trim).filter(|url| !url.is_empty()) {
        None => builder,
        Some(url) => builder.proxy(check_proxy(url)?),
    };
    builder
        .build()
        .map_err(|err| CallsError::Client(err.without_url().to_string()))
}

/// Parses a proxy setting: the pure rule of [`check_proxy_url`], then the parser reqwest uses.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, CallsError> {
    check_proxy_url(url).map_err(|err| CallsError::Client(err.to_string()))?;
    reqwest::Proxy::all(url).map_err(|_| CallsError::Client(ProxyError::Invalid.to_string()))
}

/// The body of `POST /get_token`: the room, the slot, the OpenID token and the member.
fn get_token_body(request: &GrantRequest<'_>, openid: &OpenIdToken) -> Value {
    json!({
        "room_id": request.room_id,
        "slot_id": SLOT_ID,
        "openid_token": openid,
        "member": {
            "id": request.member_id,
            "claimed_user_id": request.user_id,
            "claimed_device_id": request.device_id,
        },
    })
}

/// The body of the legacy `POST /sfu/get`: the room, the OpenID token and the device.
fn legacy_body(request: &GrantRequest<'_>, openid: &OpenIdToken) -> Value {
    json!({
        "room": request.room_id,
        "openid_token": openid,
        "device_id": request.device_id,
    })
}

/// The answer of a JWT service: the SFU URL and the token.
#[derive(Deserialize)]
struct GrantWire {
    url: String,
    jwt: String,
}

/// Reads a grant from a success answer. Both fields must be present and not empty. The error
/// does not echo the answer, which holds the token.
fn parse_grant(text: &str) -> Result<LiveKitGrant, CallsError> {
    let wire: GrantWire = serde_json::from_str(text).map_err(|_| CallsError::InvalidGrant)?;
    if wire.url.is_empty() || wire.jwt.is_empty() {
        return Err(CallsError::InvalidGrant);
    }
    Ok(LiveKitGrant {
        url: wire.url,
        jwt: wire.jwt,
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::rtc::LiveKitRtcTransport;
    use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const ROOM: &str = "!room:localhost";

    fn request() -> GrantRequest<'static> {
        GrantRequest {
            room_id: ROOM,
            user_id: "@alice:localhost",
            device_id: "DEVICEID",
            member_id: "DEVICEID",
        }
    }

    fn openid() -> OpenIdToken {
        OpenIdToken {
            access_token: "secret-access".to_owned(),
            token_type: "Bearer".to_owned(),
            matrix_server_name: "localhost".to_owned(),
            expires_in: 3600,
        }
    }

    #[test]
    fn get_token_body_names_every_field() {
        let body = get_token_body(&request(), &openid());

        assert_eq!(body["room_id"], ROOM);
        assert_eq!(body["slot_id"], "m.call#ROOM");
        assert_eq!(body["openid_token"]["access_token"], "secret-access");
        assert_eq!(body["member"]["id"], "DEVICEID");
        assert_eq!(body["member"]["claimed_user_id"], "@alice:localhost");
        assert_eq!(body["member"]["claimed_device_id"], "DEVICEID");
    }

    #[test]
    fn legacy_body_names_room_token_and_device() {
        let body = legacy_body(&request(), &openid());

        assert_eq!(body["room"], ROOM);
        assert_eq!(body["openid_token"]["token_type"], "Bearer");
        assert_eq!(body["device_id"], "DEVICEID");
    }

    #[test]
    fn parse_grant_reads_url_and_jwt() {
        let grant =
            parse_grant(r#"{"url":"ws://localhost:7880","jwt":"header.payload.sig"}"#).unwrap();

        assert_eq!(grant.url, "ws://localhost:7880");
        assert_eq!(grant.jwt, "header.payload.sig");
    }

    #[test]
    fn parse_grant_rejects_missing_jwt() {
        let result = parse_grant(r#"{"url":"ws://localhost:7880"}"#);
        assert!(matches!(result, Err(CallsError::InvalidGrant)));
    }

    #[test]
    fn parse_grant_rejects_empty_url() {
        let result = parse_grant(r#"{"url":"","jwt":"header.payload.sig"}"#);
        assert!(matches!(result, Err(CallsError::InvalidGrant)));
    }

    #[test]
    fn grant_debug_hides_jwt() {
        let grant = LiveKitGrant {
            url: "ws://localhost:7880".to_owned(),
            jwt: "header.payload.sig".to_owned(),
        };
        let shown = format!("{grant:?}");

        assert!(!shown.contains("header.payload.sig"), "{shown}");
        assert!(shown.contains("<redacted>"), "{shown}");
    }

    #[test]
    fn openid_debug_hides_access_token() {
        let shown = format!("{:?}", openid());

        assert!(!shown.contains("secret-access"), "{shown}");
        assert!(shown.contains("localhost"), "{shown}");
    }

    #[test]
    fn livekit_url_picks_the_livekit_transport() {
        let transports = [RtcTransport::LiveKit(LiveKitRtcTransport::new(
            "https://livekit.example".to_owned(),
        ))];

        assert_eq!(
            livekit_url(&transports).as_deref(),
            Some("https://livekit.example")
        );
    }

    #[test]
    fn livekit_url_is_none_without_transport() {
        assert_eq!(livekit_url(&[]), None);
    }

    /// A client logged in as `@alice:localhost`, against the mock homeserver.
    async fn logged_in_client(server: &MatrixMockServer) -> Client {
        let user: OwnedUserId = "@alice:localhost".parse().unwrap();
        let device: OwnedDeviceId = "DEVICEID".into();
        server
            .client_builder()
            .logged_in_with_token("1234".to_owned(), user, device)
            .build()
            .await
    }

    /// Mounts the OpenID endpoint of the account.
    async fn mock_openid(server: &MatrixMockServer) {
        Mock::given(method("POST"))
            .and(path_regex(
                r"^/_matrix/client/v3/user/.*/openid/request_token$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "secret-access",
                "token_type": "Bearer",
                "matrix_server_name": "localhost",
                "expires_in": 3600,
            })))
            .mount(server.server())
            .await;
    }

    fn grant_answer() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "url": "ws://localhost:7880",
            "jwt": "header.payload.sig",
        }))
    }

    #[tokio::test]
    async fn grant_uses_legacy_endpoint_first() {
        let server = MatrixMockServer::new().await;
        mock_openid(&server).await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/sfu/get"))
            .and(body_partial_json(serde_json::json!({
                "room": ROOM,
                "device_id": "DEVICEID",
                "openid_token": {"access_token": "secret-access"},
            })))
            .respond_with(grant_answer())
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt", server.uri());

        let grant = fetch_grant(&client, &service, request(), None)
            .await
            .unwrap();

        assert_eq!(grant.url, "ws://localhost:7880");
        assert_eq!(grant.jwt, "header.payload.sig");
    }

    #[tokio::test]
    async fn grant_falls_back_to_get_token_on_404() {
        let server = MatrixMockServer::new().await;
        mock_openid(&server).await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/sfu/get"))
            .respond_with(ResponseTemplate::new(404))
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/get_token"))
            .and(body_partial_json(serde_json::json!({
                "room_id": ROOM,
                "slot_id": "m.call#ROOM",
                "openid_token": {"access_token": "secret-access"},
                "member": {
                    "id": "DEVICEID",
                    "claimed_user_id": "@alice:localhost",
                    "claimed_device_id": "DEVICEID",
                },
            })))
            .respond_with(grant_answer())
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt/", server.uri());

        let grant = fetch_grant(&client, &service, request(), None)
            .await
            .unwrap();

        assert_eq!(grant.jwt, "header.payload.sig");
    }

    #[tokio::test]
    async fn grant_refusal_is_not_retried_on_get_token() {
        let server = MatrixMockServer::new().await;
        mock_openid(&server).await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/sfu/get"))
            .respond_with(ResponseTemplate::new(401))
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/get_token"))
            .respond_with(grant_answer())
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt", server.uri());

        let result = fetch_grant(&client, &service, request(), None).await;

        assert!(
            matches!(result, Err(CallsError::GrantRejected { status: 401 })),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn grant_does_not_follow_a_redirect() {
        let server = MatrixMockServer::new().await;
        mock_openid(&server).await;
        Mock::given(method("POST"))
            .and(path("/livekit/jwt/sfu/get"))
            .respond_with(ResponseTemplate::new(307).insert_header(
                "location",
                format!("{}/elsewhere/sfu/get", server.uri()).as_str(),
            ))
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/elsewhere/sfu/get"))
            .respond_with(grant_answer())
            .expect(0)
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt", server.uri());

        let result = fetch_grant(&client, &service, request(), None).await;

        assert!(
            matches!(result, Err(CallsError::GrantRejected { status: 307 })),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn grant_fails_on_an_unusable_proxy_before_asking_for_a_token() {
        let server = MatrixMockServer::new().await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt", server.uri());

        let result = fetch_grant(&client, &service, request(), Some("ftp://proxy.example")).await;

        assert!(matches!(result, Err(CallsError::Client(_))), "{result:?}");
    }

    #[test]
    fn blank_proxy_means_no_proxy() {
        assert!(http_client(None).is_ok());
        assert!(http_client(Some("   ")).is_ok());
    }

    #[test]
    fn proxy_of_a_supported_scheme_is_accepted() {
        assert!(http_client(Some("socks5h://proxy.example:1080")).is_ok());
    }

    #[test]
    fn proxy_of_an_unsupported_scheme_is_a_client_error() {
        let result = http_client(Some("ftp://proxy.example"));
        assert!(matches!(result, Err(CallsError::Client(_))), "{result:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn before_gives_up_on_a_step_that_never_ends() {
        let started = tokio::time::Instant::now();

        let result = before(
            started + Duration::from_secs(15),
            "step",
            std::future::pending::<()>(),
        )
        .await;

        assert!(
            matches!(result, Err(CallsError::Timeout("step"))),
            "{result:?}"
        );
        assert_eq!(started.elapsed(), Duration::from_secs(15));
    }

    #[tokio::test(start_paused = true)]
    async fn before_keeps_a_step_that_ends_in_time() {
        let now = tokio::time::Instant::now();

        let result = before(now + Duration::from_secs(15), "step", async {
            tokio::time::sleep(Duration::from_secs(14)).await;
            7
        })
        .await;

        assert!(matches!(result, Ok(7)), "{result:?}");
    }

    #[test]
    fn a_timeout_shows_as_a_network_error() {
        assert_eq!(
            CallsError::Timeout("step").kind(),
            crate::api::ErrorKind::Network
        );
    }

    #[tokio::test(start_paused = true)]
    async fn service_url_times_out_when_the_homeserver_never_answers() {
        let server = MatrixMockServer::new().await;
        Mock::given(method("GET"))
            .and(path_regex("rtc/transports"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(600)))
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;

        let result = service_url(&client).await;

        assert!(
            matches!(result, Err(CallsError::Timeout("transport discovery"))),
            "{result:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn grant_times_out_when_the_openid_token_never_comes() {
        let server = MatrixMockServer::new().await;
        Mock::given(method("POST"))
            .and(path_regex("openid/request_token"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(600)))
            .mount(server.server())
            .await;
        let client = logged_in_client(&server).await;
        let service = format!("{}/livekit/jwt", server.uri());

        let result = fetch_grant(&client, &service, request(), None).await;

        assert!(
            matches!(result, Err(CallsError::Timeout("OpenID token"))),
            "{result:?}"
        );
    }
}
