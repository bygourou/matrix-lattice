//! Own devices (sessions): the list, renames and sign-outs. Each command answers `Devices`, read
//! again after a write. Signing out proves the password with the user-interactive auth (UIA), like
//! the account commands. OIDC accounts manage their sessions on the provider's page instead.

use matrix_sdk::ruma::api::client::device::Device as SdkDevice;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AccountManagementActionData, AuthorizationServerMetadata,
};
use matrix_sdk::ruma::{OwnedDeviceId, UserId};
use matrix_sdk::{AuthSession, Client};

use crate::api::crypto::DeviceVerification;
use crate::api::session::{OwnDevice, OwnDevices, Password};
use crate::api::{DeviceId, RequestId, SessionEvt};
use crate::ctx::CoreCtx;

use super::SessionError;
use super::account::{answer, password_failure, running_client, user_id, with_password};

/// Handles `SessionCmd::GetDevices`: answers `Devices`.
pub(super) async fn get_devices(request: RequestId, ctx: &CoreCtx) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        devices_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::RenameDevice`: answers `Devices`, read again after the write. The name is
/// trimmed; a blank name is refused without a server call.
pub(super) async fn rename_device(
    request: RequestId,
    device: DeviceId,
    name: String,
    ctx: &CoreCtx,
) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(SessionError::BlankDeviceName);
        }
        client
            .rename_device(&OwnedDeviceId::from(device.as_str()), name)
            .await?;
        devices_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Handles `SessionCmd::SignOutDevices`: answers `Devices`, read again after the sign-out. An empty
/// list and our own device are refused without a server call. A refused password is `WrongPassword`.
pub(super) async fn sign_out_devices(
    request: RequestId,
    devices: Vec<DeviceId>,
    password: Password,
    ctx: &CoreCtx,
) {
    let result: Result<SessionEvt, SessionError> = async {
        let client = running_client(ctx)?;
        let user = user_id(&client)?;
        if devices.is_empty() {
            return Err(SessionError::NoDevices);
        }
        let ids: Vec<OwnedDeviceId> = devices
            .iter()
            .map(|device| OwnedDeviceId::from(device.as_str()))
            .collect();
        if client
            .device_id()
            .is_some_and(|own| ids.iter().any(|id| id.as_str() == own.as_str()))
        {
            return Err(SessionError::OwnDeviceRefused);
        }
        let sdk = &client;
        let wanted = &ids;
        with_password(
            &user,
            &password.0,
            |auth| async move {
                sdk.delete_devices(wanted, auth)
                    .await
                    .map_err(matrix_sdk::Error::from)
            },
            password_failure,
        )
        .await?;
        devices_event(request, &client).await
    }
    .await;
    answer(request, result, ctx);
}

/// Reads our devices, answered as `Devices`: the current device, the verification of each one, and
/// the sessions page of an OIDC account. Most recently seen first, never seen last.
async fn devices_event(request: RequestId, client: &Client) -> Result<SessionEvt, SessionError> {
    let own = user_id(client)?;
    let current = client.device_id().ok_or(SessionError::NoClient)?;
    let response = client.devices().await?;
    let mut devices = Vec::with_capacity(response.devices.len());
    for device in response.devices {
        let verification = verification_of(client, &own, &device.device_id).await;
        devices.push(to_vm(device, verification));
    }
    devices.sort_by(|a, b| {
        b.last_seen_ms
            .cmp(&a.last_seen_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(SessionEvt::Devices {
        request,
        devices: OwnDevices {
            current: DeviceId::from(current.as_str()),
            devices,
            manage_url: manage_url(client).await,
        },
    })
}

/// Whether our cross-signing identity verified the device. Unknown when its keys are not in the
/// local store, or the lookup fails.
async fn verification_of(
    client: &Client,
    user: &UserId,
    device: &OwnedDeviceId,
) -> DeviceVerification {
    match client.encryption().get_device(user, device).await {
        Ok(Some(found)) if found.is_verified_with_cross_signing() => DeviceVerification::Verified,
        Ok(Some(_)) => DeviceVerification::Unverified,
        Ok(None) => DeviceVerification::Unknown,
        Err(err) => {
            tracing::debug!(error = %err, "device verification unknown");
            DeviceVerification::Unknown
        }
    }
}

/// The provider's sessions page, for an OIDC account only. Any failure means no page.
async fn manage_url(client: &Client) -> Option<String> {
    if !matches!(client.session(), Some(AuthSession::OAuth(_))) {
        return None;
    }
    match client.oauth().cached_server_metadata().await {
        Ok(metadata) => manage_url_of(&metadata),
        Err(err) => {
            tracing::debug!(error = %err, "no sessions page advertised");
            None
        }
    }
}

/// The devices-list page the provider advertises in its metadata, `None` when it advertises none.
fn manage_url_of(metadata: &AuthorizationServerMetadata) -> Option<String> {
    metadata
        .account_management_url_with_action(AccountManagementActionData::DevicesList)
        .map(|url| url.to_string())
}

/// The view of one of our devices. `last_seen_ts` becomes milliseconds since the Unix epoch.
fn to_vm(device: SdkDevice, verification: DeviceVerification) -> OwnDevice {
    OwnDevice {
        id: DeviceId::from(device.device_id.as_str()),
        name: device.display_name,
        last_seen_ip: device.last_seen_ip,
        last_seen_ms: device.last_seen_ts.map(|ts| u64::from(ts.0)),
        verification,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::session::Account;
    use crate::api::{Area, ErrorKind, Event, SessionCmd};
    use crate::session::account::tests::{
        PASSWORD, answer_to, ctx_in, login, mock_json, mock_uia, server_with_login, wrong_password,
    };

    /// The device list endpoint.
    const DEVICES: &str = r"^/_matrix/client/v3/devices$";
    /// The sign-out endpoint.
    const DELETE_DEVICES: &str = "/_matrix/client/v3/delete_devices";

    /// Our devices, most recently seen first: a fresh login, a stale one, two never seen.
    fn device_list(current: &Account) -> Value {
        json!({"devices": [
            {"device_id": "ZZZ"},
            {"device_id": "OLDER", "display_name": "Old phone", "last_seen_ip": "10.0.0.1", "last_seen_ts": 1000},
            {"device_id": "AAA", "display_name": "Tablet"},
            {"device_id": current.device_id.as_str(), "display_name": "This one", "last_seen_ip": "10.0.0.2", "last_seen_ts": 3000},
            {"device_id": "NEWER", "last_seen_ip": "10.0.0.3", "last_seen_ts": 5000}
        ]})
    }

    #[tokio::test]
    async fn devices_lists_sorted_with_current() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        mock_json(&server, "GET", DEVICES, device_list(&account)).await;
        let request = RequestId::next();

        let got = answer_to(&ctx, &mut rx, SessionCmd::GetDevices { request }).await;

        let device = |id: &str, name: Option<&str>, ip: Option<&str>, ms: Option<u64>| OwnDevice {
            id: DeviceId::from(id),
            name: name.map(str::to_owned),
            last_seen_ip: ip.map(str::to_owned),
            last_seen_ms: ms,
            verification: DeviceVerification::Unknown,
        };
        // Our own device keys are in the local store after login, but not cross-signed: unverified.
        let mut this_one = device(
            account.device_id.as_str(),
            Some("This one"),
            Some("10.0.0.2"),
            Some(3000),
        );
        this_one.verification = DeviceVerification::Unverified;
        assert_eq!(
            got,
            Some(Event::Session(SessionEvt::Devices {
                request,
                devices: OwnDevices {
                    current: DeviceId::from(account.device_id.as_str()),
                    devices: vec![
                        device("NEWER", None, Some("10.0.0.3"), Some(5000)),
                        this_one,
                        device("OLDER", Some("Old phone"), Some("10.0.0.1"), Some(1000)),
                        device("AAA", Some("Tablet"), None, None),
                        device("ZZZ", None, None, None),
                    ],
                    manage_url: None,
                },
            }))
        );
    }

    #[tokio::test]
    async fn devices_verification_unknown_without_keys() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        mock_json(&server, "GET", DEVICES, device_list(&account)).await;
        let request = RequestId::next();

        // Only our own keys are in the local store: the other devices are unknown, not verified.
        let got = answer_to(&ctx, &mut rx, SessionCmd::GetDevices { request }).await;

        let Some(Event::Session(SessionEvt::Devices { devices, .. })) = got else {
            panic!("no Devices event: {got:?}");
        };
        assert_eq!(devices.devices.len(), 5);
        for device in &devices.devices {
            let expected = if device.id == devices.current {
                DeviceVerification::Unverified
            } else {
                DeviceVerification::Unknown
            };
            assert_eq!(device.verification, expected, "{}", device.id);
        }
    }

    #[tokio::test]
    async fn devices_manage_url_none_for_password_session() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        mock_json(&server, "GET", DEVICES, device_list(&account)).await;
        let request = RequestId::next();

        let got = answer_to(&ctx, &mut rx, SessionCmd::GetDevices { request }).await;

        let Some(Event::Session(SessionEvt::Devices { devices, .. })) = got else {
            panic!("no Devices event: {got:?}");
        };
        assert_eq!(devices.manage_url, None);
    }

    /// Provider metadata as JSON, with the account management URI only when given.
    fn metadata_json(account_management_uri: Option<&str>) -> Value {
        let mut metadata = json!({
            "issuer": "https://server.local/",
            "authorization_endpoint": "https://server.local/authorize",
            "token_endpoint": "https://server.local/token",
            "response_types_supported": ["code"],
            "response_modes_supported": ["query", "fragment"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "revocation_endpoint": "https://server.local/revoke",
            "code_challenge_methods_supported": ["S256"],
            "account_management_actions_supported": ["org.matrix.devices_list"],
        });
        if let Some(uri) = account_management_uri {
            metadata["account_management_uri"] = json!(uri);
        }
        metadata
    }

    #[test]
    fn manage_url_is_the_devices_list_page() {
        let metadata: AuthorizationServerMetadata =
            serde_json::from_value(metadata_json(Some("https://server.local/account")))
                .expect("valid metadata");

        assert_eq!(
            manage_url_of(&metadata),
            Some("https://server.local/account?action=org.matrix.devices_list".to_owned())
        );
    }

    #[test]
    fn manage_url_none_without_account_management_uri() {
        let metadata: AuthorizationServerMetadata =
            serde_json::from_value(metadata_json(None)).expect("valid metadata");

        assert_eq!(manage_url_of(&metadata), None);
    }

    #[tokio::test]
    async fn rename_device_server_failure_is_error() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/devices/"))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Unknown device"
            })))
            .mount(server.server())
            .await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::RenameDevice {
                request,
                device: DeviceId::from(account.device_id.as_str()),
                name: "Phone".to_owned(),
            },
        )
        .await;

        let Some(Event::Error {
            area,
            request: answered,
            kind,
        }) = got
        else {
            panic!("no Error event: {got:?}");
        };
        assert_eq!(area, Area::Session);
        assert_eq!(answered, Some(request));
        assert_eq!(kind, ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn rename_device_trims_then_rereads() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        let current = account.device_id.as_str().to_owned();
        Mock::given(method("PUT"))
            .and(path(format!("/_matrix/client/v3/devices/{current}")))
            .and(body_partial_json(json!({"display_name": "Phone"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        mock_json(
            &server,
            "GET",
            DEVICES,
            json!({"devices": [{"device_id": current, "display_name": "Phone", "last_seen_ts": 3000}]}),
        )
        .await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::RenameDevice {
                request,
                device: DeviceId::from(current.as_str()),
                name: "  Phone  ".to_owned(),
            },
        )
        .await;

        let Some(Event::Session(SessionEvt::Devices {
            request: answered,
            devices,
        })) = got
        else {
            panic!("no Devices event: {got:?}");
        };
        assert_eq!(answered, request);
        assert_eq!(devices.devices[0].name.as_deref(), Some("Phone"));
    }

    #[tokio::test]
    async fn rename_device_blank_is_refused() {
        let server = server_with_login().await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/devices/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::RenameDevice {
                request,
                device: DeviceId::from(account.device_id.as_str()),
                name: "   ".to_owned(),
            },
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("the device name is blank".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn sign_out_devices_succeeds_after_uia() {
        let server = server_with_login().await;
        mock_uia(
            &server,
            DELETE_DEVICES,
            PASSWORD,
            ResponseTemplate::new(200).set_body_json(json!({})),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        // The list read after the sign-out: the signed-out device is gone.
        mock_json(
            &server,
            "GET",
            DEVICES,
            json!({"devices": [{"device_id": account.device_id.as_str(), "last_seen_ts": 3000}]}),
        )
        .await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::SignOutDevices {
                request,
                devices: vec![DeviceId::from("OLDER")],
                password: Password(PASSWORD.to_owned()),
            },
        )
        .await;

        let Some(Event::Session(SessionEvt::Devices {
            request: answered,
            devices,
        })) = got
        else {
            panic!("no Devices event: {got:?}");
        };
        assert_eq!(answered, request);
        assert_eq!(devices.devices.len(), 1);
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let named: Vec<Value> = requests
            .iter()
            .filter(|req| req.url.path() == DELETE_DEVICES)
            .map(|req| serde_json::from_slice(&req.body).unwrap())
            .collect();
        assert!(
            named.iter().any(|body| body["devices"] == json!(["OLDER"])),
            "{named:?}"
        );
    }

    #[tokio::test]
    async fn sign_out_devices_wrong_password_is_auth() {
        let server = server_with_login().await;
        mock_uia(&server, DELETE_DEVICES, "wrong", wrong_password()).await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::SignOutDevices {
                request,
                devices: vec![DeviceId::from("OLDER")],
                password: Password("wrong".to_owned()),
            },
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
        assert!(ctx.client().is_some());
    }

    #[tokio::test]
    async fn sign_out_devices_refuses_own_device() {
        let server = server_with_login().await;
        Mock::given(method("POST"))
            .and(path(DELETE_DEVICES))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let account = login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::SignOutDevices {
                request,
                devices: vec![
                    DeviceId::from("OLDER"),
                    DeviceId::from(account.device_id.as_str()),
                ],
                password: Password(PASSWORD.to_owned()),
            },
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("the current device is signed out with logout".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn sign_out_devices_refuses_empty() {
        let server = server_with_login().await;
        Mock::given(method("POST"))
            .and(path(DELETE_DEVICES))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        login(&ctx, &mut rx, &server).await;
        let request = RequestId::next();

        let got = answer_to(
            &ctx,
            &mut rx,
            SessionCmd::SignOutDevices {
                request,
                devices: Vec::new(),
                password: Password(PASSWORD.to_owned()),
            },
        )
        .await;

        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Session,
                request: Some(request),
                kind: ErrorKind::Other("no device to sign out".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn device_commands_without_client_fail_with_auth() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, mut rx) = ctx_in(dir.path());
        let cases: [fn(RequestId) -> SessionCmd; 3] = [
            |request| SessionCmd::GetDevices { request },
            |request| SessionCmd::RenameDevice {
                request,
                device: DeviceId::from("OLDER"),
                name: "Phone".to_owned(),
            },
            |request| SessionCmd::SignOutDevices {
                request,
                devices: vec![DeviceId::from("OLDER")],
                password: Password(PASSWORD.to_owned()),
            },
        ];

        for make in cases {
            let request = RequestId::next();
            let got = answer_to(&ctx, &mut rx, make(request)).await;
            assert_eq!(
                got,
                Some(Event::Error {
                    area: Area::Session,
                    request: Some(request),
                    kind: ErrorKind::Auth,
                }),
                "{:?}",
                make(request)
            );
        }
    }
}
