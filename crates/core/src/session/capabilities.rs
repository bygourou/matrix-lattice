//! Server capabilities (lane C4): what the logged-in homeserver supports, probed from
//! `/versions` (versions and `unstable_features`), the authorization server metadata and
//! the RTC transports, and announced to the UI as [`SessionEvt::Capabilities`].
//!
//! The compatibility mode itself stays invisible: the UI hides the entries of the
//! features a server cannot provide (QR linking without MSC4108, group calls without a
//! LiveKit focus) instead of showing dead buttons. A feature that could not be read
//! counts as supported, so a transient failure hides nothing — with one exception: the
//! authorization server metadata. Its absence is definitive (`oidc` and `qr_login`
//! false), exactly as `ServerInfo::oidc_issuer` already read it: a server without OAuth
//! discovery offers neither, and a QR flow that still fails says so in place.

use std::collections::BTreeSet;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::rtc::RtcTransport;
use matrix_sdk::ruma::api::{FeatureFlag, MatrixVersion};

use crate::api::session::ServerCapabilities;
use crate::api::{Event, SessionEvt};
use crate::ctx::CoreCtx;

/// The unstable feature that says simplified sliding sync is offered (MSC4186 kept the
/// MSC3575 name on the wire).
const SLIDING_SYNC_FEATURE: &str = "org.matrix.simplified_msc3575";
/// The unstable feature that says thread subscriptions are offered (MSC4306).
const THREAD_SUBSCRIPTIONS_FEATURE: &str = "org.matrix.msc4306";
/// The unstable feature that says delayed events are offered (MSC4140).
const DELAYED_EVENTS_FEATURE: &str = "org.matrix.msc4140";
/// Ceiling of each probe request (versions, metadata, RTC discovery), as in `calls::focus`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Key of the probe task in [`CoreCtx::replace_task`].
const TASK_KEY: &str = "session.capabilities";

/// Builds the view-model from the parts read off the server. `livekit_focus` is `None`
/// when the discovery could not answer (unknown): it then counts as supported.
pub(super) fn from_parts(
    versions: &BTreeSet<MatrixVersion>,
    features: &BTreeSet<FeatureFlag>,
    oidc: bool,
    device_authorization_grant: bool,
    livekit_focus: Option<bool>,
) -> ServerCapabilities {
    let has = |name: &str| features.contains(&FeatureFlag::from(name));
    ServerCapabilities {
        sliding_sync: has(SLIDING_SYNC_FEATURE),
        thread_subscriptions: has(THREAD_SUBSCRIPTIONS_FEATURE),
        delayed_events: has(DELAYED_EVENTS_FEATURE),
        // Authenticated media is the v1 media API, stable from spec v1.11.
        authenticated_media: versions
            .iter()
            .any(|version| *version >= MatrixVersion::V1_11),
        livekit_focus: livekit_focus.unwrap_or(true),
        qr_login: device_authorization_grant,
        oidc,
    }
}

/// The URL of the LiveKit JWT service of the first transport in `transports` that names one. Servers
/// advertise it as `livekit_service_url`, under the type `livekit` or, since MSC4195 was merged,
/// `m.livekit`, whose `url` is the SFU: no grant can be asked there.
#[allow(deprecated)] // the deprecated type and field are the ones deployed servers use
pub(crate) fn livekit_service_url(transports: &[RtcTransport]) -> Option<String> {
    transports.iter().find_map(|transport| match transport {
        RtcTransport::LegacyLiveKit(livekit) => livekit.service_url.clone(),
        RtcTransport::LiveKit(livekit) => livekit.service_url.clone(),
        _ => None,
    })
}

/// Probes `client`'s server. `None` when even `/versions` could not be read: the UI then
/// keeps assuming support instead of being told a guess. The other probes never fail the
/// probe: a metadata failure reads as "not offered" (OIDC, QR — see the module doc), a
/// discovery failure or timeout as "unknown" (the LiveKit focus).
pub(super) async fn probe(client: &Client) -> Option<ServerCapabilities> {
    let supported = match tokio::time::timeout(PROBE_TIMEOUT, client.supported_versions()).await {
        Ok(Ok(supported)) => supported,
        Ok(Err(err)) => {
            tracing::debug!(error = %err, "server capabilities: /versions unreadable");
            return None;
        }
        Err(_) => {
            tracing::debug!("server capabilities: /versions timed out");
            return None;
        }
    };
    let (oidc, device_authorization_grant) =
        match tokio::time::timeout(PROBE_TIMEOUT, client.oauth().server_metadata()).await {
            Ok(Ok(metadata)) => (true, metadata.device_authorization_endpoint.is_some()),
            Ok(Err(_)) | Err(_) => (false, false),
        };
    // `discover_rtc_transports` answers `None` when neither source could answer (the
    // well-known fetch failed, swallowed by the SDK): unknown, not "no focus". Only a
    // present list without a LiveKit transport is a definitive absence.
    let livekit_focus =
        match tokio::time::timeout(PROBE_TIMEOUT, client.discover_rtc_transports()).await {
            Ok(Ok(Some(transports))) => Some(livekit_service_url(&transports).is_some()),
            Ok(Ok(None)) => None,
            Ok(Err(err)) => {
                tracing::debug!(error = %err, "server capabilities: RTC discovery failed");
                None
            }
            Err(_) => {
                tracing::debug!("server capabilities: RTC discovery timed out");
                None
            }
        };
    Some(from_parts(
        &supported.versions,
        &supported.features,
        oidc,
        device_authorization_grant,
        livekit_focus,
    ))
}

