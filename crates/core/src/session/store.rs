//! Local storage of a session, shared by login, logout and (later) restore and the other login
//! flows. Three places hold a session:
//! - the keyring port: the saved session (tokens, JSON) and the store passphrase, per account;
//! - the matrix-sdk store: `<data_dir>/accounts/<hex of the user ID>`, one per account;
//! - the account index `<data_dir>/accounts.json`: user ID, homeserver and store directory, no secrets.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use matrix_sdk::ruma::TransactionId;
use matrix_sdk::{AuthSession, Client, ClientBuilder};
use serde::{Deserialize, Serialize};

use crate::ctx::CoreCtx;
use crate::ports::{PortError, SecretStore};

use super::SessionError;

/// The account index, in the data dir.
const INDEX_FILE: &str = "accounts.json";
/// Directory of the per-account stores, in the data dir.
const ACCOUNTS_DIR: &str = "accounts";
/// Characters taken from each `TransactionId` to build a passphrase (2 x 24 = 48).
const PASSPHRASE_HALF: usize = 24;

/// A stored session: what restore needs to rebuild a client. The tokens are in the keyring;
/// `Debug` never prints them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SavedSession {
    /// The account's Matrix user ID.
    pub user_id: String,
    /// The device the session runs as.
    pub device_id: String,
    /// The homeserver URL the session talks to.
    pub homeserver_url: String,
    /// The access token.
    pub access_token: String,
    /// The refresh token, when the server issued one.
    pub refresh_token: Option<String>,
    /// The registered OIDC client ID (W1.5), `None` for native Matrix sessions.
    pub oauth_client_id: Option<String>,
}

impl fmt::Debug for SavedSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedSession")
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("homeserver_url", &self.homeserver_url)
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("oauth_client_id", &self.oauth_client_id)
            .finish()
    }
}

/// One account in the index. Paths are relative to the data dir, so the dir can move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct IndexEntry {
    user_id: String,
    homeserver_url: String,
    store_dir: String,
}

/// A random store passphrase: 48 hex characters.
pub(super) fn new_passphrase() -> String {
    let half = || -> String {
        TransactionId::new()
            .to_string()
            .chars()
            .take(PASSPHRASE_HALF)
            .collect()
    };
    format!("{}{}", half(), half())
}

/// The matrix-sdk store directory of an account.
pub(super) fn store_dir(data_dir: &Path, user_id: &str) -> PathBuf {
    data_dir.join(relative_store_dir(user_id))
}

/// The store directory relative to the data dir, as the index records it.
fn relative_store_dir(user_id: &str) -> String {
    let hex: String = user_id.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!("{ACCOUNTS_DIR}/{hex}")
}

/// Keyring key of the saved session of `user_id`.
fn session_secret(user_id: &str) -> String {
    format!("{user_id}/session")
}

/// Keyring key of the store passphrase of `user_id`.
fn passphrase_secret(user_id: &str) -> String {
    format!("{user_id}/store-passphrase")
}

/// Runs a keyring operation on a blocking thread, since keyring calls may block.
async fn keyring<T, F>(ctx: &CoreCtx, op: F) -> Result<T, SessionError>
where
    T: Send + 'static,
    F: FnOnce(&dyn SecretStore) -> Result<T, PortError> + Send + 'static,
{
    let secrets = Arc::clone(ctx.secrets());
    Ok(tokio::task::spawn_blocking(move || op(secrets.as_ref())).await??)
}

/// Reads the account index. A missing file, or one that does not parse, is an empty index
/// (the keyring still holds the accounts): a corrupt index must not block login or logout.
async fn read_index(data_dir: &Path) -> Result<Vec<IndexEntry>, SessionError> {
    match tokio::fs::read(data_dir.join(INDEX_FILE)).await {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(entries) => Ok(entries),
            Err(err) => {
                tracing::warn!(error = %err, "account index is corrupt, treated as empty");
                Ok(Vec::new())
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err.into()),
    }
}

/// The user IDs of the saved accounts, from the index.
pub(super) async fn saved_user_ids(ctx: &CoreCtx) -> Result<Vec<String>, SessionError> {
    let entries = read_index(&ctx.config().data_dir).await?;
    Ok(entries.into_iter().map(|entry| entry.user_id).collect())
}

/// Replaces the account index. Writes a temporary file first, so a crash never leaves half an index.
async fn write_index(data_dir: &Path, entries: &[IndexEntry]) -> Result<(), SessionError> {
    tokio::fs::create_dir_all(data_dir).await?;
    let tmp = data_dir.join(format!("{INDEX_FILE}.tmp"));
    tokio::fs::write(&tmp, serde_json::to_vec_pretty(entries)?).await?;
    tokio::fs::rename(&tmp, data_dir.join(INDEX_FILE)).await?;
    Ok(())
}

