//! Local storage of a session, shared by login, logout and (later) restore and the other login
//! flows. Three places hold a session:
//! - the keyring port: the saved session (tokens, JSON) and the store passphrase, per account;
//! - the matrix-sdk store: `<data_dir>/accounts/<hex of the user ID>`, one per account;
//! - the account index `<data_dir>/accounts.json`: user ID, homeserver and store directory, no secrets.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::TransactionId;
use matrix_sdk::{AuthSession, Client, ClientBuilder, SqliteStoreConfig, ThreadingSupport};
use serde::{Deserialize, Serialize};

use crate::api::settings::{ProxyError, check_proxy_url};
use crate::ctx::CoreCtx;
use crate::ports::{CoreConfig, PortError, SecretStore};

use super::SessionError;

#[cfg(feature = "search-index")]
use matrix_sdk::search_index::SearchIndexStoreKind;

/// The account index, in the data dir.
const INDEX_FILE: &str = "accounts.json";
/// Directory of the per-account stores, in the data dir.
const ACCOUNTS_DIR: &str = "accounts";
/// Marker of store directories that could not be erased at logout, in the data dir.
const PENDING_ERASE_FILE: &str = "pending_erase.json";
/// Delays before each retry of a failed directory erase (5 attempts in all).
pub(super) const ERASE_BACKOFF: &[Duration] = &[
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
];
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
    format!("{ACCOUNTS_DIR}/{}", store_dir_name(user_id))
}

/// The name of the store directory of `user_id` under `accounts/`: its user ID in hex.
pub(crate) fn store_dir_name(user_id: &str) -> String {
    user_id.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// The directory of the account `user_id` under `data_dir`: its matrix store and its own files.
pub(crate) fn account_dir(data_dir: &Path, user_id: &str) -> PathBuf {
    data_dir.join(ACCOUNTS_DIR).join(store_dir_name(user_id))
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
/// The caller holds the account files lock (see `shared::lock_account_files`) around its read.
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
    let _files = crate::shared::lock_account_files(data_dir).await;
    let mut entries = read_index(data_dir).await?;
    entries.retain(|entry| entry.user_id != session.user_id);
    entries.push(IndexEntry {
        user_id: session.user_id.clone(),
        homeserver_url: session.homeserver_url.clone(),
        store_dir: relative_store_dir(&session.user_id),
    });
    write_index(data_dir, &entries).await
}

/// The saved session of `user_id` from the keyring, `None` when nothing is saved.
pub(super) async fn read_session(
    ctx: &CoreCtx,
    user_id: &str,
) -> Result<Option<SavedSession>, SessionError> {
    let key = session_secret(user_id);
    match keyring(ctx, move |secrets| secrets.get(&key)).await? {
        Some(json) => Ok(Some(serde_json::from_str(&json)?)),
        None => Ok(None),
    }
}

/// Replaces the saved session of its account in the keyring: the tokens only. The passphrase
/// and the index entry are left as they are.
pub(super) async fn update_session(
    ctx: &CoreCtx,
    session: &SavedSession,
) -> Result<(), SessionError> {
    let json = serde_json::to_string(session)?;
    let key = session_secret(&session.user_id);
    keyring(ctx, move |secrets| secrets.set(&key, &json)).await
}

/// A saved account with its store passphrase and store directory.
pub(super) type Loaded = (SavedSession, String, PathBuf);

/// Every saved account, with its store passphrase and store directory. An account whose
/// keyring entries are missing, or whose saved session does not parse, is skipped with a warning.
pub(super) async fn load_all(ctx: &CoreCtx) -> Result<Vec<Loaded>, SessionError> {
    let mut accounts = Vec::new();
    for entry in read_index(&ctx.config().data_dir).await? {
        accounts.extend(load_entry(ctx, &entry).await?);
    }
    Ok(accounts)
}

/// The saved account `user_id`, read as [`load_all`] reads each one: its index entry and its two
/// keyring keys only. `None` when it is not in the index or its keyring entries are unusable.
pub(super) async fn load_one(ctx: &CoreCtx, user_id: &str) -> Result<Option<Loaded>, SessionError> {
    match read_index(&ctx.config().data_dir)
        .await?
        .into_iter()
        .find(|entry| entry.user_id == user_id)
    {
        Some(entry) => load_entry(ctx, &entry).await,
        None => Ok(None),
    }
}

/// Reads one index entry's session and passphrase from the keyring. `None` (with a warning) when
/// the keyring entries are missing or the saved session does not parse.
async fn load_entry(ctx: &CoreCtx, entry: &IndexEntry) -> Result<Option<Loaded>, SessionError> {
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
        return Ok(None);
    };
    let session: SavedSession = match serde_json::from_str(&json) {
        Ok(session) => session,
        Err(err) => {
            tracing::warn!(user = %entry.user_id, error = %err, "saved session is corrupt, skipped");
            return Ok(None);
        }
    };
    Ok(Some((
        session,
        passphrase,
        ctx.config().data_dir.join(&entry.store_dir),
    )))
}

