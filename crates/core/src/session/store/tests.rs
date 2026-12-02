use tokio::sync::broadcast;

use super::*;
use crate::test_util::test_config;

fn ctx_in(dir: &Path) -> CoreCtx {
    let (events, _) = broadcast::channel(8);
    CoreCtx::new(test_config(dir), events)
}

#[tokio::test]
async fn client_builder_builds_with_exclude_insecure_on_and_off() {
    // matrix-sdk 0.19.1 exposes no getter for the encryption or sharing settings: this only
    // checks that the helper builds a client against a server, with either value.
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;

    for exclude_insecure in [false, true] {
        let client = client_builder(exclude_insecure, None)
            .homeserver_url(server.uri())
            .build()
            .await
            .unwrap();

        assert!(client.homeserver().as_str().starts_with(&server.uri()));
    }
}

#[tokio::test]
async fn client_builder_sends_requests_through_the_proxy() {
    // The homeserver name does not resolve, so the versions answer can only come through
    // the proxy, a mock server that receives the absolute URL.
    let proxy = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    proxy.mock_versions().ok().mount().await;

    let client = client_builder(false, Some(&proxy.uri()))
        .homeserver_url("http://homeserver.invalid")
        .build()
        .await
        .unwrap();

    client.server_versions().await.unwrap();
}

#[tokio::test]
async fn client_builder_ignores_an_unsupported_proxy() {
    // An ftp setting is logged and dropped: the client connects to the server directly.
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;

    for proxy in ["ftp://127.0.0.1:1", "   "] {
        let client = client_builder(false, Some(proxy))
            .homeserver_url(server.uri())
            .build()
            .await
            .unwrap();

        client.server_versions().await.unwrap();
    }
}

#[test]
fn check_proxy_accepts_http_https_and_socks() {
    for url in [
        "http://proxy.example.org:8080",
        "https://proxy.example.org",
        "http://user:secret@127.0.0.1:3128",
        "socks5://127.0.0.1:1080",
        "socks5h://user:secret@proxy.example.org:1080",
    ] {
        assert_eq!(check_proxy(url), Ok(()), "{url}");
    }
}

#[test]
fn check_proxy_refuses_other_schemes() {
    assert_eq!(
        check_proxy("ftp://proxy.example.org"),
        Err(ProxyError::Scheme("ftp".to_owned()))
    );
}

#[test]
fn check_proxy_refuses_text_that_is_not_a_url() {
    assert_eq!(check_proxy("not a url"), Err(ProxyError::Invalid));
    assert_eq!(check_proxy(""), Err(ProxyError::Invalid));
    assert_eq!(check_proxy("http://"), Err(ProxyError::Invalid));
}

/// A store directory with one file in it, under `data_dir/accounts/`.
async fn account_dir_with_file(data_dir: &Path, name: &str) -> PathBuf {
    let dir = data_dir.join(ACCOUNTS_DIR).join(name);
    tokio::fs::create_dir_all(&dir).await.unwrap();
    tokio::fs::write(dir.join("state.db"), b"keys")
        .await
        .unwrap();
    dir
}

/// Makes `dir` impossible to remove (unix only, a read-only subdirectory holding a file).
/// Returns the subdirectory, to make writable again before the temp dir is dropped.
#[cfg(unix)]
pub(in crate::session) fn lock_dir(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let locked = dir.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("file"), b"x").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    assert!(
        std::fs::remove_file(locked.join("file")).is_err(),
        "the tests need a non-root user"
    );
    locked
}

#[cfg(unix)]
pub(in crate::session) fn unlock_dir(locked: &Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The index store is opened by the build: its root directory exists afterwards.
#[cfg(feature = "search-index")]
#[tokio::test]
async fn build_client_opens_search_index_store() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    let user = "@alice:example.org";
    let account_dir = store_dir(&config.data_dir, user);
    let passphrase = new_passphrase();

    build_client(
        &server.uri(),
        &account_dir,
        &passphrase,
        false,
        &config,
        user,
    )
    .await
    .unwrap();

    assert!(config.data_dir.join("search").is_dir());
}

