//! The store of the app lock (17.12): implements [`AppLock`] over the [`SecretStore`].
//!
//! The keyring holds one record: the salted PBKDF2-HMAC-SHA256 verifier of the passcode, the
//! policy, the wrong tries and whether the app was locked. The data directory holds two empty files:
//! one says that a passcode is set, the other that the app is locked. They answer different failures:
//!
//! - The marker is deleted: the record still locks the app, and the marker is written again.
//! - The record is gone but the marker and a saved session are there: [`LockLoad::Damaged`], the
//!   app stays closed. A keyring that lost everything has no session either: nothing is left to
//!   protect, so the lock is off and the user is not kept out for nothing.
//! - The keyring cannot be read: the marker tells whether to stay closed. The sessions are in the
//!   same keyring, so nothing can be shown meanwhile either.
//! - The app ends before the keyring recorded that it is locked, or the keyring refuses it: the
//!   second file still locks the next start. It is written first and goes only after a right
//!   passcode. Deleted, the record decides alone; left behind without a passcode, it is ignored.
//!
//! Wrong tries are counted before the check, so ending the app in the middle does not save one.
//! The wait runs on the monotonic clock of this process and starts again at each start: neither a
//! restart nor a change of the system clock shortens it.
//!
//! Someone who can use the keyring of the user, or read the memory of the app, is not stopped.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use core_api::app_lock::{AppLock, LockError, LockLoad, LockPolicy, Passcode};
use core_api::ports::{PortError, SecretStore};
use pbkdf2::pbkdf2_hmac;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

/// The keyring entry of the default profile.
const ENTRY: &str = "app-lock-verifier";
/// The marker file, in the data directory.
const MARKER: &str = "app-lock";
/// The file that says the app is locked, in the data directory.
const LOCKED_MARKER: &str = "app-lock-locked";
/// PBKDF2 iterations of a new verifier.
const ITERATIONS: u32 = 600_000;
/// The most iterations accepted from a record: more would hang the check.
const MAX_ITERATIONS: u32 = 10_000_000;
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;
/// Wrong tries before the first wait.
const FREE_TRIES: u32 = 5;
/// The first wait; it doubles at each further wrong try.
const FIRST_WAIT: Duration = Duration::from_secs(30);
/// The longest wait.
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);

/// What the keyring holds, as JSON.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    salt: [u8; SALT_LEN],
    iterations: u32,
    hash: [u8; HASH_LEN],
    #[serde(default)]
    policy: LockPolicy,
    /// Wrong tries since the last right one.
    #[serde(default)]
    failures: u32,
    /// Whether the app was locked when it last wrote this.
    #[serde(default)]
    locked: bool,
}

/// The wait after `failures` wrong tries in a row.
fn wait_after(failures: u32) -> Duration {
    let Some(step) = failures.checked_sub(FREE_TRIES) else {
        return Duration::ZERO;
    };
    2u32.checked_pow(step)
        .and_then(|factor| FIRST_WAIT.checked_mul(factor))
        .map_or(LONGEST_WAIT, |wait| wait.min(LONGEST_WAIT))
}

/// Compares two hashes in a time that does not depend on where they differ.
fn same_hash(a: &[u8; HASH_LEN], b: &[u8; HASH_LEN]) -> bool {
    let diff = a
        .iter()
        .zip(b)
        .fold(0u8, |diff, (a, b)| std::hint::black_box(diff | (a ^ b)));
    std::hint::black_box(diff) == 0
}

fn derive(passcode: &Passcode, salt: &[u8], iterations: u32) -> Zeroizing<[u8; HASH_LEN]> {
    let mut hash = Zeroizing::new([0u8; HASH_LEN]);
    pbkdf2_hmac::<Sha256>(
        passcode.as_str().as_bytes(),
        salt,
        iterations,
        hash.as_mut(),
    );
    hash
}

/// What the store knows, guarded by one mutex: the operations never overlap.
#[derive(Default)]
struct State {
    /// The record, once read or written. A keyring that fails later (it locks with the desktop
    /// session) does not keep the user out.
    record: Option<Record>,
    /// Until when no passcode is checked.
    wait_until: Option<Instant>,
}