/// The user IDs of the accounts in the account index, without the keyring (for `app`, before any
/// core starts). A missing or unreadable index lists nothing.
pub fn saved_accounts(data_dir: &Path) -> Vec<String> {
    match std::fs::read(data_dir.join(INDEX_FILE)) {
        Ok(bytes) => match serde_json::from_slice::<Vec<IndexEntry>>(&bytes) {
            Ok(entries) => entries.into_iter().map(|entry| entry.user_id).collect(),
            Err(err) => {
                tracing::warn!(error = %err, "account index is corrupt, treated as empty");
                Vec::new()
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => {
            tracing::warn!(error = %err, "reading the account index failed");
            Vec::new()
        }
    }
}

/// Erases everything saved for `user_id`: keyring entries, index entry and store directory.
/// Every step runs even when an earlier one fails; the first failure is returned.
pub(super) async fn erase(ctx: &CoreCtx, user_id: &str) -> Result<(), SessionError> {
    let dir_result = erase_store_dir(ctx, user_id).await;
    erase_entries(ctx, user_id).await.and(dir_result)
}

/// Erases the local data of a logged-out account. Keyring and index entries are always
/// removed. A store directory that still cannot be removed after the retries is recorded in
/// the pending-erase marker, so the logout goes on and [`erase_pending`] retries it later.
pub(super) async fn erase_at_logout(
    ctx: &CoreCtx,
    user_id: &str,
    backoff: &[Duration],
) -> Result<(), SessionError> {
    let entries_result = erase_entries(ctx, user_id).await;
    let data_dir = &ctx.config().data_dir;
    let dir = store_dir(data_dir, user_id);
    if let Err(err) = erase_dir_with_retry(&dir, backoff).await {
        tracing::warn!(error = %err, dir = %dir.display(), "store directory not erased, marked for the next start");
        if let Err(err) = record_pending_erase(data_dir, &dir).await {
            tracing::warn!(error = %err, "writing the pending-erase marker failed");
        }
    }
    entries_result
}

/// Removes the keyring entries and the index entry of `user_id`. Both steps run.
async fn erase_entries(ctx: &CoreCtx, user_id: &str) -> Result<(), SessionError> {
    let (session_key, passphrase_key) = (session_secret(user_id), passphrase_secret(user_id));
    let keyring_result = keyring(ctx, move |secrets| {
        secrets.delete(&session_key)?;
        secrets.delete(&passphrase_key)
    })
    .await;
    let index_result = remove_from_index(&ctx.config().data_dir, user_id).await;
    keyring_result.and(index_result)
}

/// Removes the store directory of `user_id`, with retries.
async fn erase_store_dir(ctx: &CoreCtx, user_id: &str) -> Result<(), SessionError> {
    let dir = store_dir(&ctx.config().data_dir, user_id);
    erase_dir_with_retry(&dir, ERASE_BACKOFF)
        .await
        .map_err(SessionError::from)
}

/// Removes a directory tree. A failure (on Windows, a file handle still open) is retried after
/// each delay of `backoff`; a directory that is already gone counts as erased.
pub(super) async fn erase_dir_with_retry(dir: &Path, backoff: &[Duration]) -> io::Result<()> {
    let mut delays = backoff.iter();
    loop {
        match tokio::fs::remove_dir_all(dir).await {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => match delays.next() {
                Some(delay) => tokio::time::sleep(*delay).await,
                None => return Err(err),
            },
        }
    }
}

/// Erases the store directories listed in the pending-erase marker and drops them from the marker.
/// A directory that still fails, or whose account is open in this process, stays listed. A corrupt
/// marker is removed. Only directories directly under `<data_dir>/accounts/` are erased; other
/// paths are dropped from the marker with a warning. Called before any store is opened (login,
/// restore).
pub async fn erase_pending(data_dir: &Path) {
    // The marker is read under the file lock, and the erases run without it: their backoff sleeps
    // must not hold up the other cores.
    let dirs = {
        let _files = crate::shared::lock_account_files(data_dir).await;
        match read_pending_erase(data_dir).await {
            Ok(dirs) => dirs,
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                tracing::warn!(error = %err, "pending-erase marker is corrupt, removed");
                if let Err(err) = write_pending_erase(data_dir, &[]).await {
                    tracing::warn!(error = %err, "removing the pending-erase marker failed");
                }
                return;
            }
            Err(err) => {
                tracing::warn!(error = %err, "reading the pending-erase marker failed");
                return;
            }
        }
    };

    let accounts_dir = data_dir.join(ACCOUNTS_DIR);
    let mut dropped = Vec::new();
    for dir in dirs {
        if !is_account_store_dir(&accounts_dir, &dir).await {
            tracing::warn!(path = %dir.display(), "pending erase outside the accounts dir, ignored");
            dropped.push(dir);
            continue;
        }
        // Marked as erasing: a claim of its account is refused until the erase is over.
        let Some(_erasing) = crate::shared::begin_erase(data_dir, &dir) else {
            tracing::warn!(path = %dir.display(), "account open in this process, its store is kept");
            continue;
        };
        match erase_dir_with_retry(&dir, ERASE_BACKOFF).await {
            Ok(()) => dropped.push(dir),
            Err(err) => {
                tracing::warn!(error = %err, path = %dir.display(), "pending erase failed, kept for the next start");
            }
        }
    }
    if dropped.is_empty() {
        return;
    }
    // Only the dropped entries leave the marker: an entry recorded meanwhile by another core stays.
    let _files = crate::shared::lock_account_files(data_dir).await;
    match read_pending_for_rewrite(data_dir).await {
        Ok(mut current) => {
            current.retain(|dir| !dropped.contains(dir));
            if let Err(err) = write_pending_erase(data_dir, &current).await {
                tracing::warn!(error = %err, "rewriting the pending-erase marker failed");
            }
        }
        Err(err) => tracing::warn!(error = %err, "reading the pending-erase marker failed"),
    }
}

/// Reads the pending-erase marker. A missing marker is an empty list; a marker that does not
/// parse fails with `InvalidData`.
async fn read_pending_erase(data_dir: &Path) -> io::Result<Vec<PathBuf>> {
    match tokio::fs::read(data_dir.join(PENDING_ERASE_FILE)).await {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// Replaces the pending-erase marker, or removes it when `dirs` is empty. Written to a
/// temporary file first, like the index.
async fn write_pending_erase(data_dir: &Path, dirs: &[PathBuf]) -> io::Result<()> {
    let marker = data_dir.join(PENDING_ERASE_FILE);
    if dirs.is_empty() {
        return match tokio::fs::remove_file(&marker).await {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    tokio::fs::create_dir_all(data_dir).await?;
    let tmp = data_dir.join(format!("{PENDING_ERASE_FILE}.tmp"));
    let json = serde_json::to_vec_pretty(dirs).map_err(io::Error::from)?;
    tokio::fs::write(&tmp, json).await?;
    tokio::fs::rename(&tmp, &marker).await
}

/// Whether `dir` is exactly one level under `accounts_dir`. The parent is compared canonicalised,
/// so `.`, `..` and symlinks cannot widen the erase to the data dir or anything else.
async fn is_account_store_dir(accounts_dir: &Path, dir: &Path) -> bool {
    if dir.file_name().is_none() {
        return false;
    }
    let Some(parent) = dir.parent() else {
        return false;
    };
    match (
        tokio::fs::canonicalize(parent).await,
        tokio::fs::canonicalize(accounts_dir).await,
    ) {
        (Ok(parent), Ok(accounts)) => parent == accounts,
        _ => false,
    }
}

/// Reads the marker to rewrite it. A corrupt marker is warned about and read as empty, so the
/// rewrite replaces it.
async fn read_pending_for_rewrite(data_dir: &Path) -> io::Result<Vec<PathBuf>> {
    match read_pending_erase(data_dir).await {
        Ok(dirs) => Ok(dirs),
        Err(err) if err.kind() == io::ErrorKind::InvalidData => {
            tracing::warn!(error = %err, "pending-erase marker is corrupt, replaced");
            Ok(Vec::new())
        }
        Err(err) => Err(err),
    }
}

/// Adds `dir` to the pending-erase marker, for a store whose erase failed at logout.
/// If the marker cannot be written the dir stays, but its store passphrase is already gone from
/// the keyring, so it stays encrypted.
async fn record_pending_erase(data_dir: &Path, dir: &Path) -> io::Result<()> {
    let _files = crate::shared::lock_account_files(data_dir).await;
    let mut dirs = read_pending_for_rewrite(data_dir).await?;
    if !dirs.iter().any(|known| known == dir) {
        dirs.push(dir.to_path_buf());
    }
    write_pending_erase(data_dir, &dirs).await
}

/// Drops `dir` from the pending-erase marker: the store is live again (login), so a later
/// [`erase_pending`] must not remove it.
pub(super) async fn forget_pending_erase(data_dir: &Path, dir: &Path) -> io::Result<()> {
    let _files = crate::shared::lock_account_files(data_dir).await;
    let mut dirs = read_pending_for_rewrite(data_dir).await?;
    let before = dirs.len();
    dirs.retain(|known| known.as_path() != dir);
    if dirs.len() == before {
        return Ok(());
    }
    write_pending_erase(data_dir, &dirs).await
}

/// Drops `user_id` from the index, writing it only when the entry was there.
async fn remove_from_index(data_dir: &Path, user_id: &str) -> Result<(), SessionError> {
    let _files = crate::shared::lock_account_files(data_dir).await;
    let mut entries = read_index(data_dir).await?;
    let before = entries.len();
    entries.retain(|entry| entry.user_id != user_id);
    if entries.len() == before {
        return Ok(());
    }
    write_index(data_dir, &entries).await
}

/// The builder of the throwaway in-memory client a login runs on before the persistent client
/// takes the session over. The SDK starts its encryption set-up as soon as a login answers;
/// on this client that would upload device keys and create the cross-signing identity with
/// keys only this client holds, then drop them with it: the persistent client would then
/// upload clashing one-time keys and find an identity it cannot use. So nothing is set up
/// here; the persistent client sets up encryption when it restores the session.
pub(super) fn login_client_builder(exclude_insecure: bool, proxy: Option<&str>) -> ClientBuilder {
    let mut settings = crate::crypto::encryption_settings();
    settings.auto_enable_cross_signing = false;
    settings.auto_enable_backups = false;
    client_builder(exclude_insecure, proxy).with_encryption_settings(settings)
}

/// The builder of every client the session area opens, with Lattice's encryption settings
/// (W4) and sharing settings for the "exclude insecure devices" value already set. Restore and
/// OIDC login reuse it. The sharing settings are builder-only: a change needs a new client.
/// Threading is on (threaded receipts and unreads, thread summaries); thread subscriptions
/// (MSC4306) are off until servers support them.
///
/// `proxy` is the `proxy` setting of `CoreConfig`, checked by [`check_proxy`]. A value that fails
/// the check is logged and ignored, and the client goes direct. `None` keeps reqwest's defaults:
/// with no custom proxy, reqwest reads `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY`
/// from the environment (hyper-util's `Matcher::from_env`, always compiled in; the `system-proxy`
/// feature only adds the macOS and Windows settings). A custom proxy replaces those variables.
///
/// Certificates: the client verifies against the OS certificate store, not a bundled list.
/// matrix-sdk 0.19.1 (`http_client/native.rs`, `make_client`) calls `tls_certs_merge` with its
/// extra roots, which are empty here, and does not call `tls_certs_only`. reqwest 0.13.5 with the
/// `rustls` feature (workspace `Cargo.toml`) then builds `rustls_platform_verifier::Verifier::new`
/// when `root_certs` is empty (`async_impl/client.rs`, the `rustls_platform_verifier::Verifier`
/// branch). So the OS store is used on every platform; the bundled webpki roots are not.
pub(super) fn client_builder(exclude_insecure: bool, proxy: Option<&str>) -> ClientBuilder {
    let sharing = crate::crypto::sharing_settings(exclude_insecure);
    let builder = Client::builder()
        .with_threading_support(ThreadingSupport::Enabled {
            with_subscriptions: false,
        })
        .with_encryption_settings(crate::crypto::encryption_settings())
        .with_room_key_recipient_strategy(sharing.room_key_recipient_strategy)
        .with_decryption_settings(sharing.decryption);
    with_proxy(builder, proxy)
}

/// Gives `builder` the proxy setting, if it passes [`check_proxy`]; see [`client_builder`]. Used by
/// every client the session area builds, the throwaway server-info client included.
pub(super) fn with_proxy(builder: ClientBuilder, proxy: Option<&str>) -> ClientBuilder {
    match proxy.map(str::trim).filter(|url| !url.is_empty()) {
        None => builder,
        Some(url) => match check_proxy(url) {
            Ok(()) => builder.proxy(url),
            Err(err) => {
                tracing::warn!(error = %err, "proxy setting ignored, connecting directly");
                builder
            }
        },
    }
}

/// Checks a proxy setting before the SDK gets it: the pure rule of [`check_proxy_url`], then the
/// parser the SDK uses. matrix-sdk parses the URL when the client is built, and a bad URL fails
/// that build, so the URL must also pass `reqwest::Proxy::all`.
pub(super) fn check_proxy(url: &str) -> Result<(), ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| ProxyError::Invalid)?;
    Ok(())
}

/// Opens the persistent client of an account `user_id`: the store at `store_dir`, opened with
/// `passphrase`. Every later open of that store must use the same path and passphrase. With the
/// `search-index` feature the client also gets the local index of the account (see
/// [`with_search_index`]).
pub(super) async fn build_client(
    homeserver_url: &str,
    store_dir: &Path,
    passphrase: &str,
    exclude_insecure: bool,
    config: &CoreConfig,
    user_id: &str,
) -> Result<Client, SessionError> {
    tokio::fs::create_dir_all(store_dir).await?;
    let builder = client_builder(exclude_insecure, config.proxy.as_deref())
        .homeserver_url(homeserver_url)
        .sqlite_store_with_config_and_cache_path(
            SqliteStoreConfig::with_low_memory_config(store_dir).passphrase(Some(passphrase)),
            None::<&Path>,
        )
        .handle_refresh_tokens();
    Ok(with_search_index(builder, config, user_id)
        .await
        .build()
        .await?)
}

/// Gives the builder the local search index of `user_id`, so the index survives restarts (the
/// store is a builder setting only). A failure to open the index does not stop the login: it is
/// logged and the client is built without it, with the SDK's in-memory index.
#[cfg(feature = "search-index")]
async fn with_search_index(
    builder: ClientBuilder,
    config: &CoreConfig,
    user_id: &str,
) -> ClientBuilder {
    match open_search_index(config, user_id).await {
        Ok(kind) => builder.search_index_store(kind),
        Err(err) => {
            tracing::warn!(error = %err, "opening the search index failed, the index stays in memory");
            builder
        }
    }
}

/// Without the `search-index` feature the builder is left as it is.
#[cfg(not(feature = "search-index"))]
async fn with_search_index(
    builder: ClientBuilder,
    _config: &CoreConfig,
    _user_id: &str,
) -> ClientBuilder {
    builder
}

/// Opens the index store of `user_id`. `index_store` talks to the keyring and may delete files,
/// so it runs on a blocking thread, once per call.
#[cfg(feature = "search-index")]
async fn open_search_index(
    config: &CoreConfig,
    user_id: &str,
) -> Result<SearchIndexStoreKind, SessionError> {
    let config = config.clone();
    let user_id = user_id.to_owned();
    tokio::task::spawn_blocking(move || crate::search::index_store(&config, &user_id))
        .await?
        .map_err(|err| SessionError::SearchIndex(err.to_string()))
}

/// The saved form of a logged-in client's session: native Matrix or OAuth (OIDC) sessions.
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
        Some(AuthSession::OAuth(session)) => Ok(SavedSession {
            user_id: session.user.meta.user_id.to_string(),
            device_id: session.user.meta.device_id.to_string(),
            homeserver_url: client.homeserver().to_string(),
            access_token: session.user.tokens.access_token,
            refresh_token: session.user.tokens.refresh_token,
            oauth_client_id: Some(session.client_id.as_str().to_owned()),
        }),
        Some(_) => Err(SessionError::UnsupportedSession),
        None => Err(SessionError::NotLoggedIn),
    }
}

#[cfg(test)]
pub(in crate::session) mod tests {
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
}