#[tokio::test]
async fn erase_dir_with_retry_removes_dir_and_accepts_missing_dir() {
    let dir = tempfile::tempdir().unwrap();
    let store = account_dir_with_file(dir.path(), "a").await;

    erase_dir_with_retry(&store, &[]).await.unwrap();
    assert!(!store.exists());
    erase_dir_with_retry(&store, &[]).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn erase_dir_with_retry_gives_up_after_the_backoff() {
    let dir = tempfile::tempdir().unwrap();
    let store = account_dir_with_file(dir.path(), "a").await;
    let locked = lock_dir(&store);

    let result = erase_dir_with_retry(&store, &[Duration::ZERO, Duration::ZERO]).await;

    assert!(result.is_err());
    assert!(store.exists());
    unlock_dir(&locked);
}

#[tokio::test(start_paused = true)]
async fn erase_pending_removes_marked_dirs_and_marker() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let store = account_dir_with_file(data, "a").await;
    write_pending_erase(data, std::slice::from_ref(&store))
        .await
        .unwrap();

    erase_pending(data).await;

    assert!(!store.exists());
    assert!(!data.join(PENDING_ERASE_FILE).exists());
}

#[tokio::test]
async fn erase_pending_keeps_the_store_of_an_open_account() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let shared = crate::shared::SharedStores::new(data);
    let store = store_dir(data, "@someone:example.org");
    tokio::fs::create_dir_all(&store).await.unwrap();
    write_pending_erase(data, std::slice::from_ref(&store))
        .await
        .unwrap();
    let open = shared.claim("@someone:example.org").unwrap();

    erase_pending(data).await;
    assert!(store.exists());
    assert_eq!(read_pending_erase(data).await.unwrap(), vec![store.clone()]);

    drop(open);
    erase_pending(data).await;
    assert!(!store.exists());
    assert!(!data.join(PENDING_ERASE_FILE).exists());
}

#[tokio::test(start_paused = true)]
async fn erase_pending_ignores_paths_outside_accounts_dir() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let outside = dir.path().join("elsewhere");
    tokio::fs::create_dir_all(&outside).await.unwrap();
    let escape = data.join(ACCOUNTS_DIR).join("..").join("elsewhere");
    write_pending_erase(data, &[outside.clone(), escape])
        .await
        .unwrap();

    erase_pending(data).await;

    assert!(outside.exists());
    assert!(!data.join(PENDING_ERASE_FILE).exists());
}

#[tokio::test(start_paused = true)]
async fn erase_pending_never_erases_the_data_dir_through_dot_entries() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let store = account_dir_with_file(data, "a").await;
    let sibling = data.join("settings.json");
    tokio::fs::write(&sibling, b"{}").await.unwrap();
    let parent_of_accounts = data.join(ACCOUNTS_DIR).join("..");
    let accounts_itself = data.join(ACCOUNTS_DIR).join(".");
    write_pending_erase(data, &[parent_of_accounts, accounts_itself])
        .await
        .unwrap();

    erase_pending(data).await;

    assert!(data.is_dir());
    assert!(sibling.exists());
    assert!(store.exists());
    assert!(!data.join(PENDING_ERASE_FILE).exists());
}

#[tokio::test]
async fn forget_pending_erase_drops_only_that_dir() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let live = data.join(ACCOUNTS_DIR).join("a");
    let other = data.join(ACCOUNTS_DIR).join("b");
    record_pending_erase(data, &live).await.unwrap();
    record_pending_erase(data, &other).await.unwrap();

    forget_pending_erase(data, &live).await.unwrap();

    assert_eq!(read_pending_erase(data).await.unwrap(), vec![other]);
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn erase_pending_keeps_dirs_it_cannot_remove() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let store = account_dir_with_file(data, "a").await;
    let locked = lock_dir(&store);
    write_pending_erase(data, std::slice::from_ref(&store))
        .await
        .unwrap();

    erase_pending(data).await;

    assert!(store.exists());
    assert_eq!(read_pending_erase(data).await.unwrap(), vec![store.clone()]);
    unlock_dir(&locked);
}

