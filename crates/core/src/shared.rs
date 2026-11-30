//! What the cores of one process share (W14): the device settings, the set of open accounts, and
//! the lock of the account files. `app` builds one [`SharedStores`] and gives a clone to every
//! core; a core never opens its own copy.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use tokio::sync::{Mutex as AsyncMutex, OnceCell, OwnedMutexGuard};

use crate::session::store_dir_name;
use crate::settings::{self, SettingsError, SettingsStore};

/// The key of a data dir in the process-wide maps below: the canonical path when the dir exists,
/// the path as given otherwise. Two paths to one dir thus share their locks and claims.
fn dir_key(data_dir: &Path) -> PathBuf {
    fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

/// The lock of the account files (`accounts.json` and the pending-erase marker), one per data dir.
/// It is keyed by the data dir, not held by [`SharedStores`], so that the store functions that only
/// know the data dir take the same lock as the cores do.
static FILE_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>> = OnceLock::new();

/// What this process has open on each data dir, keyed like [`FILE_LOCKS`]: every [`SharedStores`]
/// on one dir shares its state.
static DIR_STATES: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<DirState>>>>> = OnceLock::new();

/// The accounts open on one data dir, and the store directories being erased.
#[derive(Debug, Default)]
struct DirState {
    /// The user IDs claimed by a core of this process.
    open: HashSet<String>,
    /// The names (see [`store_dir_name`]) of the store directories an erase is removing now.
    erasing: HashSet<String>,
}

fn lock_state(state: &Mutex<DirState>) -> MutexGuard<'_, DirState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The state of `data_dir`, created on first use.
fn dir_state(data_dir: &Path) -> Arc<Mutex<DirState>> {
    let states = DIR_STATES.get_or_init(Mutex::default);
    let mut states = states.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(states.entry(dir_key(data_dir)).or_default())
}

/// Holds the lock of the account files of `data_dir`. Every read-modify-write of `accounts.json`
/// and of the pending-erase marker runs under it, so two cores cannot lose each other's update.
/// Never take it twice in one task: it is not re-entrant.
pub(crate) async fn lock_account_files(data_dir: &Path) -> OwnedMutexGuard<()> {
    let locks = FILE_LOCKS.get_or_init(Mutex::default);
    let lock = {
        let mut locks = locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(dir_key(data_dir)).or_default())
    };
    lock.lock_owned().await
}

/// The stores and claims shared by every core of the process. Cheap to clone; clones share all state.
#[derive(Clone, Debug)]
pub struct SharedStores {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// The data dir: the settings file lives in it.
    data_dir: PathBuf,
    /// The device settings, opened on first use. A failed open is retried on the next call.
    settings: OnceCell<Arc<SettingsStore>>,
}

impl SharedStores {
    /// The shared stores of the data dir `data_dir`. Build one per process and clone it into every
    /// core's `CoreConfig`.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                data_dir: data_dir.to_path_buf(),
                settings: OnceCell::new(),
            }),
        }
    }

    /// The device settings store, shared by every core. Opened on first use in a blocking task.
    pub async fn settings(&self) -> Result<Arc<SettingsStore>, SettingsError> {
        let store = self
            .inner
            .settings
            .get_or_try_init(|| async {
                let path = self.inner.data_dir.join(settings::FILE_NAME);
                tokio::task::spawn_blocking(move || SettingsStore::open(path))
                    .await
                    .map_err(settings::task_failed)?
                    .map(Arc::new)
            })
            .await?;
        Ok(Arc::clone(store))
    }

    /// Claims `user_id` as open in this process. `None` when another claim on it is alive: the
    /// account's store is in use. The claim is released when it is dropped.
    pub fn claim(&self, user_id: &str) -> Option<AccountClaim> {
        let state = dir_state(&self.inner.data_dir);
        {
            let mut dir = lock_state(&state);
            // A store being erased is not opened until the erase is over.
            if dir.erasing.contains(&store_dir_name(user_id))
                || !dir.open.insert(user_id.to_owned())
            {
                return None;
            }
        }
        Some(AccountClaim {
            user_id: user_id.to_owned(),
            state,
        })
    }
}

/// A claim on an account open in this process (see [`SharedStores::claim`]). Dropping it releases
/// the account.
#[derive(Debug)]
pub struct AccountClaim {
    user_id: String,
    state: Arc<Mutex<DirState>>,
}

