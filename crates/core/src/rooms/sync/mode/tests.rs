//! Tests for sync mode detection.

use std::sync::OnceLock;

use matrix_sdk::test_utils::mocks::MatrixMockServer;

use super::*;

/// A mock server whose `/versions` advertises the simplified sliding sync
/// feature as `feature` (`None`: not advertised at all), and a client on it.
async fn versions_client(feature: Option<bool>) -> (MatrixMockServer, Client) {
    let server = MatrixMockServer::new().await;
    let mut versions = server.mock_versions();
    if let Some(supported) = feature {
        versions = versions.with_feature("org.matrix.simplified_msc3575", supported);
    }
    versions.ok().mount().await;
    let client = server.client_builder().build().await;
    (server, client)
}

/// Seeds the saved mode in the client's state store.
async fn seed_saved(client: &Client, mode: &str) {
    client
        .state_store()
        .set_custom_value(SAVED_KEY, mode.as_bytes().to_vec())
        .await
        .unwrap();
}

/// The raw saved mode in the client's state store.
async fn read_saved(client: &Client) -> Option<Vec<u8>> {
    client
        .state_store()
        .get_custom_value(SAVED_KEY)
        .await
        .unwrap()
}

#[test]
fn parse_mode_accepts_sliding_and_classic_only() {
    assert_eq!(parse_mode("sliding"), Some(SyncMode::Sliding));
    assert_eq!(parse_mode("classic"), Some(SyncMode::Classic));
    assert_eq!(parse_mode(" Classic "), Some(SyncMode::Classic));
    assert_eq!(parse_mode("SLIDING"), Some(SyncMode::Sliding));
    assert_eq!(parse_mode("cLaSsIc"), Some(SyncMode::Classic));
    assert_eq!(parse_mode(""), None);
    assert_eq!(parse_mode("bogus"), None);
    assert_eq!(parse_mode("sliding-sync"), None);
}

#[tokio::test]
async fn detection_with_msc4186_feature_is_sliding() {
    let (_server, client) = versions_client(Some(true)).await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Sliding);
    assert!(!detected.start_without_token);
}

#[tokio::test]
async fn detection_without_the_feature_is_classic() {
    let (_server, client) = versions_client(None).await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Classic);
    assert!(detected.start_without_token);
}

#[tokio::test]
async fn feature_advertised_false_is_classic() {
    let (_server, client) = versions_client(Some(false)).await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Classic);
}

#[tokio::test]
async fn env_override_wins_over_the_server_feature() {
    let (_server, client) = versions_client(Some(true)).await;
    let detected = detect_with(&client, Some(SyncMode::Classic)).await;
    assert_eq!(detected.mode, SyncMode::Classic);

    let (_server, client) = versions_client(None).await;
    let detected = detect_with(&client, Some(SyncMode::Sliding)).await;
    assert_eq!(detected.mode, SyncMode::Sliding);
}

/// Serializes the env mutation in [`env_var_override_is_read_from_the_environment`]
/// against itself.
static ENV_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

#[tokio::test]
#[allow(unsafe_code)]
async fn env_var_override_is_read_from_the_environment() {
    let (_server, client) = versions_client(Some(true)).await;
    let _guard = ENV_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;

    // SAFETY: `_guard` is held for the whole set/read/remove window, so no other
    // test in this module mutates the variable concurrently (the other detection
    // tests pass the override to `detect_with` instead). The window is only the
    // synchronous `env_override` read — `detect` is `detect_with` over exactly
    // this read, covered by injection above — so a parallel test calling
    // `detect` can only observe the override in this brief instant.
    unsafe { std::env::set_var(ENV_VAR, "classic") };
    let read = env_override();
    // SAFETY: same held `_guard` as for the `set_var` above.
    unsafe { std::env::remove_var(ENV_VAR) };

    assert_eq!(read, Some(SyncMode::Classic));
    let detected = detect_with(&client, read).await;
    assert_eq!(detected.mode, SyncMode::Classic);
}

#[tokio::test]
async fn unreadable_versions_and_no_saved_mode_is_sliding() {
    let (server, client) = versions_client(Some(true)).await;
    client.reset_supported_versions().await.unwrap();
    server.server().reset().await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Sliding);
    assert!(!detected.start_without_token);
}

#[tokio::test]
async fn unreadable_versions_falls_back_to_the_saved_mode() {
    let (server, client) = versions_client(Some(true)).await;
    client.reset_supported_versions().await.unwrap();
    server.server().reset().await;
    seed_saved(&client, "classic").await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Classic);
    assert!(!detected.start_without_token);
}

#[tokio::test]
async fn cached_versions_win_over_the_saved_mode() {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    // No pre-cached versions: `supported_versions` must fetch the SSS ones.
    let client = server.client_builder().no_server_versions().build().await;
    client.supported_versions().await.unwrap();

    server.server().reset().await;
    seed_saved(&client, "classic").await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Sliding);
    assert!(!detected.start_without_token);
}

#[tokio::test]
async fn switch_to_classic_starts_without_a_token() {
    let (_server, client) = versions_client(None).await;
    seed_saved(&client, "sliding").await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Classic);
    assert!(detected.start_without_token);
}

#[tokio::test]
async fn detected_mode_is_saved() {
    let (_server, client) = versions_client(None).await;

    let detected = detect_with(&client, None).await;

    assert_eq!(detected.mode, SyncMode::Classic);
    assert_eq!(read_saved(&client).await, Some(b"classic".to_vec()));
}
