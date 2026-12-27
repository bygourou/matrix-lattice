//! The erase of every account of the app (the forgotten passcode of the app lock, 17.12).
//!
//! It works offline, with an expired session and with a core that does not answer, because no core
//! takes part: [`request_erase_all`] writes a marker, the app restarts, and [`finish_erase_all`]
//! erases before any store is opened (an open store cannot be removed on Windows). The marker goes
//! last, so an erase that was interrupted, or that the keyring refused, is done again at the next
//! start. One that is finished never runs again, because it would take the accounts signed in since:
//! a marker that cannot be removed is emptied, and failing that the keyring says it is done.
//!
//! An erase waits for a keyring that works, and says in the marker that it starts before it deletes
//! anything. Until then a right passcode cancels it: it is there for a forgotten one, and must not
//! take accounts later. One that started is finished before the app opens (see [`ErasingLock`]).
//!
//! The settings of the device stay (theme, language), without the rooms they name.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::api::app_lock::{AppLock, LockError, LockLoad, LockPolicy, Passcode};
use crate::api::settings::SettingLevel;
use crate::ports::{PortError, SecretStore};
use crate::settings::SettingsStore;

use super::store::{ACCOUNTS_DIR, INDEX_FILE, PENDING_ERASE_FILE, saved_accounts};

/// The marker of an erase to do, in the data dir: a [`Request`], as JSON. An empty file is an erase
/// that is done.
const MARKER_FILE: &str = "erase-all.json";

/// An erase to do.
#[derive(Default, Serialize, Deserialize)]
struct Request {
    /// Tells this erase from the others: when it was asked, in nanoseconds since the Unix epoch.
    id: String,
    /// The user IDs of the accounts.
    users: BTreeSet<String>,
    /// Whether something may be deleted already: it can no longer be cancelled.
    #[serde(default)]
    started: bool,
}

impl Request {
    /// The keyring entry that says this erase is done, when the marker can be neither removed nor
    /// emptied.
    fn done_key(&self) -> String {
        format!("erase-all-done/{}", self.id)
    }
}

/// The device setting holding the rooms last opened from the quick switcher.
const RECENT_ROOMS_KEY: &str = "SpotlightSearch.recentSearches";

/// The keyring entry that is written and deleted to see whether the keyring works.
const KEYRING_CHECK: &str = "erase-all-check";