impl AccountClaim {
    /// The user ID of the claimed account.
    pub(crate) fn user_id(&self) -> &str {
        &self.user_id
    }
}

impl Drop for AccountClaim {
    fn drop(&mut self) {
        lock_state(&self.state).open.remove(&self.user_id);
    }
}

/// Marks the store directory `dir` (under `accounts/`) as being erased. `None` when an account of
/// that store is open in this process, or another erase of it runs: its store is in use. While the
/// guard lives, no claim of that store's account is granted.
pub(crate) fn begin_erase(data_dir: &Path, dir: &Path) -> Option<EraseGuard> {
    let name = dir.file_name().and_then(OsStr::to_str)?.to_owned();
    let state = dir_state(data_dir);
    {
        let mut shared = lock_state(&state);
        if shared
            .open
            .iter()
            .any(|user_id| store_dir_name(user_id) == name)
            || !shared.erasing.insert(name.clone())
        {
            return None;
        }
    }
    Some(EraseGuard { name, state })
}

/// Holds a store directory as being erased (see [`begin_erase`]). Dropping it lets claims through.
#[derive(Debug)]
pub(crate) struct EraseGuard {
    name: String,
    state: Arc<Mutex<DirState>>,
}

impl Drop for EraseGuard {
    fn drop(&mut self) {
        lock_state(&self.state).erasing.remove(&self.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Event;
    use crate::api::settings::SettingLevel;
    use crate::ctx::CoreCtx;
    use crate::ports::CoreConfig;
    use crate::test_util::test_config;
    use serde_json::json;
    use tokio::sync::broadcast;

    /// A core context on `shared`, under `dir`. Every core of a test gets the same `shared`.
    fn core_on(dir: &Path, shared: &SharedStores) -> CoreCtx {
        let (events, _) = broadcast::channel::<Event>(8);
        let config = CoreConfig {
            shared: shared.clone(),
            ..test_config(dir)
        };
        CoreCtx::new(config, events)
    }

    #[test]
    fn claim_refused_while_held_and_free_after_drop() {
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let first = shared.claim("@alice:example.org").unwrap();
        assert!(shared.claim("@alice:example.org").is_none());
        assert!(shared.claim("@bob:example.org").is_some());
        drop(first);
        assert!(shared.claim("@alice:example.org").is_some());
    }

    #[test]
    fn claims_of_clones_are_shared() {
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let _held = shared.clone().claim("@alice:example.org").unwrap();
        assert!(shared.claim("@alice:example.org").is_none());
    }

    #[test]
    fn two_stores_on_one_dir_share_claims() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let first = SharedStores::new(&data);
        // The same dir under another spelling: the key is canonical.
        let second = SharedStores::new(&data.join("."));
        let _held = first.claim("@alice:example.org").unwrap();
        assert!(second.claim("@alice:example.org").is_none());
    }

    #[test]
    fn erase_refuses_claims_of_its_store_until_done() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let shared = SharedStores::new(&data);
        let store = data
            .join("accounts")
            .join(store_dir_name("@alice:example.org"));
        let erase = begin_erase(&data, &store).unwrap();
        assert!(shared.claim("@alice:example.org").is_none());
        drop(erase);
        assert!(shared.claim("@alice:example.org").is_some());
    }

    #[test]
    fn erase_refused_while_the_account_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let shared = SharedStores::new(&data);
        let store = data
            .join("accounts")
            .join(store_dir_name("@alice:example.org"));
        let _held = shared.claim("@alice:example.org").unwrap();
        assert!(begin_erase(&data, &store).is_none());
    }

    #[tokio::test]
    async fn settings_written_by_one_core_read_by_another() {
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedStores::new(&dir.path().join("data"));
        let (core_a, core_b) = (core_on(dir.path(), &shared), core_on(dir.path(), &shared));
        let key = "test.shared_setting";

        let written = core_a.settings().await.unwrap();
        written
            .set(&SettingLevel::Device, key, json!("from core a"))
            .unwrap();

        let read = core_b.settings().await.unwrap();
        assert!(Arc::ptr_eq(&written, &read));
        assert_eq!(
            read.get(&SettingLevel::Device, key),
            Some(json!("from core a"))
        );
    }
}