impl State {
    fn wait(&self) -> Duration {
        self.wait_until.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(Instant::now())
        })
    }

    fn start_wait(&mut self, failures: u32) -> Duration {
        let wait = wait_after(failures);
        self.wait_until = (!wait.is_zero()).then(|| Instant::now() + wait);
        wait
    }
}

/// Whether a saved session is left in the keyring.
type HasSession = dyn Fn() -> bool + Send + Sync;

/// The app lock over the secret store of the app.
pub struct SecretAppLock {
    secrets: Arc<dyn SecretStore>,
    entry: String,
    marker: PathBuf,
    locked_marker: PathBuf,
    /// Whether the app is locked, as last told by [`AppLock::note_locked`] or a right passcode.
    locked: AtomicBool,
    has_session: Box<HasSession>,
    iterations: u32,
    state: Mutex<State>,
}

impl SecretAppLock {
    /// The lock of the app whose data is in `data_dir`. `profile` names a launch that does not use
    /// the default directories (the keyring is shared by all of them). `has_session` tells whether
    /// the keyring still holds the session of a saved account.
    pub fn new(
        secrets: Arc<dyn SecretStore>,
        data_dir: PathBuf,
        profile: Option<&str>,
        has_session: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            secrets,
            entry: profile.map_or_else(|| ENTRY.to_owned(), |name| format!("{ENTRY}/{name}")),
            marker: data_dir.join(MARKER),
            locked_marker: data_dir.join(LOCKED_MARKER),
            locked: AtomicBool::new(false),
            has_session: Box::new(has_session),
            iterations: ITERATIONS,
            state: Mutex::new(State::default()),
        }
    }

    /// Whether the data directory says that a passcode is set.
    fn marked(&self) -> bool {
        self.marker.exists()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_marker(&self) {
        if self.marked() {
            return;
        }
        if let Err(err) = std::fs::write(&self.marker, b"") {
            tracing::warn!(%err, "cannot write the app lock marker");
        }
    }

    /// Whether the marker is gone.
    fn remove_marker(&self) -> bool {
        removed(&self.marker)
    }

    /// The app is open, or has no passcode: the next start need not be locked. A file that stays
    /// only asks for the passcode once more.
    fn note_open(&self) {
        self.locked.store(false, Ordering::SeqCst);
        removed(&self.locked_marker);
    }

    /// Writes that the app is locked where a power cut does not lose it.
    fn sync_locked_marker(&self) -> std::io::Result<()> {
        std::fs::File::create(&self.locked_marker)?.sync_all()?;
        // The directory too, where the OS can.
        if let Some(dir) = self
            .locked_marker
            .parent()
            .and_then(|dir| std::fs::File::open(dir).ok())
        {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    /// Writes `record` to the keyring, and keeps it even when the keyring refuses it: for what
    /// must hold in this run whatever the keyring does (the wrong tries, locked or not).
    fn save(&self, state: &mut State, record: Record) -> Result<(), LockError> {
        let written = serde_json::to_string(&record)
            .map_err(|err| PortError::Failed(err.to_string()))
            .and_then(|json| self.secrets.set(&self.entry, &json));
        state.record = Some(record);
        written.map_err(keyring)
    }

    /// The record, read from the keyring the first time. `Ok(None)` when there is none.
    fn record(&self, state: &mut State) -> Result<Option<Record>, LockError> {
        if state.record.is_none()
            && let Some(json) = self.secrets.get(&self.entry).map_err(keyring)?
        {
            state.record = parse(&json);
        }
        Ok(state.record.clone())
    }

    /// Checks `passcode` against `record`, counting a wrong try. The count and the wait are the
    /// same whoever asks: the lock screen, or a change of the passcode.
    fn check(
        &self,
        state: &mut State,
        mut record: Record,
        passcode: &Passcode,
    ) -> Result<Record, LockError> {
        let wait = state.wait();
        if !wait.is_zero() {
            return Err(LockError::Wait(wait));
        }
        // Counted first. A keyring that cannot be written keeps the count in memory only.
        record.failures = record.failures.saturating_add(1);
        let _ = self.save(state, record.clone());
        let hash = derive(passcode, &record.salt, record.iterations);
        if !same_hash(&hash, &record.hash) {
            let wait = state.start_wait(record.failures);
            return Err(LockError::Wrong { wait });
        }
        record.failures = 0;
        state.wait_until = None;
        Ok(record)
    }

    fn new_record(&self, passcode: &Passcode, policy: LockPolicy) -> Result<Record, LockError> {
        let mut salt = [0u8; SALT_LEN];
        getrandom::fill(&mut salt).map_err(|err| {
            tracing::warn!(%err, "no random salt");
            LockError::Keyring
        })?;
        Ok(Record {
            salt,
            iterations: self.iterations,
            hash: *derive(passcode, &salt, self.iterations),
            policy,
            failures: 0,
            locked: false,
        })
    }
}

/// Whether the file `path` is gone, once removed.
fn removed(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(%err, "cannot remove an app lock marker");
            false
        }
        _ => true,
    }
}

