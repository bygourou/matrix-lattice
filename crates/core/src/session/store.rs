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
pub(super) const INDEX_FILE: &str = "accounts.json";
/// Directory of the per-account stores, in the data dir.
pub(super) const ACCOUNTS_DIR: &str = "accounts";
/// Marker of store directories that could not be erased at logout, in the data dir.
pub(super) const PENDING_ERASE_FILE: &str = "pending_erase.json";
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
pub(super) fn session_secret(user_id: &str) -> String {
    format!("{user_id}/session")
}

/// Keyring key of the store passphrase of `user_id`.
pub(super) fn passphrase_secret(user_id: &str) -> String {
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
pub(in crate::session) mod tests;
