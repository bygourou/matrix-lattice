//! Dehydrated devices (MSC3814, F67d): an offline device on the homeserver that receives the
//! room keys sent while this client is away. Behind the device setting `DEHYDRATED_DEVICES`,
//! default off.
//!
//! What the SDK (matrix-sdk 0.19.1) allows, and what this file does with it:
//! - `start` takes a `SecretStore`, and a `SecretStore` can only be opened with the recovery key
//!   (`open_secret_store`; its fields are private to the SDK). `only_if_key_cached` still takes
//!   the store as an argument, so it cannot run at launch either. The device therefore starts
//!   only right after a key entry: recovery restore, enable, change of key (the hooks in
//!   `restore.rs` and `recovery.rs`).
//! - Launch: nothing starts. A client restored from its saved session keeps no dehydrated
//!   device running until the user enters the recovery key again.
//! - Rotation: the SDK's rotation task (one new device every 7 days) belongs to the client. It
//!   runs only while the client lives after a start, so it stops at quit and resumes at the next
//!   key entry.
//! - Turning the setting off deletes the device (`delete` also stops the rotation). Turning it
//!   on does nothing until the next key entry; the settings screen says so.
//! - Rehydration failure: the SDK's `start` swallows it (it emits `RehydrationError`) and then
//!   creates a new device, which replaces the old one, so room keys queued for the old device
//!   can be lost. This file reports such a start as `Failed`. No public SDK call rehydrates with
//!   the stored key without `start`, so there is no way to retry the rehydration alone.
//!
//! Gaps, not built yet:
//! - A DELETE that fails (network, or the session is gone) is not retried. The setting stays
//!   off and the device stays on the server until the next delete.
//! - `DehydratedDeviceEvent::DrainTruncated` is an error of the rehydration, not an event; a
//!   lagged state stream may drop the `RehydrationError`, and then the start reports `Started`.