/// The erase `data_dir` still asks for. `None` when there is none, or when it is done. A marker that
/// cannot be read or parsed counts as one that did not start.
fn waiting(data_dir: &Path, secrets: &dyn SecretStore) -> Option<Request> {
    let request = match fs::read(data_dir.join(MARKER_FILE)) {
        Ok(bytes) if bytes.is_empty() => return None,
        Ok(bytes) => serde_json::from_slice::<Request>(&bytes).unwrap_or_default(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => Request::default(),
    };
    (!matches!(is_done(&request, secrets), Ok(true))).then_some(request)
}

/// Whether the keyring says that `request` is done or cancelled: by its own entry, or by the one of
/// a marker that could not be read then.
fn is_done(request: &Request, secrets: &dyn SecretStore) -> Result<bool, PortError> {
    Ok(secrets.get(&request.done_key())?.is_some()
        || secrets.get(&Request::default().done_key())?.is_some())
}

/// Asks for every account of `data_dir` to be erased at the next start. Blocking.
pub fn request_erase_all(data_dir: &Path, secrets: &dyn SecretStore) -> io::Result<()> {
    // One that started stays as it is: it must not become one that can be cancelled.
    if fs::read(data_dir.join(MARKER_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Request>(&bytes).ok())
        .is_some_and(|request| request.started)
    {
        return Ok(());
    }
    let request = Request {
        id: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_string(),
        users: known_users(data_dir),
        started: false,
    };
    // Said of an earlier erase, whose marker could not be read.
    if let Err(err) = secrets.delete(&Request::default().done_key()) {
        tracing::warn!(error = %err, "the keyring kept the end of an earlier erase");
    }
    write_request(data_dir, &request)
}

/// Writes the marker, all of it or nothing.
fn write_request(data_dir: &Path, request: &Request) -> io::Result<()> {
    let tmp = data_dir.join(format!("{MARKER_FILE}.tmp"));
    let mut file = fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec(request).map_err(io::Error::from)?)?;
    // A power cut must not leave an empty marker: it would stand for an erase that is done.
    file.sync_all()?;
    drop(file);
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
/// `forget_lock` turns the app lock off and tells whether it is off: it runs only once no session
/// is left to open. Once it is off, the erase is finished whatever files stay, since the user can
/// sign in again. Blocking.
pub fn finish_erase_all(
    data_dir: &Path,
    cache_dir: &Path,
    secrets: &dyn SecretStore,
    forget_lock: impl FnOnce() -> bool,
) {
    let marker = data_dir.join(MARKER_FILE);
    let mut request = match fs::read(&marker) {
        Ok(bytes) if bytes.is_empty() => {
            // Done by an earlier start.
            let _ = fs::remove_file(&marker);
            return;
        }
        // A marker that cannot be parsed still asks for the erase.
        Ok(bytes) => serde_json::from_slice::<Request>(&bytes).unwrap_or_default(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return,
        Err(err) => {
            tracing::warn!(error = %err, "the erase marker cannot be read");
            // Nothing tells whether it was done: it is done now if a new marker can take its place.
            Request::default()
        }
    };
    let done_key = request.done_key();
    // A keyring that cannot be read could not be erased either: the next start looks again.
    match is_done(&request, secrets) {
        Ok(false) => {}
        Ok(true) => {
            if gone(&marker, fs::remove_file(&marker)) {
                let _ = secrets.delete(&done_key);
                let _ = secrets.delete(&Request::default().done_key());
            }
            return;
        }
        Err(err) => {
            tracing::warn!(error = %err, "the erase waits for the keyring");
            return;
        }
    }
    if let Err(err) = secrets
        .set(KEYRING_CHECK, "check")
        .and_then(|()| secrets.delete(KEYRING_CHECK))
    {
        tracing::warn!(error = %err, "the erase waits for the keyring");
        return;
    }
    request.users.extend(known_users(data_dir));
    if !request.started {
        request.started = true;
        // Said before anything is deleted. A folder that takes no file could not be erased either.
        if let Err(err) = write_request(data_dir, &request) {
            tracing::warn!(error = %err, "the erase cannot start");
            return;
        }
    }
    let users = request.users;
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
    for file in [INDEX_FILE, PENDING_ERASE_FILE] {
        let file = data_dir.join(file);
        // Both are lists: an empty one names no account and no directory.
        if !gone(&file, fs::remove_file(&file))
            && let Err(err) = fs::write(&file, b"[]")
        {
            tracing::warn!(error = %err, path = %file.display(), "not emptied");
        }
    }
    let settings = SettingsStore::open(data_dir.join(crate::settings::FILE_NAME))
        .and_then(|store| store.unset(&SettingLevel::Device, RECENT_ROOMS_KEY));
    if let Err(err) = settings {
        tracing::warn!(error = %err, "the recent rooms were not erased");
    }

    if !secrets_gone || !forget_lock() {
        tracing::warn!("some account data was not erased: the next start tries again");
        return;
    }
    end_request(&marker, secrets, &done_key);
}

/// Makes sure that the erase of `marker`, done or cancelled, never runs again. `false` when nothing
/// could be written.
fn end_request(marker: &Path, secrets: &dyn SecretStore, done_key: &str) -> bool {
    if gone(marker, fs::remove_file(marker)) {
        return true;
    }
    // Emptied in place: this needs neither a new file nor space.
    if let Err(err) = fs::write(marker, b"") {
        tracing::warn!(error = %err, "the erase marker cannot be emptied");
        if let Err(err) = secrets.set(done_key, "done") {
            tracing::error!(error = %err, "nothing says that the erase is done");
            return false;
        }
    }
    true
}

/// The app lock of an app that may have an erase to finish: it never opens the app while a later
/// start would erase the accounts. A right passcode cancels an erase that did not start; one that
/// started keeps the app closed until it is finished ([`LockError::Erasing`]).
pub struct ErasingLock {
    inner: Arc<dyn AppLock>,
    data_dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

impl ErasingLock {
    /// Wraps `inner`, for the erase of `data_dir`.
    pub fn new(inner: Arc<dyn AppLock>, data_dir: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            inner,
            data_dir,
            secrets,
        }
    }

    /// Cancels the erase that waits, if any. An error when it started, or when the cancel cannot be
    /// written.
    fn cancel(&self) -> Result<(), LockError> {
        let Some(request) = waiting(&self.data_dir, self.secrets.as_ref()) else {
            return Ok(());
        };
        if request.started {
            tracing::warn!("the erase of the accounts started: it must finish");
            return Err(LockError::Erasing);
        }
        let marker = self.data_dir.join(MARKER_FILE);
        if !end_request(&marker, self.secrets.as_ref(), &request.done_key()) {
            return Err(LockError::Keyring);
        }
        tracing::info!("the erase of the accounts is cancelled");
        Ok(())
    }
}

impl AppLock for ErasingLock {
    fn load(&self) -> LockLoad {
        let load = self.inner.load();
        if waiting(&self.data_dir, self.secrets.as_ref()).is_none() {
            return load;
        }
        match load {
            // The passcode decides.
            LockLoad::Set { policy, wait, .. } => LockLoad::Set {
                policy,
                locked: true,
                wait,
            },
            LockLoad::Unreadable { .. } => LockLoad::Unreadable { known: true },
            LockLoad::Damaged => LockLoad::Damaged,
            // Without a passcode nothing is left to cancel it later. One that started can only be
            // done again.
            LockLoad::Off => match self.cancel() {
                Ok(()) => LockLoad::Off,
                Err(_) => LockLoad::Damaged,
            },
        }
    }

    fn unlock(&self, passcode: &Passcode) -> Result<(), LockError> {
        self.inner.unlock(passcode)?;
        let cancelled = self.cancel();
        if cancelled.is_err() {
            self.inner.note_locked();
            // The next start is locked while the erase waits, whatever this says.
            let _ = self.inner.mark_locked();
        }
        cancelled
    }

    fn set(&self, current: &Passcode, new: &Passcode) -> Result<LockPolicy, LockError> {
        self.inner.set(current, new)
    }

    fn clear(&self, current: &Passcode) -> Result<(), LockError> {
        self.inner.clear(current)
    }

    fn set_policy(&self, policy: LockPolicy) -> Result<(), LockError> {
        self.inner.set_policy(policy)
    }

    fn note_locked(&self) {
        self.inner.note_locked();
    }

    fn mark_locked(&self) -> Result<(), LockError> {
        self.inner.mark_locked()
    }

    fn forget(&self) -> Result<(), LockError> {
        self.inner.forget()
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
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
        request_erase_all(data, &secrets).unwrap();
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

    /// A marker that can be neither removed, read nor written: a directory with a file in it.
    fn block(path: &Path) {
        let _ = fs::remove_file(path);
        fs::create_dir_all(path.join("x")).unwrap();
    }

    #[test]
    fn an_emptied_marker_erases_nothing() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        fs::write(dir.path().join(MARKER_FILE), b"").unwrap();
        finish_erase_all(dir.path(), dir.path(), &secrets, || panic!("it is done"));
        assert!(has_saved_session(dir.path(), &secrets));
        assert!(!dir.path().join(MARKER_FILE).exists());
    }

    #[test]
    fn an_erase_the_keyring_says_is_done_does_not_run_again() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        let marker = dir.path().join(MARKER_FILE);
        request_erase_all(dir.path(), &secrets).unwrap();
        let request: Request = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
        // What the erase does when the marker resists.
        let blocked = dir.path().join("blocked");
        block(&blocked);
        end_request(&blocked, &secrets, &request.done_key());
        // Alice signed in again since.
        finish_erase_all(dir.path(), dir.path(), &secrets, || panic!("it is done"));
        assert!(has_saved_session(dir.path(), &secrets));
        assert!(!marker.exists());
        assert_eq!(secrets.get(&request.done_key()).unwrap(), None);
        // Another erase is not taken for that one.
        request_erase_all(dir.path(), &secrets).unwrap();
        finish_erase_all(dir.path(), dir.path(), &secrets, || true);
        assert!(!has_saved_session(dir.path(), &secrets));
    }

    #[test]
    fn a_marker_that_cannot_be_read_nor_removed_erases_nothing() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        block(&dir.path().join(MARKER_FILE));
        finish_erase_all(dir.path(), dir.path(), &secrets, || panic!("unknown"));
        assert!(has_saved_session(dir.path(), &secrets));
    }

    #[test]
    fn an_index_that_stays_does_not_keep_the_request() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        request_erase_all(dir.path(), &secrets).unwrap();
        block(&dir.path().join(INDEX_FILE));
        finish_erase_all(dir.path(), dir.path(), &secrets, || true);
        assert!(!dir.path().join(MARKER_FILE).exists());
        for key in ["session", "store-passphrase"] {
            assert_eq!(secrets.get(&format!("{ALICE}/{key}")).unwrap(), None);
        }
    }

    /// A keyring that refuses to write, or everything.
    #[derive(Default)]
    struct Keyring {
        inner: MemorySecrets,
        read_only: AtomicBool,
        down: AtomicBool,
    }

    impl Keyring {
        fn check(&self, refused: bool) -> Result<(), PortError> {
            if refused || self.down.load(Ordering::SeqCst) {
                return Err(PortError::Failed("locked".to_owned()));
            }
            Ok(())
        }
    }

    impl SecretStore for Keyring {
        fn get(&self, key: &str) -> Result<Option<String>, PortError> {
            self.check(false)?;
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
            self.check(self.read_only.load(Ordering::SeqCst))?;
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), PortError> {
            self.check(self.read_only.load(Ordering::SeqCst))?;
            self.inner.delete(key)
        }
    }

    /// A lock that takes any passcode, loads as told, and counts the notes that the app locks.
    struct AnyPasscode(LockLoad, AtomicUsize);

    impl AppLock for AnyPasscode {
        fn load(&self) -> LockLoad {
            self.0.clone()
        }
        fn unlock(&self, _: &Passcode) -> Result<(), LockError> {
            Ok(())
        }
        fn set(&self, _: &Passcode, _: &Passcode) -> Result<LockPolicy, LockError> {
            Err(LockError::Keyring)
        }
        fn clear(&self, _: &Passcode) -> Result<(), LockError> {
            Err(LockError::Keyring)
        }
        fn set_policy(&self, _: LockPolicy) -> Result<(), LockError> {
            Err(LockError::Keyring)
        }
        fn note_locked(&self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
        fn mark_locked(&self) -> Result<(), LockError> {
            Ok(())
        }
        fn forget(&self) -> Result<(), LockError> {
            Err(LockError::Keyring)
        }
    }

    fn set_open() -> LockLoad {
        LockLoad::Set {
            policy: LockPolicy::default(),
            locked: false,
            wait: Duration::ZERO,
        }
    }

    fn lock_over(
        load: LockLoad,
        data: &Path,
        secrets: &Arc<Keyring>,
    ) -> (ErasingLock, Arc<AnyPasscode>) {
        let inner = Arc::new(AnyPasscode(load, AtomicUsize::new(0)));
        let lock = ErasingLock::new(
            Arc::clone(&inner) as Arc<dyn AppLock>,
            data.to_owned(),
            Arc::clone(secrets) as Arc<dyn SecretStore>,
        );
        (lock, inner)
    }

    fn is_locked(load: &LockLoad) -> bool {
        matches!(load, LockLoad::Set { locked: true, .. })
    }

    #[test]
    fn a_right_passcode_cancels_an_erase_the_keyring_kept_from_starting() {
        for down in [true, false] {
            let secrets = Arc::new(Keyring::default());
            let dir = data(&secrets.inner);
            let data = dir.path();
            request_erase_all(data, secrets.as_ref()).unwrap();
            // The restart: the keyring refuses everything, or only the changes.
            let refuses = if down {
                &secrets.down
            } else {
                &secrets.read_only
            };
            refuses.store(true, Ordering::SeqCst);
            finish_erase_all(data, data, secrets.as_ref(), || panic!("not started"));
            assert!(data.join(INDEX_FILE).exists());
            refuses.store(false, Ordering::SeqCst);

            let (lock, _) = lock_over(set_open(), data, &secrets);
            assert!(is_locked(&lock.load()), "the passcode decides");
            assert_eq!(lock.unlock(&Passcode::default()), Ok(()));
            assert!(!is_locked(&lock.load()));
            // An account signs in, then the app restarts.
            secrets.set("@carol:example.org/session", "new").unwrap();
            finish_erase_all(data, data, secrets.as_ref(), || panic!("cancelled"));
            for user in [ALICE, "@carol:example.org"] {
                assert!(secrets.get(&format!("{user}/session")).unwrap().is_some());
            }
            assert!(data.join(ACCOUNTS_DIR).join("61").exists());
        }
    }

    #[test]
    fn an_erase_that_started_is_not_cancelled_and_finishes() {
        let secrets = Arc::new(Keyring::default());
        let dir = data(&secrets.inner);
        let data = dir.path();
        request_erase_all(data, secrets.as_ref()).unwrap();
        // Interrupted: everything but the lock is deleted.
        finish_erase_all(data, data, secrets.as_ref(), || false);
        let (lock, inner) = lock_over(set_open(), data, &secrets);
        assert!(is_locked(&lock.load()));
        assert_eq!(lock.unlock(&Passcode::default()), Err(LockError::Erasing));
        assert_eq!(inner.1.load(Ordering::SeqCst), 1, "locked again");
        // Asked again, it does not become one that can be cancelled.
        request_erase_all(data, secrets.as_ref()).unwrap();
        assert_eq!(lock.unlock(&Passcode::default()), Err(LockError::Erasing));
        // Without a passcode left, the app does not open either.
        let (off, _) = lock_over(LockLoad::Off, data, &secrets);
        assert_eq!(off.load(), LockLoad::Damaged);

        finish_erase_all(data, data, secrets.as_ref(), || true);
        assert!(!data.join(MARKER_FILE).exists());
        assert_eq!(lock.unlock(&Passcode::default()), Ok(()));
    }

    #[test]
    fn a_cancel_that_cannot_be_written_keeps_the_app_closed() {
        let secrets = Arc::new(Keyring::default());
        let dir = data(&secrets.inner);
        let data = dir.path();
        // It can be neither removed nor emptied.
        block(&data.join(MARKER_FILE));
        secrets.read_only.store(true, Ordering::SeqCst);
        let (lock, inner) = lock_over(set_open(), data, &secrets);
        assert_eq!(lock.unlock(&Passcode::default()), Err(LockError::Keyring));
        assert_eq!(inner.1.load(Ordering::SeqCst), 1, "locked again");
        assert!(is_locked(&lock.load()));
        // The keyring takes it.
        secrets.read_only.store(false, Ordering::SeqCst);
        assert_eq!(lock.unlock(&Passcode::default()), Ok(()));
        assert!(!is_locked(&lock.load()));
        finish_erase_all(data, data, secrets.as_ref(), || panic!("cancelled"));
        // Nor does it run once the marker can be read again.
        fs::remove_dir_all(data.join(MARKER_FILE)).unwrap();
        let earlier = Request {
            id: "1".to_owned(),
            ..Request::default()
        };
        write_request(data, &earlier).unwrap();
        finish_erase_all(data, data, secrets.as_ref(), || panic!("cancelled"));
        assert!(has_saved_session(data, secrets.as_ref()));
        // The next one the user asks for does, whatever was said of the earlier one.
        secrets.set(&Request::default().done_key(), "done").unwrap();
        request_erase_all(data, secrets.as_ref()).unwrap();
        finish_erase_all(data, data, secrets.as_ref(), || true);
        assert!(!has_saved_session(data, secrets.as_ref()));
    }

    #[test]
    fn an_erase_that_waits_does_not_let_an_unread_lock_open() {
        let secrets = Arc::new(Keyring::default());
        let dir = data(&secrets.inner);
        request_erase_all(dir.path(), secrets.as_ref()).unwrap();
        let unknown = LockLoad::Unreadable { known: false };
        let (lock, _) = lock_over(unknown.clone(), dir.path(), &secrets);
        assert_eq!(lock.load(), LockLoad::Unreadable { known: true });
        // No lock at all: the erase that did not start goes.
        let (off, _) = lock_over(LockLoad::Off, dir.path(), &secrets);
        assert_eq!(off.load(), LockLoad::Off);
        assert_eq!(lock.load(), unknown);
    }

    #[test]
    fn a_lock_that_stays_keeps_the_request_for_the_next_start() {
        let secrets = MemorySecrets::default();
        let dir = data(&secrets);
        request_erase_all(dir.path(), &secrets).unwrap();
        finish_erase_all(dir.path(), dir.path(), &secrets, || false);
        assert!(dir.path().join(MARKER_FILE).exists());
        finish_erase_all(dir.path(), dir.path(), &secrets, || true);
        assert!(!dir.path().join(MARKER_FILE).exists());
    }
}