/// Probes `client`'s server in a tracked background task and announces the result. Called
/// at every client install (login, restore, re-authentication): a server upgraded since
/// the last start is picked up then. The answer is dropped when the session changed in
/// the meantime (a logout or another login), so it never describes the wrong account.
pub(super) fn announce(ctx: &CoreCtx, client: &Client) {
    let user = client.user_id().map(|user| user.to_string());
    let device = client.device_id().map(|device| device.to_string());
    let homeserver = client.homeserver().to_string();
    let (spawn_ctx, spawn_client) = (ctx.clone(), client.clone());
    let task = tokio::spawn(async move {
        let Some(capabilities) = probe(&spawn_client).await else {
            return;
        };
        let current = spawn_ctx.client();
        let same_session = current.as_ref().is_some_and(|current| {
            current.user_id().map(|user| user.to_string()) == user
                && current.device_id().map(|device| device.to_string()) == device
                && current.homeserver().to_string() == homeserver
        });
        if same_session {
            spawn_ctx.emit(Event::Session(SessionEvt::Capabilities { capabilities }));
        }
    });
    ctx.replace_task(TASK_KEY, task.abort_handle());
}

/// Aborts a probe still running: logout calls it, so no authenticated request outlives
/// the session it described (the same-session guard would drop its answer anyway).
pub(super) fn cancel(ctx: &CoreCtx) {
    ctx.abort_task(TASK_KEY);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::api::MatrixVersion;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::{self, await_event};

    fn features(names: &[&str]) -> BTreeSet<FeatureFlag> {
        names.iter().map(|name| FeatureFlag::from(*name)).collect()
    }

    fn versions(names: &[&str]) -> BTreeSet<MatrixVersion> {
        names
            .iter()
            .map(|name| MatrixVersion::try_from(*name).unwrap())
            .collect()
    }

    #[test]
    fn from_parts_reads_the_features() {
        let caps = from_parts(
            &versions(&["v1.5", "v1.11"]),
            &features(&[
                SLIDING_SYNC_FEATURE,
                THREAD_SUBSCRIPTIONS_FEATURE,
                DELAYED_EVENTS_FEATURE,
            ]),
            true,
            true,
            Some(false),
        );

        assert_eq!(
            caps,
            ServerCapabilities {
                sliding_sync: true,
                thread_subscriptions: true,
                delayed_events: true,
                authenticated_media: true,
                livekit_focus: false,
                qr_login: true,
                oidc: true,
            }
        );
    }

    #[test]
    fn from_parts_reports_an_old_server() {
        let caps = from_parts(
            &versions(&["v1.5"]),
            &features(&[]),
            false,
            false,
            Some(false),
        );

        assert_eq!(
            caps,
            ServerCapabilities {
                sliding_sync: false,
                thread_subscriptions: false,
                delayed_events: false,
                authenticated_media: false,
                livekit_focus: false,
                qr_login: false,
                oidc: false,
            }
        );
    }

    #[test]
    fn the_livekit_service_is_found_under_both_transport_types() {
        let service = |transport: serde_json::Value| {
            livekit_service_url(&[serde_json::from_value(transport).unwrap()])
        };
        let jwt = "https://livekit.example/jwt";

        for kind in ["livekit", "m.livekit"] {
            let found = service(serde_json::json!({
                "type": kind,
                "url": "wss://sfu.example",
                "livekit_service_url": jwt,
            }));
            assert_eq!(found.as_deref(), Some(jwt), "{kind}");
        }
        let well_known = serde_json::json!({"type": "livekit", "livekit_service_url": jwt});
        assert_eq!(service(well_known).as_deref(), Some(jwt));
        // The address of the SFU gives no grant.
        let sfu = serde_json::json!({"type": "m.livekit", "url": "wss://sfu.example"});
        assert_eq!(service(sfu), None);
        assert_eq!(service(serde_json::json!({"type": "other"})), None);
    }

    #[tokio::test]
    async fn probe_finds_the_livekit_focus_of_a_server() {
        let server = MatrixMockServer::new().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex("rtc/transports"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "rtc_transports": [{
                        "type": "livekit",
                        "livekit_service_url": "https://livekit.example/jwt",
                    }],
                })),
            )
            .mount(server.server())
            .await;
        let client = probe_client(&server, &[]).await;

        assert!(probe(&client).await.unwrap().livekit_focus);
    }

    #[test]
    fn from_parts_counts_an_unknown_focus_as_supported() {
        let caps = from_parts(&versions(&["v1.5"]), &features(&[]), false, false, None);

        assert!(caps.livekit_focus);
    }

    #[test]
    fn unknown_server_assumes_every_feature_supported() {
        assert_eq!(
            ServerCapabilities::default(),
            ServerCapabilities {
                sliding_sync: true,
                thread_subscriptions: true,
                delayed_events: true,
                authenticated_media: true,
                livekit_focus: true,
                qr_login: true,
                oidc: true,
            }
        );
    }

    /// A client of `server` whose supported versions are not cached, so the probe reads
    /// the mocked `/versions`. The mock serves the default versions (up to v1.11) plus
    /// `features`.
    async fn probe_client(server: &MatrixMockServer, features: &[&'static str]) -> Client {
        let mut versions = server.mock_versions();
        for feature in features {
            versions = versions.with_feature(feature, true);
        }
        versions.ok().mount().await;
        // No authorization server metadata and no RTC transports are mocked: both probes
        // answer "not offered" from the mock's 404s.
        server.client_builder().no_server_versions().build().await
    }

    #[tokio::test]
    async fn probe_reads_the_mocked_versions() {
        let server = MatrixMockServer::new().await;
        let client = probe_client(&server, &[SLIDING_SYNC_FEATURE, DELAYED_EVENTS_FEATURE]).await;

        let caps = probe(&client).await.unwrap();

        assert!(caps.sliding_sync);
        assert!(caps.delayed_events);
        assert!(!caps.thread_subscriptions);
        assert!(caps.authenticated_media);
        assert!(!caps.oidc);
        assert!(!caps.qr_login);
    }

    #[tokio::test]
    async fn probe_reports_no_features_on_a_plain_versions_answer() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_versions(vec!["v1.5"])
            .ok()
            .mount()
            .await;
        let client = server.client_builder().no_server_versions().build().await;

        let caps = probe(&client).await.unwrap();

        assert!(!caps.sliding_sync);
        assert!(!caps.delayed_events);
        assert!(!caps.thread_subscriptions);
        assert!(!caps.authenticated_media);
    }

    #[tokio::test]
    async fn announce_emits_the_capabilities_of_the_installed_client() {
        let server = MatrixMockServer::new().await;
        let client = probe_client(&server, &[SLIDING_SYNC_FEATURE]).await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));

        announce(&ctx, &client);

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(evt, Event::Session(SessionEvt::Capabilities { .. }))
        })
        .await;
        let Some(Event::Session(SessionEvt::Capabilities { capabilities })) = got else {
            panic!("no Capabilities event: {got:?}");
        };
        assert!(capabilities.sliding_sync);
        assert!(!capabilities.delayed_events);
    }

    #[tokio::test]
    async fn probe_is_none_when_versions_cannot_be_read() {
        let server = MatrixMockServer::new().await;
        // No `/versions` mock: the server answers 404.
        let client = server.client_builder().no_server_versions().build().await;

        assert!(probe(&client).await.is_none());
    }

    #[tokio::test]
    async fn announce_drops_the_answer_when_the_session_changed() {
        let server = MatrixMockServer::new().await;
        // A slow `/versions`: the probe is still running when the session goes away.
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/_matrix/client/versions"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "versions": ["v1.5"] }))
                    .set_delay(Duration::from_millis(400)),
            )
            .mount(server.server())
            .await;
        let client = server.client_builder().no_server_versions().build().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client.clone()));

        announce(&ctx, &client);
        // The session ends while the probe runs: its answer must not be announced.
        ctx.set_client(None);

        // Absence has no event to await: wait bounded past the slow answer (400 ms
        // delay, the rest of the probe is local 404s), then require silence.
        let got = await_event(&mut rx, Duration::from_secs(2), |evt| {
            matches!(evt, Event::Session(SessionEvt::Capabilities { .. }))
        })
        .await;
        assert!(got.is_none(), "{got:?}");
    }
}