#[tokio::test(start_paused = true)]
async fn erase_pending_removes_corrupt_marker() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    tokio::fs::write(data.join(PENDING_ERASE_FILE), b"[ not json")
        .await
        .unwrap();

    erase_pending(data).await;

    assert!(!data.join(PENDING_ERASE_FILE).exists());
}

#[tokio::test]
async fn record_pending_erase_keeps_earlier_entries_once() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let first = data.join(ACCOUNTS_DIR).join("a");
    let second = data.join(ACCOUNTS_DIR).join("b");

    record_pending_erase(data, &first).await.unwrap();
    record_pending_erase(data, &second).await.unwrap();
    record_pending_erase(data, &first).await.unwrap();

    assert_eq!(read_pending_erase(data).await.unwrap(), vec![first, second]);
}

fn sample(user_id: &str) -> SavedSession {
    SavedSession {
        user_id: user_id.to_owned(),
        device_id: "DEVICE".to_owned(),
        homeserver_url: "https://example.org/".to_owned(),
        access_token: "access-secret".to_owned(),
        refresh_token: Some("refresh-secret".to_owned()),
        oauth_client_id: None,
    }
}

#[tokio::test]
async fn load_all_returns_saved_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());
    let alice = sample("@alice:example.org");
    let bob = sample("@bob:example.org");
    save(&ctx, &alice, "pass-a").await.unwrap();
    save(&ctx, &bob, "pass-b").await.unwrap();

    let mut accounts = load_all(&ctx).await.unwrap();
    accounts.sort_by(|a, b| a.0.user_id.cmp(&b.0.user_id));

    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].0, alice);
    assert_eq!(accounts[0].1, "pass-a");
    assert_eq!(
        accounts[0].2,
        store_dir(&ctx.config().data_dir, "@alice:example.org")
    );
    assert_eq!(accounts[1].0, bob);
    assert_eq!(accounts[1].1, "pass-b");
}

#[tokio::test]
async fn load_all_is_empty_without_index() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());

    assert!(load_all(&ctx).await.unwrap().is_empty());
}

#[tokio::test]
async fn erase_removes_keyring_index_and_store_dir() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());
    let user = "@alice:example.org";
    save(&ctx, &sample(user), "pass").await.unwrap();
    let dir_of_store = store_dir(&ctx.config().data_dir, user);
    tokio::fs::create_dir_all(&dir_of_store).await.unwrap();

    erase(&ctx, user).await.unwrap();

    assert_eq!(ctx.secrets().get(&session_secret(user)).unwrap(), None);
    assert_eq!(ctx.secrets().get(&passphrase_secret(user)).unwrap(), None);
    assert!(load_all(&ctx).await.unwrap().is_empty());
    assert!(!dir_of_store.exists());
}

#[tokio::test]
async fn erase_of_unknown_account_is_ok() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());

    assert!(erase(&ctx, "@nobody:example.org").await.is_ok());
}

#[tokio::test]
async fn corrupt_index_is_treated_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());
    let data_dir = &ctx.config().data_dir;
    tokio::fs::create_dir_all(data_dir).await.unwrap();
    tokio::fs::write(data_dir.join(INDEX_FILE), b"{ not json")
        .await
        .unwrap();
    assert!(load_all(&ctx).await.unwrap().is_empty());

    save(&ctx, &sample("@alice:example.org"), "pass")
        .await
        .unwrap();

    let accounts = load_all(&ctx).await.unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].0.user_id, "@alice:example.org");
}

