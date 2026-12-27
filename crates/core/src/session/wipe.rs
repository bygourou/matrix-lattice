//! The erase of every account of the app (the forgotten passcode of the app lock, 17.12).
//!
//! It works offline, with an expired session and with a core that does not answer, because no core
//! takes part: [`request_erase_all`] writes a marker, the app restarts, and [`finish_erase_all`]
//! erases before any store is opened (an open store cannot be removed on Windows). The marker goes
//! last, so an erase that was interrupted, or that the keyring refused, is done again at the next
//! start.
//!
//! The settings of the device stay (theme, language), without the rooms they name.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::api::settings::SettingLevel;
use crate::ports::SecretStore;
use crate::settings::SettingsStore;

use super::store::{ACCOUNTS_DIR, INDEX_FILE, PENDING_ERASE_FILE, saved_accounts};

/// The marker of an erase to do, in the data dir: the user IDs of the accounts, as JSON.
const MARKER_FILE: &str = "erase-all.json";
/// The device setting holding the rooms last opened from the quick switcher.
const RECENT_ROOMS_KEY: &str = "SpotlightSearch.recentSearches";

/// Asks for every account of `data_dir` to be erased at the next start. Blocking.
pub fn request_erase_all(data_dir: &Path) -> io::Result<()> {
    let users = known_users(data_dir);
    let tmp = data_dir.join(format!("{MARKER_FILE}.tmp"));
    fs::write(&tmp, serde_json::to_vec(&users).map_err(io::Error::from)?)?;
    fs::rename(&tmp, data_dir.join(MARKER_FILE))
}

/// Delays before each new try of a directory that cannot be removed: right after a restart, the app
/// that asked may still have it open (Windows).
const RETRIES: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
];

/// Does the erase [`request_erase_all`] asked for, if any. Call it before any core starts.
/// `forget_lock` turns the app lock off and tells whether it did: it runs only once no session is
/// left to open. Blocking.
pub fn finish_erase_all(
    data_dir: &Path,
    cache_dir: &Path,
    secrets: &dyn SecretStore,
    forget_lock: impl FnOnce() -> bool,
) {
    let marker = data_dir.join(MARKER_FILE);
    let users = match fs::read(&marker) {
        // A marker that cannot be parsed still asks for the erase.
        Ok(bytes) => serde_json::from_slice::<BTreeSet<String>>(&bytes).unwrap_or_default(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return,
        Err(err) => {
            tracing::warn!(error = %err, "the erase marker cannot be read");
            BTreeSet::new()
        }
    };
    let users: BTreeSet<String> = users.into_iter().chain(known_users(data_dir)).collect();
    tracing::info!(accounts = users.len(), "erasing every account");

    let secrets_gone = erase_secrets(data_dir, secrets, &users);
    for dir in [
        data_dir.join(ACCOUNTS_DIR),
        crate::extras::root_dir(data_dir),
        crate::search::root_dir(data_dir),
        crate::media::cache_dir(cache_dir),
    ] {
        // What stays after the tries does not keep the request: the keys of the stores are gone, and
        // a request that stays would erase the account signed in next.
        remove_dir(&dir);
    }
    let mut index_gone = true;
    for file in [INDEX_FILE, PENDING_ERASE_FILE] {
        let file = data_dir.join(file);
        index_gone &= gone(&file, fs::remove_file(&file));
    }
    let settings = SettingsStore::open(data_dir.join(crate::settings::FILE_NAME))
        .and_then(|store| store.unset(&SettingLevel::Device, RECENT_ROOMS_KEY));
    if let Err(err) = settings {
        tracing::warn!(error = %err, "the recent rooms were not erased");
    }

    if !secrets_gone || !forget_lock() || !index_gone {
        tracing::warn!("some account data was not erased: the next start tries again");
        return;
    }
    if let Err(err) = fs::remove_file(&marker) {
        tracing::warn!(error = %err, "the erase marker cannot be removed");
    }
}

/// Whether a saved account of `data_dir` still has its session in the keyring. A keyring that
/// cannot be read counts as one that does. Blocking.
pub fn has_saved_session(data_dir: &Path, secrets: &dyn SecretStore) -> bool {
    saved_accounts(data_dir)
        .iter()
        .any(|user| !matches!(secrets.get(&super::store::session_secret(user)), Ok(None)))
}

/// The accounts of the index, and those that signed out but left files of the mods.
fn known_users(data_dir: &Path) -> BTreeSet<String> {
    let mut users: BTreeSet<String> = saved_accounts(data_dir).into_iter().collect();
    if let Ok(entries) = fs::read_dir(crate::extras::root_dir(data_dir)) {
        users.extend(
            entries
                .flatten()
                .filter_map(|entry| from_hex(entry.file_name().to_str()?)),
        );
    }
    users
}

/// Removes every secret of `users` from the keyring. `false` when it refused one.
fn erase_secrets(data_dir: &Path, secrets: &dyn SecretStore, users: &BTreeSet<String>) -> bool {
    let mut all = true;
    for user in users {
        let mut keys = vec![
            super::store::session_secret(user),
            super::store::passphrase_secret(user),
            crate::search::password_key(user),
        ];
        keys.extend(crate::extras::secret_keys(data_dir, secrets, user));
        for key in keys {
            if let Err(err) = secrets.delete(&key) {
                tracing::warn!(error = %err, "the keyring kept a secret");
                all = false;
            }
        }
    }
    all
}

/// Removes `dir`, trying again for a moment.
fn remove_dir(dir: &Path) {
    let mut delays = RETRIES.iter();
    while !gone(dir, fs::remove_dir_all(dir)) {
        let Some(delay) = delays.next() else {
            return;
        };
        std::thread::sleep(*delay);
    }
}

/// Whether `path` is gone after `removed`. What was not there counts.
fn gone(path: &Path, removed: io::Result<()>) -> bool {
    match removed {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(error = %err, path = %path.display(), "not erased");
            false
        }
        _ => true,
    }
}