/// The record of `json`; `None` when it is not one this app wrote.
fn parse(json: &str) -> Option<Record> {
    let record = serde_json::from_str::<Record>(json)
        .ok()
        .filter(|record| (1..=MAX_ITERATIONS).contains(&record.iterations));
    if record.is_none() {
        tracing::warn!("the app lock record is damaged");
    }
    record
}

fn keyring(err: PortError) -> LockError {
    tracing::warn!(%err, "the app lock cannot use the keyring");
    LockError::Keyring
}

impl AppLock for SecretAppLock {
    fn load(&self) -> LockLoad {
        let mut state = self.state();
        if state.record.is_none() {
            match self.secrets.get(&self.entry) {
                Ok(Some(json)) => match parse(&json) {
                    Some(record) => {
                        state.start_wait(record.failures);
                        state.record = Some(record);
                    }
                    // A damaged record never opens the app, whatever the marker says.
                    None => return LockLoad::Damaged,
                },
                Ok(None) if self.marked() && (self.has_session)() => return LockLoad::Damaged,
                Ok(None) => {
                    self.remove_marker();
                    self.note_open();
                    return LockLoad::Off;
                }
                Err(err) => {
                    let known = self.marked();
                    tracing::warn!(%err, known, "the app lock cannot be read");
                    return LockLoad::Unreadable { known };
                }
            }
        }
        self.write_marker();
        match &state.record {
            Some(record) => LockLoad::Set {
                policy: record.policy,
                // A file that cannot be looked for counts as there: the passcode opens the app.
                locked: record.locked
                    || record.policy.at_start
                    || self.locked_marker.try_exists().unwrap_or(true),
                wait: state.wait(),
            },
            None => LockLoad::Off,
        }
    }

    fn unlock(&self, passcode: &Passcode) -> Result<(), LockError> {
        let mut state = self.state();
        let Some(record) = self.record(&mut state)? else {
            return Err(LockError::Keyring);
        };
        let mut record = self.check(&mut state, record, passcode)?;
        record.locked = false;
        // The passcode is right: a keyring that cannot be written does not keep the user out.
        let _ = self.save(&mut state, record);
        self.note_open();
        Ok(())
    }

    fn set(&self, current: &Passcode, new: &Passcode) -> Result<LockPolicy, LockError> {
        let mut state = self.state();
        let old = match self.record(&mut state)? {
            Some(record) => {
                let record = self.check(&mut state, record, current)?;
                let _ = self.save(&mut state, record.clone());
                Some(record)
            }
            None => {
                // Left by an earlier passcode, if it is there.
                self.note_open();
                None
            }
        };
        let policy = old.as_ref().map(|old| old.policy).unwrap_or_default();
        let mut record = self.new_record(new, policy)?;
        // The app may have been locked while this one waited.
        record.locked = old.as_ref().is_some_and(|old| old.locked);
        let written = self.save(&mut state, record.clone());
        // Read back: a keyring that drops what it is given must not leave a lock nobody can open.
        let kept = written.is_ok()
            && matches!(self.secrets.get(&self.entry), Ok(Some(json)) if parse(&json).as_ref() == Some(&record));
        if !kept {
            tracing::warn!("the keyring did not keep the passcode");
            // Nothing changed, as the user is told: what was there comes back in the keyring too,
            // where the new passcode may be after all.
            match old {
                Some(old) => {
                    let _ = self.save(&mut state, old);
                }
                None => {
                    let _ = self.secrets.delete(&self.entry);
                    state.record = None;
                }
            }
            return Err(LockError::Keyring);
        }
        // The marker comes after the record: a stop in between leaves a lock that can be opened.
        self.write_marker();
        Ok(policy)
    }