#[tokio::test]
async fn load_all_skips_corrupt_session_entry() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx_in(dir.path());
    save(&ctx, &sample("@alice:example.org"), "pass-a")
        .await
        .unwrap();
    save(&ctx, &sample("@bob:example.org"), "pass-b")
        .await
        .unwrap();
    ctx.secrets()
        .set(&session_secret("@alice:example.org"), "{ not json")
        .unwrap();

    let accounts = load_all(&ctx).await.unwrap();

    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].0.user_id, "@bob:example.org");
}

#[test]
fn debug_of_saved_session_hides_tokens() {
    let debug = format!("{:?}", sample("@alice:example.org"));

    assert!(!debug.contains("access-secret"), "{debug}");
    assert!(!debug.contains("refresh-secret"), "{debug}");
    assert!(debug.contains("@alice:example.org"), "{debug}");
}

#[test]
fn new_passphrase_is_48_alphanumeric_and_random() {
    let first = new_passphrase();
    let second = new_passphrase();

    assert_eq!(first.len(), 2 * PASSPHRASE_HALF);
    assert!(first.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_ne!(first, second);
}

#[test]
fn store_dir_is_hex_of_user_id() {
    let dir = store_dir(Path::new("data"), "@a:b");

    assert_eq!(dir, Path::new("data").join("accounts").join("40613a62"));
}

#[tokio::test]
async fn saved_from_client_maps_oauth_session() {
    use matrix_sdk::SessionTokens;
    use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};

    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = client_builder(false, None)
        .homeserver_url(server.uri())
        .build()
        .await
        .unwrap();
    let session = OAuthSession {
        client_id: ClientId::new("client-1".to_owned()),
        user: UserSession {
            meta: matrix_sdk_base::SessionMeta {
                user_id: "@alice:example.org".try_into().unwrap(),
                device_id: "DEV1".into(),
            },
            tokens: SessionTokens {
                access_token: "access-secret".to_owned(),
                refresh_token: Some("refresh-secret".to_owned()),
            },
        },
    };
    client
        .restore_session(AuthSession::OAuth(Box::new(session)))
        .await
        .unwrap();

    let saved = saved_from_client(&client).unwrap();

    assert_eq!(saved.user_id, "@alice:example.org");
    assert_eq!(saved.device_id, "DEV1");
    assert_eq!(saved.access_token, "access-secret");
    assert_eq!(saved.refresh_token.as_deref(), Some("refresh-secret"));
    assert_eq!(saved.oauth_client_id.as_deref(), Some("client-1"));
}

/// Saves `SAVES` accounts from one core, as a login does, without the store directories.
async fn save_all(ctx: CoreCtx, prefix: &'static str) {
    const SAVES: usize = 20;
    for i in 0..SAVES {
        let user_id = format!("@{prefix}{i}:example.org");
        save(&ctx, &sample(&user_id), "pass").await.unwrap();
    }
}

/// Two cores of one process (same data dir, shared stores) save at once: every index entry
/// survives, since each read-modify-write of the index holds the account files lock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_cores_saving_concurrently_keep_both_index_entries() {
    let dir = tempfile::tempdir().unwrap();
    let first = ctx_in(dir.path());
    let (events, _) = broadcast::channel(8);
    let second = CoreCtx::new(
        CoreConfig {
            shared: first.config().shared.clone(),
            ..test_config(dir.path())
        },
        events,
    );

    let alice = tokio::spawn(save_all(first.clone(), "alice"));
    let bob = tokio::spawn(save_all(second, "bob"));
    alice.await.unwrap();
    bob.await.unwrap();

    let mut ids = saved_accounts(&dir.path().join("data"));
    ids.sort();
    let mut want: Vec<String> = (0..20)
        .flat_map(|i| {
            [
                format!("@alice{i}:example.org"),
                format!("@bob{i}:example.org"),
            ]
        })
        .collect();
    want.sort();
    assert_eq!(ids, want);
}