/// The text of a directory name made of the hex of its bytes.
fn from_hex(name: &str) -> Option<String> {
    if name.is_empty()
        || !name.len().is_multiple_of(2)
        || !name.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = (0..name.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(name.get(at..at + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::MemorySecrets;

    const ALICE: &str = "@alice:example.org";
    const BOB: &str = "@bob:example.org";

    /// A data dir with the account of Alice, and what the mods kept of Bob, who signed out.
    fn data(secrets: &MemorySecrets) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        fs::write(
            data.join(INDEX_FILE),
            r#"[{"user_id":"@alice:example.org","homeserver_url":"https://example.org","store_dir":"accounts/61"}]"#,
        )
        .unwrap();
        fs::create_dir_all(data.join(ACCOUNTS_DIR).join("61")).unwrap();
        for user in [ALICE, BOB] {
            let name = super::super::store::store_dir_name(user);
            fs::create_dir_all(crate::extras::root_dir(data).join(name)).unwrap();
            secrets
                .set(&format!("{user}/extras-passphrase"), "secret")
                .unwrap();
        }
        fs::create_dir_all(crate::search::root_dir(data).join("x")).unwrap();
        fs::write(
            data.join(crate::settings::FILE_NAME),
            r#"{"theme":"dark","SpotlightSearch.recentSearches":[{"name":"Secret room"}]}"#,
        )
        .unwrap();
        for key in ["session", "store-passphrase"] {
            secrets.set(&format!("{ALICE}/{key}"), "secret").unwrap();
        }
        dir
    }

    #[test]
    fn nothing_happens_without_a_request() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        finish_erase_all(dir.path(), dir.path(), &secrets, || panic!("not asked"));
        assert!(dir.path().join(INDEX_FILE).exists());
        assert!(has_saved_session(dir.path(), &secrets));
    }

    #[test]
    fn the_erase_takes_every_account_and_keeps_the_device_settings() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        let data = dir.path();
        request_erase_all(data).unwrap();
        // The cores sign out meanwhile: the index is gone when the erase runs.
        fs::remove_file(data.join(INDEX_FILE)).unwrap();
        let mut forgotten = false;
        finish_erase_all(data, data, &secrets, || {
            forgotten = true;
            true
        });
        assert!(forgotten);
        for user in [ALICE, BOB] {
            for key in ["session", "store-passphrase", "extras-passphrase"] {
                assert_eq!(secrets.get(&format!("{user}/{key}")).unwrap(), None);
            }
        }
        let left: Vec<String> = fs::read_dir(data)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, [crate::settings::FILE_NAME]);
        let settings = fs::read_to_string(data.join(crate::settings::FILE_NAME)).unwrap();
        assert!(settings.contains("dark"), "{settings}");
        assert!(!settings.contains("Secret room"), "{settings}");
    }

    #[test]
    fn a_lock_that_stays_keeps_the_request_for_the_next_start() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        request_erase_all(dir.path()).unwrap();
        finish_erase_all(dir.path(), dir.path(), &secrets, || false);
        assert!(dir.path().join(MARKER_FILE).exists());
        finish_erase_all(dir.path(), dir.path(), &secrets, || true);
        assert!(!dir.path().join(MARKER_FILE).exists());
    }
}