    fn clear(&self, current: &Passcode) -> Result<(), LockError> {
        let mut state = self.state();
        if let Some(record) = self.record(&mut state)? {
            let record = self.check(&mut state, record, current)?;
            let _ = self.save(&mut state, record);
        }
        drop(state);
        self.forget()
    }

    fn set_policy(&self, policy: LockPolicy) -> Result<(), LockError> {
        let mut state = self.state();
        let Some(record) = self.record(&mut state)? else {
            return Err(LockError::Keyring);
        };
        let old = record.clone();
        let written = self.save(&mut state, Record { policy, ..record });
        if written.is_err() {
            // Told as not changed: a later write must not store it.
            state.record = Some(old);
        }
        written
    }

    fn note_locked(&self) {
        self.locked.store(true, Ordering::SeqCst);
        if let Err(err) = std::fs::File::create(&self.locked_marker) {
            tracing::warn!(%err, "cannot note that the app is locked");
        }
    }

    fn mark_locked(&self) -> Result<(), LockError> {
        let mut state = self.state();
        if !self.locked.load(Ordering::SeqCst) {
            return Ok(());
        }
        let noted = self.sync_locked_marker();
        if let Err(err) = &noted {
            tracing::warn!(%err, "cannot note that the app is locked");
        }
        let stored = match self.record(&mut state) {
            Ok(Some(record)) => self.save(
                &mut state,
                Record {
                    locked: true,
                    ..record
                },
            ),
            // The passcode was removed meanwhile.
            Ok(None) => {
                self.note_open();
                return Ok(());
            }
            Err(err) => Err(err),
        };
        // One of the two is enough for the next start.
        if noted.is_ok() { Ok(()) } else { stored }
    }

    fn forget(&self) -> Result<(), LockError> {
        let mut state = self.state();
        // The marker goes first: a marker alone would close the app for good, while a record alone
        // still locks it and writes the marker again.
        if !self.remove_marker() {
            return Err(LockError::Keyring);
        }
        if let Err(err) = self.secrets.delete(&self.entry) {
            self.write_marker();
            return Err(keyring(err));
        }
        self.note_open();
        *state = State::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct Keyring {
        values: Mutex<HashMap<String, String>>,
        down: AtomicBool,
        drops_writes: AtomicBool,
    }

    impl Keyring {
        fn up(&self) -> Result<(), PortError> {
            if self.down.load(Ordering::SeqCst) {
                return Err(PortError::Unavailable("locked".to_owned()));
            }
            Ok(())
        }
    }

    impl SecretStore for Keyring {
        fn get(&self, key: &str) -> Result<Option<String>, PortError> {
            self.up()?;
            Ok(self.values.lock().unwrap().get(key).cloned())
        }

        fn set(&self, key: &str, value: &str) -> Result<(), PortError> {
            self.up()?;
            if !self.drops_writes.load(Ordering::SeqCst) {
                self.values
                    .lock()
                    .unwrap()
                    .insert(key.to_owned(), value.to_owned());
            }
            Ok(())
        }

        fn delete(&self, key: &str) -> Result<(), PortError> {
            self.up()?;
            self.values.lock().unwrap().remove(key);
            Ok(())
        }
    }

    struct Fixture {
        keyring: Arc<Keyring>,
        dir: tempfile::TempDir,
        session: Arc<AtomicBool>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                keyring: Arc::default(),
                dir: tempfile::tempdir().unwrap(),
                session: Arc::new(AtomicBool::new(true)),
            }
        }