use std::collections::HashMap;
use std::fmt::Display;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use futures_util::{FutureExt, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::encryption::dehydrated_devices::DehydratedDeviceEvent;
use tokio::sync::Mutex;

use crate::api::Event;
use crate::api::crypto::{CryptoEvt, DehydrationState, SecretString};
use crate::api::settings::DEHYDRATED_DEVICES;
use crate::ctx::CoreCtx;
use crate::settings::device_bool;

/// The state of one client's dehydrated device: the gate that serialises its starts and
/// deletes (the SDK's calls interleave badly: a start creates a device while a delete removes
/// one), and the number of starts requested so far. Only the latest start emits `Started`.
#[derive(Default)]
struct Lane {
    gate: Mutex<()>,
    starts: AtomicU64,
}

/// The lane of `client`. Keyed by homeserver, user and device, so a second client in the process
/// has its own lane and does not wait for the first.
fn lane(client: &Client) -> Arc<Lane> {
    static LANES: OnceLock<std::sync::Mutex<HashMap<String, Arc<Lane>>>> = OnceLock::new();
    let key = format!(
        "{}|{:?}|{:?}",
        client.homeserver(),
        client.user_id(),
        client.device_id()
    );
    let lanes = LANES.get_or_init(Default::default);
    let mut map = lanes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(map.entry(key).or_default())
}

/// Marks a start of `client` as requested and returns its number.
fn new_ticket(client: &Client) -> u64 {
    lane(client).starts.fetch_add(1, Ordering::SeqCst) + 1
}

/// Starts the dehydrated device after a key entry: the key opens secret storage, then the SDK
/// rehydrates the existing device and creates the next one. Spawned, so the caller answers its
/// command first; the outcome comes as `CryptoEvt::Dehydration`.
pub(super) fn start_with_key(ctx: &CoreCtx, client: Client, key: SecretString) {
    let ticket = new_ticket(&client);
    let ctx = ctx.clone();
    tokio::spawn(async move {
        start(&ctx, &client, key, ticket).await;
    });
}

/// Called by the settings area after a device-level write that changed a value. Turning the
/// setting off deletes the dehydrated device, in the background. Any other change does nothing.
pub(crate) fn on_device_setting(
    ctx: &CoreCtx,
    client: &Client,
    key: &str,
    value: Option<&serde_json::Value>,
) {
    if !turns_off(key, value) {
        return;
    }
    let ctx = ctx.clone();
    let client = client.clone();
    tokio::spawn(async move {
        turn_off(&ctx, &client).await;
    });
}

/// Whether a write of `value` (`None`: removed) to `key` turns the setting off. Absent or
/// non-boolean values mean off, as `device_bool` reads them.
fn turns_off(key: &str, value: Option<&serde_json::Value>) -> bool {
    key == DEHYDRATED_DEVICES && value.and_then(serde_json::Value::as_bool) != Some(true)
}

/// The start after a key entry. Returns `None` when nothing was started (setting off); otherwise
/// the state reached. Only the latest start emits its state.
async fn start(
    ctx: &CoreCtx,
    client: &Client,
    key: SecretString,
    ticket: u64,
) -> Option<DehydrationState> {
    let lane = lane(client);
    let _gate = lane.gate.lock().await;
    if !device_bool(ctx, DEHYDRATED_DEVICES, false).await {
        return None;
    }
    let state = start_on(client, key).await;
    if !device_bool(ctx, DEHYDRATED_DEVICES, false).await {
        // Turned off while the start ran: the device it made goes too.
        return Some(delete_and_report(ctx, client).await);
    }
    if ticket == lane.starts.load(Ordering::SeqCst) {
        emit_for(ctx, client, state.clone());
    }
    Some(state)
}

/// Probes the homeserver, opens secret storage with `key` and starts the SDK's dehydrated device.
async fn start_on(client: &Client, key: SecretString) -> DehydrationState {
    let encryption = client.encryption();
    let devices = encryption.dehydrated_devices();
    match devices.is_supported().await {
        Ok(true) => {}
        Ok(false) => return DehydrationState::Unsupported,
        Err(err) => return failed(&err),
    }
    let opened = encryption
        .secret_storage()
        .open_secret_store(key.expose())
        .await;
    drop(key);
    let store = match opened {
        Ok(store) => store,
        Err(err) => return failed(&err),
    };
    // The SDK does not return the id of the device it uploads: read it from its events, which
    // are queued from before the start.
    let mut events = pin!(devices.state_stream());
    let outcome = devices.start(&store).await;
    let mut device_id = None;
    let mut rehydration_failed = false;
    while let Some(item) = events.next().now_or_never().flatten() {
        // A lagged item only drops events: the id may be lost, the start is not.
        match item {
            Ok(DehydratedDeviceEvent::Uploaded { device_id: id }) => {
                device_id = Some(id.to_string());
            }
            Ok(DehydratedDeviceEvent::RehydrationError { error }) => {
                tracing::warn!(error = %error, "dehydrated device rehydration failed");
                rehydration_failed = true;
            }
            _ => {}
        }
    }
    match outcome {
        Ok(()) if rehydration_failed => DehydrationState::Failed,
        Ok(()) => DehydrationState::Started { device_id },
        Err(err) => failed(&err),
    }
}

/// Deletes the dehydrated device when the setting is turned off. Waits for a start in progress,
/// and does nothing when the setting was turned on again meanwhile. Returns `None` in that case.
async fn turn_off(ctx: &CoreCtx, client: &Client) -> Option<DehydrationState> {
    let lane = lane(client);
    let _gate = lane.gate.lock().await;
    if device_bool(ctx, DEHYDRATED_DEVICES, false).await {
        return None;
    }
    Some(delete_and_report(ctx, client).await)
}

/// Deletes the device when the server supports it, and emits the state. A server without
/// MSC3814 has no device to delete, so it gets `Unsupported` and no DELETE.
async fn delete_and_report(ctx: &CoreCtx, client: &Client) -> DehydrationState {
    let devices = client.encryption().dehydrated_devices();
    let state = match devices.is_supported().await {
        Ok(false) => DehydrationState::Unsupported,
        Ok(true) => match devices.delete().await {
            Ok(()) => DehydrationState::Stopped,
            Err(err) => failed(&err),
        },
        Err(err) => failed(&err),
    };
    emit_for(ctx, client, state.clone());
    state
}

/// Emits the state, unless the context has moved to another client since the command started.
fn emit_for(ctx: &CoreCtx, client: &Client, state: DehydrationState) {
    if !is_current(ctx, client) {
        tracing::debug!("dehydrated device state dropped: the client changed");
        return;
    }
    ctx.emit(Event::Crypto(CryptoEvt::Dehydration { state }));
}

/// Whether `client` is the client the context holds now (same user and device).
fn is_current(ctx: &CoreCtx, client: &Client) -> bool {
    ctx.client().is_some_and(|current| {
        current.user_id() == client.user_id() && current.device_id() == client.device_id()
    })
}

/// Logs a failed SDK call (its text stays in the logs) and maps it to `Failed`.
fn failed(err: &dyn Display) -> DehydrationState {
    tracing::warn!(error = %err, "dehydrated device command failed");
    DehydrationState::Failed
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use matrix_sdk::ruma::device_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, Request, ResponseTemplate};

    use super::*;
    use crate::api::RequestId;
    use crate::api::settings::{SettingLevel, SettingsCmd};
    use crate::crypto::test_support::{
        AccountData, ctx_with_client, drain, logged_in, recovery_key_of,
    };
    use crate::ctx::AreaHandler;
    use crate::settings::SettingsHandler;
    use crate::test_util::await_event;

    const PROBE_PATH: &str = "/_matrix/client/unstable/org.matrix.msc3814.v1/dehydrated_device";

    /// Turns the device setting on in the test's settings file.
    async fn setting_on(ctx: &CoreCtx) {
        let store = ctx.settings().await.unwrap();
        store
            .set(&SettingLevel::Device, DEHYDRATED_DEVICES, json!(true))
            .unwrap();
    }

    /// Writes a setting through the settings handler, so the hook runs as in the app.
    async fn set_setting(ctx: &CoreCtx, level: SettingLevel, key: &str, value: serde_json::Value) {
        SettingsHandler::default()
            .handle(
                SettingsCmd::Set {
                    request: RequestId::next(),
                    key: key.to_owned(),
                    level,
                    value,
                },
                ctx,
            )
            .await;
    }

    /// Removes a setting through the settings handler, so the hook runs as in the app.
    async fn unset_setting(ctx: &CoreCtx, level: SettingLevel, key: &str) {
        SettingsHandler::default()
            .handle(
                SettingsCmd::Unset {
                    request: RequestId::next(),
                    key: key.to_owned(),
                    level,
                },
                ctx,
            )
            .await;
    }

    /// Answers the MSC3814 probe with `status` and `errcode`.
    async fn mock_probe(server: &MatrixMockServer, status: u16, errcode: &str) {
        Mock::given(method("GET"))
            .and(path(PROBE_PATH))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(json!({ "errcode": errcode, "error": "test" })),
            )
            .mount(server.server())
            .await;
    }

    /// The HTTP methods of the requests the server received on the dehydrated device endpoint.
    async fn dehydrated_methods(server: &MatrixMockServer) -> Vec<String> {
        server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|request| request.url.path().contains("dehydrated_device"))
            .map(|request| request.method.to_string())
            .collect()
    }

    /// Creates a recovery key in a context of its own, so the secret storage of `client` exists.
    /// The client needs its cross-signing set up first.
    async fn enable_recovery(client: &Client) -> String {
        client
            .encryption()
            .bootstrap_cross_signing(None)
            .await
            .unwrap();
        let setup_dir = tempfile::tempdir().unwrap();
        let (setup_ctx, mut setup_rx) = ctx_with_client(setup_dir.path(), Some(client.clone()));
        crate::crypto::recovery::enable(
            RequestId::next(),
            None,
            &crate::crypto::status::Nudge::default(),
            &setup_ctx,
        )
        .await;
        let key = recovery_key_of(&drain(&mut setup_rx)).unwrap_or_default();
        assert!(!key.is_empty(), "enable gave no key");
        key
    }

    /// Waits for `count` `Stopped` states and returns every event seen meanwhile.
    async fn until_stopped(
        rx: &mut tokio::sync::broadcast::Receiver<Event>,
        count: usize,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        let mut stopped = 0;
        await_event(rx, Duration::from_secs(10), |evt| {
            seen.push(evt.clone());
            if matches!(
                evt,
                Event::Crypto(CryptoEvt::Dehydration {
                    state: DehydrationState::Stopped
                })
            ) {
                stopped += 1;
            }
            stopped == count
        })
        .await;
        seen
    }

    fn stopped_event() -> Event {
        Event::Crypto(CryptoEvt::Dehydration {
            state: DehydrationState::Stopped,
        })
    }

    #[test]
    fn turns_off_only_for_the_device_key_set_to_not_true() {
        assert!(turns_off(DEHYDRATED_DEVICES, Some(&json!(false))));
        assert!(turns_off(DEHYDRATED_DEVICES, Some(&json!("yes"))));
        assert!(turns_off(DEHYDRATED_DEVICES, None));
        assert!(!turns_off(DEHYDRATED_DEVICES, Some(&json!(true))));
        assert!(!turns_off(
            "feature_exclude_insecure_devices",
            Some(&json!(false))
        ));
    }

    #[tokio::test]
    async fn start_does_nothing_when_setting_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));

        let state = start(
            &ctx,
            &client,
            SecretString("EsTc WDCD ABCD".to_owned()),
            new_ticket(&client),
        )
        .await;

        assert_eq!(state, None);
        assert!(dehydrated_methods(&server).await.is_empty());
        assert!(drain(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn start_reports_unsupported_when_server_lacks_msc3814() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_UNRECOGNIZED").await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        setting_on(&ctx).await;

        let state = start(
            &ctx,
            &client,
            SecretString("EsTc WDCD ABCD".to_owned()),
            new_ticket(&client),
        )
        .await;

        assert_eq!(state, Some(DehydrationState::Unsupported));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: DehydrationState::Unsupported,
            })]
        );
        assert_eq!(dehydrated_methods(&server).await, vec!["GET"]);
    }

    #[tokio::test]
    async fn start_reports_failed_when_probe_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 403, "M_FORBIDDEN").await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        setting_on(&ctx).await;

        let state = start(
            &ctx,
            &client,
            SecretString("EsTc WDCD ABCD".to_owned()),
            new_ticket(&client),
        )
        .await;

        assert_eq!(state, Some(DehydrationState::Failed));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: DehydrationState::Failed,
            })]
        );
    }

    #[tokio::test]
    async fn start_creates_one_device_after_key_entry_when_supported() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let key = enable_recovery(&client).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        server.mock_put_dehydrated_device().ok_echo().mount().await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        setting_on(&ctx).await;

        let state = start(&ctx, &client, SecretString(key), new_ticket(&client)).await;

        assert!(
            matches!(
                state,
                Some(DehydrationState::Started { device_id: Some(_) })
            ),
            "start gave {state:?}"
        );
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: state.clone().unwrap(),
            })]
        );
        let puts = dehydrated_methods(&server)
            .await
            .iter()
            .filter(|m| m.as_str() == "PUT")
            .count();
        assert_eq!(puts, 1);
    }

    #[tokio::test]
    async fn rehydration_failure_reports_failed() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let key = enable_recovery(&client).await;
        // The probe answers with a device once the first start has stored its pickle key.
        let has_device = Arc::new(AtomicBool::new(false));
        let answer = Arc::clone(&has_device);
        Mock::given(method("GET"))
            .and(path(PROBE_PATH))
            .respond_with(move |_: &Request| {
                if answer.load(Ordering::SeqCst) {
                    ResponseTemplate::new(200).set_body_json(json!({
                        "device_id": "OLD",
                        "device_data": { "algorithm": "m.dehydration.v2.unknown" },
                    }))
                } else {
                    ResponseTemplate::new(404)
                        .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "test" }))
                }
            })
            .mount(server.server())
            .await;
        server.mock_put_dehydrated_device().ok_echo().mount().await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("OLD"))
            .mount()
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        setting_on(&ctx).await;
        let first = start(
            &ctx,
            &client,
            SecretString(key.clone()),
            new_ticket(&client),
        )
        .await;
        assert!(
            matches!(first, Some(DehydrationState::Started { .. })),
            "{first:?}"
        );
        drain(&mut rx);

        has_device.store(true, Ordering::SeqCst);
        let second = start(&ctx, &client, SecretString(key), new_ticket(&client)).await;

        assert_eq!(second, Some(DehydrationState::Failed));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: DehydrationState::Failed,
            })]
        );
    }

    #[tokio::test]
    async fn turn_off_deletes_device_when_supported() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("DEVICE"))
            .mount()
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));

        let state = turn_off(&ctx, &client).await;

        assert_eq!(state, Some(DehydrationState::Stopped));
        assert_eq!(dehydrated_methods(&server).await, vec!["GET", "DELETE"]);
        assert_eq!(drain(&mut rx), vec![stopped_event()]);
    }

    #[tokio::test]
    async fn turn_off_reports_unsupported_without_delete() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_UNRECOGNIZED").await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));

        let state = turn_off(&ctx, &client).await;

        assert_eq!(state, Some(DehydrationState::Unsupported));
        assert_eq!(dehydrated_methods(&server).await, vec!["GET"]);
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: DehydrationState::Unsupported,
            })]
        );
    }

    #[tokio::test]
    async fn turn_off_skips_delete_when_turned_on_again() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        setting_on(&ctx).await;

        assert_eq!(turn_off(&ctx, &client).await, None);
        assert!(dehydrated_methods(&server).await.is_empty());
        assert!(drain(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn turn_off_reports_failed_when_delete_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        Mock::given(method("DELETE"))
            .and(path(PROBE_PATH))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "test" })),
            )
            .mount(server.server())
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));

        let state = turn_off(&ctx, &client).await;

        assert_eq!(state, Some(DehydrationState::Failed));
        assert_eq!(
            drain(&mut rx),
            vec![Event::Crypto(CryptoEvt::Dehydration {
                state: DehydrationState::Failed,
            })]
        );
    }

    #[tokio::test]
    async fn setting_turned_off_through_settings_deletes_device() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("DEVICE"))
            .mount()
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));

        set_setting(&ctx, SettingLevel::Device, DEHYDRATED_DEVICES, json!(false)).await;
        until_stopped(&mut rx, 1).await;

        assert_eq!(
            dehydrated_methods(&server)
                .await
                .iter()
                .filter(|m| m.as_str() == "DELETE")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn setting_unset_through_settings_deletes_device() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("DEVICE"))
            .mount()
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        set_setting(&ctx, SettingLevel::Device, DEHYDRATED_DEVICES, json!(true)).await;

        unset_setting(&ctx, SettingLevel::Device, DEHYDRATED_DEVICES).await;
        until_stopped(&mut rx, 1).await;

        assert_eq!(
            dehydrated_methods(&server)
                .await
                .iter()
                .filter(|m| m.as_str() == "DELETE")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn other_level_or_key_does_not_delete_device() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("DEVICE"))
            .mount()
            .await;
        let (ctx, _rx) = ctx_with_client(dir.path(), Some(client.clone()));

        set_setting(
            &ctx,
            SettingLevel::Account,
            DEHYDRATED_DEVICES,
            json!(false),
        )
        .await;
        set_setting(
            &ctx,
            SettingLevel::Device,
            crate::api::settings::EXCLUDE_INSECURE_DEVICES,
            json!(false),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(200)).await;

        assert!(dehydrated_methods(&server).await.is_empty());
    }

    #[tokio::test]
    async fn setting_off_during_start_ends_with_device_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (server, client, _data) = logged_in(AccountData::default()).await;
        let key = enable_recovery(&client).await;
        mock_probe(&server, 404, "M_NOT_FOUND").await;
        // The upload answers late, so the setting can change while the start runs.
        Mock::given(method("PUT"))
            .and(path(PROBE_PATH))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(500))
                    .set_body_json(json!({ "device_id": "DEVICE" })),
            )
            .mount(server.server())
            .await;
        server
            .mock_delete_dehydrated_device()
            .ok(device_id!("DEVICE"))
            .mount()
            .await;
        let (ctx, mut rx) = ctx_with_client(dir.path(), Some(client.clone()));
        set_setting(&ctx, SettingLevel::Device, DEHYDRATED_DEVICES, json!(true)).await;

        start_with_key(&ctx, client.clone(), SecretString(key));
        for _ in 0..500 {
            if dehydrated_methods(&server).await.iter().any(|m| m == "PUT") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        set_setting(&ctx, SettingLevel::Device, DEHYDRATED_DEVICES, json!(false)).await;
        let seen = until_stopped(&mut rx, 2).await;

        assert!(
            !seen.iter().any(|evt| matches!(
                evt,
                Event::Crypto(CryptoEvt::Dehydration {
                    state: DehydrationState::Started { .. }
                })
            )),
            "{seen:?}"
        );
        assert_eq!(
            dehydrated_methods(&server).await.last().map(String::as_str),
            Some("DELETE")
        );
    }
}
