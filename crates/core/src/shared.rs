//! What the cores of one process share (W14): the device settings, the set of open accounts, and
//! the lock of the account files. `app` builds one [`SharedStores`] and gives a clone to every
//! core; a core never opens its own copy.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tokio::sync::{Mutex as AsyncMutex, OnceCell, OwnedMutexGuard};

use crate::settings::{self, SettingsError, SettingsStore};

/// The lock of the account files (`accounts.json` and the pending-erase marker), one per data dir.
/// It is keyed by the data dir, not held by [`SharedStores`], so that the store functions that only
/// know the data dir take the same lock as the cores do.
static FILE_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>> = OnceLock::new();

/// Holds the lock of the account files of `data_dir`. Every read-modify-write of `accounts.json`
/// and of the pending-erase marker runs under it, so two cores cannot lose each other's update.
/// Never take it twice in one task: it is not re-entrant.
pub(crate) async fn lock_account_files(data_dir: &Path) -> OwnedMutexGuard<()> {
    let locks = FILE_LOCKS.get_or_init(Mutex::default);
    let lock = {
        let mut locks = locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(data_dir.to_path_buf()).or_default())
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
    /// The accounts open in this process, by user ID.
    open: Arc<Mutex<HashSet<String>>>,
}

impl SharedStores {
    /// The shared stores of the data dir `data_dir`. Build one per process and clone it into every
    /// core's `CoreConfig`.
    pub fn new(data_dir: &Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                data_dir: data_dir.to_path_buf(),
                settings: OnceCell::new(),
                open: Arc::default(),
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
        let mut open = self
            .inner
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !open.insert(user_id.to_owned()) {
            return None;
        }
        Some(AccountClaim {
            user_id: user_id.to_owned(),
            open: Arc::clone(&self.inner.open),
        })
    }
}

/// A claim on an account open in this process (see [`SharedStores::claim`]). Dropping it releases
/// the account.
#[derive(Debug)]
pub struct AccountClaim {
    user_id: String,
    open: Arc<Mutex<HashSet<String>>>,
}

impl Drop for AccountClaim {
    fn drop(&mut self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.remove(&self.user_id);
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