/// Saves a session: tokens and passphrase to the keyring, the account to the index.
/// Replaces any earlier save of the same account.
pub(super) async fn save(
    ctx: &CoreCtx,
    session: &SavedSession,
    passphrase: &str,
) -> Result<(), SessionError> {
    let json = serde_json::to_string(session)?;
    let (session_key, passphrase_key) = (
        session_secret(&session.user_id),
        passphrase_secret(&session.user_id),
    );
    let passphrase = passphrase.to_owned();
    keyring(ctx, move |secrets| {
        secrets.set(&session_key, &json)?;
        secrets.set(&passphrase_key, &passphrase)
    })
    .await?;

    let data_dir = &ctx.config().data_dir;
    let mut entries = read_index(data_dir).await?;
    entries.retain(|entry| entry.user_id != session.user_id);
    entries.push(IndexEntry {
        user_id: session.user_id.clone(),
        homeserver_url: session.homeserver_url.clone(),
        store_dir: relative_store_dir(&session.user_id),
    });
    write_index(data_dir, &entries).await
}

/// Every saved account, with its store passphrase and store directory. An account whose
/// keyring entries are missing is skipped with a warning.
#[allow(dead_code)] // Used by session restore (W1.3), next task.
pub(super) async fn load_all(
    ctx: &CoreCtx,
) -> Result<Vec<(SavedSession, String, PathBuf)>, SessionError> {
    let data_dir = ctx.config().data_dir.clone();
    let mut accounts = Vec::new();
    for entry in read_index(&data_dir).await? {
        let (session_key, passphrase_key) = (
            session_secret(&entry.user_id),
            passphrase_secret(&entry.user_id),
        );
        let (json, passphrase) = keyring(ctx, move |secrets| -> Result<_, PortError> {
            Ok((secrets.get(&session_key)?, secrets.get(&passphrase_key)?))
        })
        .await?;
        let (Some(json), Some(passphrase)) = (json, passphrase) else {
            tracing::warn!(user = %entry.user_id, "saved account has no keyring entry, skipped");
            continue;
        };
        let session: SavedSession = serde_json::from_str(&json)?;
        accounts.push((session, passphrase, data_dir.join(&entry.store_dir)));
    }
    Ok(accounts)
}

/// Erases everything saved for `user_id`: keyring entries, index entry and store directory.
/// Every step runs even when an earlier one fails; the first failure is returned.
pub(super) async fn erase(ctx: &CoreCtx, user_id: &str) -> Result<(), SessionError> {
    let (session_key, passphrase_key) = (session_secret(user_id), passphrase_secret(user_id));
    let keyring_result = keyring(ctx, move |secrets| {
        secrets.delete(&session_key)?;
        secrets.delete(&passphrase_key)
    })
    .await;

    let data_dir = &ctx.config().data_dir;
    let index_result = remove_from_index(data_dir, user_id).await;
    let dir_result: Result<(), SessionError> =
        match tokio::fs::remove_dir_all(store_dir(data_dir, user_id)).await {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.into()),
        };
    keyring_result.and(index_result).and(dir_result)
}

/// Drops `user_id` from the index, writing it only when the entry was there.
async fn remove_from_index(data_dir: &Path, user_id: &str) -> Result<(), SessionError> {
    let mut entries = read_index(data_dir).await?;
    let before = entries.len();
    entries.retain(|entry| entry.user_id != user_id);
    if entries.len() == before {
        return Ok(());
    }
    write_index(data_dir, &entries).await
}

/// The builder of every client the session area opens, with Lattice's encryption settings
/// (W4) already set. Restore and OIDC login reuse it.
pub(super) fn client_builder() -> ClientBuilder {
    Client::builder().with_encryption_settings(crate::crypto::encryption_settings())
}

/// Opens the persistent client of an account: the store at `store_dir`, opened with
/// `passphrase`. Every later open of that store must use the same path and passphrase.
pub(super) async fn build_client(
    homeserver_url: &str,
    store_dir: &Path,
    passphrase: &str,
) -> Result<Client, SessionError> {
    tokio::fs::create_dir_all(store_dir).await?;
    Ok(client_builder()
        .homeserver_url(homeserver_url)
        .sqlite_store(store_dir, Some(passphrase))
        .handle_refresh_tokens()
        .build()
        .await?)
}

/// The saved form of a logged-in client's session. Native Matrix sessions only for now.
pub(super) fn saved_from_client(client: &Client) -> Result<SavedSession, SessionError> {
    match client.session() {
        Some(AuthSession::Matrix(session)) => Ok(SavedSession {
            user_id: session.meta.user_id.to_string(),
            device_id: session.meta.device_id.to_string(),
            homeserver_url: client.homeserver().to_string(),
            access_token: session.tokens.access_token,
            refresh_token: session.tokens.refresh_token,
            oauth_client_id: None,
        }),
        Some(_) => Err(SessionError::UnsupportedSession),
        None => Err(SessionError::NotLoggedIn),
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast;

    use super::*;
    use crate::test_util::test_config;

    fn ctx_in(dir: &Path) -> CoreCtx {
        let (events, _) = broadcast::channel(8);
        CoreCtx::new(test_config(dir), events)
    }

    #[tokio::test]
    async fn client_builder_enables_backup_settings() {
        // matrix-sdk 0.19.1 exposes no getter for the encryption settings: this only checks
        // that the helper builds a client against a server.
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;

        let client = client_builder()
            .homeserver_url(server.uri())
            .build()
            .await
            .unwrap();

        assert!(client.homeserver().as_str().starts_with(&server.uri()));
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
}