        /// The lock as a new start of the app opens it.
        fn start(&self) -> SecretAppLock {
            let session = Arc::clone(&self.session);
            let mut lock = SecretAppLock::new(
                self.keyring.clone(),
                self.dir.path().to_path_buf(),
                None,
                move || session.load(Ordering::SeqCst),
            );
            lock.iterations = 2;
            lock
        }
    }

    fn code(text: &str) -> Passcode {
        Passcode::new(text.to_owned())
    }

    /// Locks as the app does.
    fn lock_now(lock: &SecretAppLock) -> Result<(), LockError> {
        lock.note_locked();
        lock.mark_locked()
    }

    /// A lock with a passcode that does not lock when the app starts.
    fn open_at_start(app: &Fixture) -> SecretAppLock {
        let lock = app.start();
        lock.set(&code(""), &code("1234")).unwrap();
        lock.set_policy(LockPolicy {
            at_start: false,
            ..LockPolicy::default()
        })
        .unwrap();
        lock
    }

    fn is_locked(load: &LockLoad) -> bool {
        matches!(load, LockLoad::Set { locked: true, .. })
    }

    #[test]
    fn verifier_matches_a_known_pbkdf2_vector() {
        // RFC 7914, section 11: PBKDF2-HMAC-SHA256, "Password", "NaCl", 80000 (first 32 bytes).
        let hash = derive(&code("Password"), b"NaCl", 80_000);
        assert_eq!(hash[..8], [0x4d, 0xdc, 0xd8, 0xf6, 0x0b, 0x98, 0xbe, 0x21]);
        const { assert!(ITERATIONS >= 600_000) };
    }

    #[test]
    fn set_then_restart_asks_for_the_passcode() {
        let app = Fixture::new();
        assert_eq!(app.start().load(), LockLoad::Off);
        app.start().set(&code(""), &code("1234")).unwrap();

        let lock = app.start();
        assert!(is_locked(&lock.load()));
        assert_eq!(
            lock.unlock(&code("4321")),
            Err(LockError::Wrong {
                wait: Duration::ZERO
            })
        );
        assert_eq!(lock.unlock(&code("1234")), Ok(()));
        let stored = app.keyring.values.lock().unwrap()[ENTRY].clone();
        assert!(!stored.contains("1234"), "{stored}");
    }

    #[test]
    fn a_locked_app_starts_locked_whatever_the_policy() {
        let app = Fixture::new();
        let lock = open_at_start(&app);
        assert!(!is_locked(&app.start().load()));
        lock_now(&lock).unwrap();
        assert!(is_locked(&app.start().load()));
        // Without the file, the record still says it.
        std::fs::remove_file(app.dir.path().join(LOCKED_MARKER)).unwrap();
        assert!(is_locked(&app.start().load()));
        let again = app.start();
        again.unlock(&code("1234")).unwrap();
        assert!(!is_locked(&app.start().load()));
    }

    #[test]
    fn deleting_the_marker_does_not_open_the_app() {
        let app = Fixture::new();
        app.start().set(&code(""), &code("1234")).unwrap();
        std::fs::remove_file(app.dir.path().join(MARKER)).unwrap();
        let lock = app.start();
        assert!(is_locked(&lock.load()));
        assert!(lock.marked(), "the marker is written again");
    }

    #[test]
    fn a_missing_record_stays_closed_only_while_a_session_is_left() {
        let app = Fixture::new();
        app.start().set(&code(""), &code("1234")).unwrap();
        app.keyring.values.lock().unwrap().clear();
        assert_eq!(app.start().load(), LockLoad::Damaged);
        app.session.store(false, Ordering::SeqCst);
        assert_eq!(app.start().load(), LockLoad::Off);
        assert!(!app.start().marked());
    }

    #[test]
    fn a_damaged_record_stays_closed_even_without_the_marker() {
        let app = Fixture::new();
        app.keyring.set(ENTRY, "{}").unwrap();
        assert_eq!(app.start().load(), LockLoad::Damaged);
    }

    #[test]
    fn an_unreadable_keyring_says_whether_a_passcode_is_known() {
        let app = Fixture::new();
        app.keyring.down.store(true, Ordering::SeqCst);
        assert_eq!(app.start().load(), LockLoad::Unreadable { known: false });
        app.keyring.down.store(false, Ordering::SeqCst);
        app.start().set(&code(""), &code("1234")).unwrap();
        app.keyring.down.store(true, Ordering::SeqCst);
        let lock = app.start();
        assert_eq!(lock.load(), LockLoad::Unreadable { known: true });
        assert_eq!(lock.unlock(&code("1234")), Err(LockError::Keyring));
        app.keyring.down.store(false, Ordering::SeqCst);
        assert!(is_locked(&lock.load()), "a retry reads it");
    }

    #[test]
    fn a_keyring_that_locks_later_does_not_keep_the_user_out() {
        let app = Fixture::new();
        let lock = app.start();
        lock.set(&code(""), &code("1234")).unwrap();
        app.keyring.down.store(true, Ordering::SeqCst);
        assert_eq!(lock_now(&lock), Ok(()), "the file says it");
        assert_eq!(lock.unlock(&code("1234")), Ok(()));
    }

    #[test]
    fn an_app_that_ends_while_it_locks_starts_locked() {
        let app = Fixture::new();
        // It ended before the keyring was asked.
        open_at_start(&app).note_locked();
        assert!(is_locked(&app.start().load()));
        // The keyring refused.
        let app = Fixture::new();
        let lock = open_at_start(&app);
        app.keyring.down.store(true, Ordering::SeqCst);
        assert_eq!(lock_now(&lock), Ok(()));
        app.keyring.down.store(false, Ordering::SeqCst);
        let again = app.start();
        assert!(is_locked(&again.load()));
        assert!(again.unlock(&code("0000")).is_err());
        assert!(is_locked(&app.start().load()), "a wrong passcode");
        again.unlock(&code("1234")).unwrap();
        assert!(!is_locked(&app.start().load()));
    }

    #[test]
    fn a_lock_recorded_nowhere_is_an_error_until_one_place_takes_it() {
        let app = Fixture::new();
        let lock = open_at_start(&app);
        // A directory in place of the file: it cannot be written.
        std::fs::create_dir(app.dir.path().join(LOCKED_MARKER)).unwrap();
        app.keyring.down.store(true, Ordering::SeqCst);
        assert!(lock_now(&lock).is_err());
        app.keyring.down.store(false, Ordering::SeqCst);
        assert_eq!(lock.mark_locked(), Ok(()));
        std::fs::remove_dir(app.dir.path().join(LOCKED_MARKER)).unwrap();
        assert!(is_locked(&app.start().load()));
    }

    #[test]
    fn a_late_mark_does_not_lock_an_app_unlocked_since() {
        let app = Fixture::new();
        let lock = open_at_start(&app);
        lock.note_locked();
        lock.unlock(&code("1234")).unwrap();
        lock.mark_locked().unwrap();
        assert!(!is_locked(&app.start().load()));
    }

    #[test]
    fn a_locked_file_without_a_passcode_locks_nobody_out() {
        let app = Fixture::new();
        let file = app.dir.path().join(LOCKED_MARKER);
        std::fs::write(&file, b"").unwrap();
        app.keyring.down.store(true, Ordering::SeqCst);
        assert_eq!(app.start().load(), LockLoad::Unreadable { known: false });
        app.keyring.down.store(false, Ordering::SeqCst);
        assert_eq!(app.start().load(), LockLoad::Off);
        assert!(!file.exists());
    }

    #[test]
    fn a_refused_policy_is_not_stored_later() {
        let app = Fixture::new();
        let lock = app.start();
        lock.set(&code(""), &code("1234")).unwrap();
        app.keyring.down.store(true, Ordering::SeqCst);
        let open = LockPolicy {
            at_start: false,
            ..LockPolicy::default()
        };
        assert!(lock.set_policy(open).is_err());
        app.keyring.down.store(false, Ordering::SeqCst);
        lock.unlock(&code("1234")).unwrap();
        assert!(is_locked(&app.start().load()), "it still locks at start");
    }

    #[test]
    fn a_change_of_the_passcode_keeps_the_app_locked() {
        let app = Fixture::new();
        let lock = open_at_start(&app);
        lock_now(&lock).unwrap();
        lock.set(&code("1234"), &code("5678")).unwrap();
        std::fs::remove_file(app.dir.path().join(LOCKED_MARKER)).unwrap();
        assert!(is_locked(&app.start().load()));
    }

    #[test]
    fn a_keyring_that_keeps_nothing_sets_no_lock() {
        let app = Fixture::new();
        app.keyring.drops_writes.store(true, Ordering::SeqCst);
        let lock = app.start();
        assert_eq!(lock.set(&code(""), &code("1234")), Err(LockError::Keyring));
        assert!(!lock.marked());
        assert_eq!(app.start().load(), LockLoad::Off);
    }

    #[test]
    fn waits_grow_after_five_wrong_tries() {
        let secs: Vec<u64> = (4..=12).map(|n| wait_after(n).as_secs()).collect();
        assert_eq!(secs, [0, 30, 60, 120, 240, 480, 900, 900, 900]);
        assert_eq!(wait_after(u32::MAX), LONGEST_WAIT);
    }

    #[test]
    fn the_wait_survives_a_restart_and_refuses_the_right_passcode() {
        let app = Fixture::new();
        let lock = app.start();
        lock.set(&code(""), &code("1234")).unwrap();
        for _ in 0..4 {
            assert_eq!(
                lock.unlock(&code("0000")),
                Err(LockError::Wrong {
                    wait: Duration::ZERO
                })
            );
        }
        // Also counted when the settings ask for the current passcode.
        assert_eq!(
            lock.clear(&code("0000")),
            Err(LockError::Wrong { wait: FIRST_WAIT })
        );
        assert!(matches!(
            lock.unlock(&code("1234")),
            Err(LockError::Wait(_))
        ));

        let lock = app.start();
        let LockLoad::Set { wait, .. } = lock.load() else {
            panic!("the lock is set");
        };
        assert!(wait > FIRST_WAIT - Duration::from_secs(5), "{wait:?}");
        assert!(matches!(
            lock.unlock(&code("1234")),
            Err(LockError::Wait(_))
        ));
        lock.state().wait_until = None;
        assert_eq!(lock.unlock(&code("1234")), Ok(()));
        let LockLoad::Set { wait, .. } = app.start().load() else {
            panic!("the lock is set");
        };
        assert_eq!(wait, Duration::ZERO, "a right passcode forgets the tries");
    }

    #[test]
    fn a_change_and_a_removal_ask_for_the_current_passcode() {
        let app = Fixture::new();
        let lock = app.start();
        lock.set(&code(""), &code("1234")).unwrap();
        let policy = LockPolicy {
            idle_minutes: None,
            ..LockPolicy::default()
        };
        lock.set_policy(policy).unwrap();
        assert!(lock.set(&code("0000"), &code("5678")).is_err());
        assert_eq!(lock.unlock(&code("1234")), Ok(()));
        assert_eq!(lock.set(&code("1234"), &code("5678")), Ok(policy));
        assert!(lock.unlock(&code("1234")).is_err());
        assert!(lock.clear(&code("1234")).is_err());
        assert_eq!(lock.clear(&code("5678")), Ok(()));
        assert_eq!(app.start().load(), LockLoad::Off);
        assert!(!lock.marked());
    }

    #[test]
    fn profiles_have_their_own_passcode() {
        let app = Fixture::new();
        app.start().set(&code(""), &code("1234")).unwrap();
        let other = tempfile::tempdir().unwrap();
        let lock = SecretAppLock::new(
            app.keyring.clone(),
            other.path().to_path_buf(),
            Some("work"),
            || true,
        );
        assert_eq!(lock.load(), LockLoad::Off);
    }
}
