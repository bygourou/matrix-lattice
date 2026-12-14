//! Server capabilities (lane C4): what the logged-in homeserver supports, probed from
//! `/versions` (versions and `unstable_features`), the authorization server metadata and
//! the RTC transports, and announced to the UI as [`SessionEvt::Capabilities`].
//!
//! The compatibility mode itself stays invisible: the UI hides the entries of the
//! features a server cannot provide (QR linking without MSC4108, group calls without a
//! LiveKit focus) instead of showing dead buttons. A feature that could not be read
//! counts as supported, so a transient failure hides nothing.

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
/// Ceiling of the RTC transport discovery, as in `calls::focus`.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(8);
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

/// Probes `client`'s server. `None` when even `/versions` could not be read: the UI then
/// keeps assuming support instead of being told a guess. The other probes never fail the
/// probe: a metadata or discovery failure reads as "not offered" (OIDC, QR) or "unknown"
/// (the LiveKit focus, which the well-known may still grow later).
pub(super) async fn probe(client: &Client) -> Option<ServerCapabilities> {
    let supported = match client.supported_versions().await {
        Ok(supported) => supported,
        Err(err) => {
            tracing::debug!(error = %err, "server capabilities: /versions unreadable");
            return None;
        }
    };
    let (oidc, device_authorization_grant) = match client.oauth().server_metadata().await {
        Ok(metadata) => (true, metadata.device_authorization_endpoint.is_some()),
        Err(_) => (false, false),
    };
    let livekit_focus =
        match tokio::time::timeout(DISCOVERY_TIMEOUT, client.discover_rtc_transports()).await {
            Ok(Ok(transports)) => Some(
                transports
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .any(|transport| matches!(transport, RtcTransport::LiveKit(_))),
            ),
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
    let (spawn_ctx, spawn_client) = (ctx.clone(), client.clone());
    let task = tokio::spawn(async move {
        let Some(capabilities) = probe(&spawn_client).await else {
            return;
        };
        let current = spawn_ctx.client();
        let same_session = current.as_ref().is_some_and(|current| {
            current.user_id().map(|user| user.to_string()) == user
                && current.device_id().map(|device| device.to_string()) == device
        });
        if same_session {
            spawn_ctx.emit(Event::Session(SessionEvt::Capabilities { capabilities }));
        }
    });
    ctx.replace_task(TASK_KEY, task.abort_handle());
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
}
