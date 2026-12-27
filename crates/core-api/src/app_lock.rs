//! The app lock (17.12): the passcode that covers the window, for every account of the app. Plain
//! data and the port behind it. It is a privacy screen, not disk encryption: it keeps a passer-by
//! from reading the window, not someone who can read the files or the keyring of the user.
//!
//! The port is implemented by `platform` (the verifier is in the OS keyring) and used by `ui`
//! only: no core knows about the lock, so sync, sends and calls go on while it is closed.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The fewest characters of a passcode.
pub const MIN_PASSCODE_CHARS: usize = 4;

/// A passcode as typed. `Debug` never prints it, and its bytes are overwritten when it is dropped
/// (best effort: the text field and the allocator may have made copies).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Passcode(String);

impl Passcode {
    /// Takes over the typed text.
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The text, for the field that shows it (hidden) and for the verifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether nothing is typed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether it is too short to be set.
    pub fn too_short(&self) -> bool {
        self.0.chars().count() < MIN_PASSCODE_CHARS
    }
}

impl std::fmt::Debug for Passcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passcode(<redacted>)")
    }
}

impl Drop for Passcode {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        // Keeps the compiler from dropping the write to a buffer nobody reads again.
        std::hint::black_box(&bytes);
    }
}

/// When the app locks by itself, and what the desktop shows meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockPolicy {
    /// Lock after this many minutes without input; `None` never does.
    pub idle_minutes: Option<u32>,
    /// Lock when the window is hidden to the tray.
    pub on_hide: bool,
    /// Lock when the window is minimised.
    pub on_minimise: bool,
    /// Start locked.
    pub at_start: bool,
    /// Show no name and no text in the desktop notifications while locked.
    pub hide_notifications: bool,
}

impl LockPolicy {
    /// The idle times offered, in minutes.
    pub const IDLE_MINUTES: [Option<u32>; 5] = [Some(1), Some(5), Some(15), Some(60), None];

    /// The idle time as a duration.
    pub fn idle(self) -> Option<Duration> {
        self.idle_minutes
            .map(|minutes| Duration::from_secs(u64::from(minutes) * 60))
    }
}

impl Default for LockPolicy {
    fn default() -> Self {
        Self {
            idle_minutes: Some(5),
            on_hide: true,
            on_minimise: false,
            at_start: true,
            hide_notifications: true,
        }
    }
}

/// What the store of the lock says at start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockLoad {
    /// No passcode is set (or there is no session left to protect).
    Off,
    /// A passcode is set.
    Set {
        /// The settings of the lock.
        policy: LockPolicy,
        /// Whether the app must start locked: the policy says so, or it was locked when it ended.
        locked: bool,
        /// How long until a passcode can be tried, after too many wrong ones.
        wait: Duration,
    },
    /// A passcode was set, but its verifier is gone or damaged while the sessions are still there.
    /// Nothing can open the lock but signing out.
    Damaged,
    /// The keyring cannot be read now. `known` tells whether a passcode is known to be set.
    Unreadable {
        /// Whether the data directory says that a passcode is set.
        known: bool,
    },
}

/// Why an operation on the lock was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LockError {
    /// The passcode is wrong. `wait` is how long until the next try (zero: now).
    #[error("wrong passcode")]
    Wrong {
        /// How long until the next try.
        wait: Duration,
    },
    /// Too many wrong passcodes: nothing was checked, try again after this long.
    #[error("too many wrong passcodes")]
    Wait(Duration),
    /// The keyring is missing, locked or failing.
    #[error("the system keyring cannot be used")]
    Keyring,
    /// The passcode is right, but an erase of every account has started: the app restarts to finish
    /// it, and does not open before.
    #[error("the accounts are being erased")]
    Erasing,
}

/// The store of the app lock. Every call may block (keyring, key derivation): the UI makes them on
/// `spawn_blocking`.
pub trait AppLock: Send + Sync + 'static {
    /// Reads the lock at start, or again after a keyring failure.
    fn load(&self) -> LockLoad;

    /// Checks `passcode` and records that the app is unlocked.
    fn unlock(&self, passcode: &Passcode) -> Result<(), LockError>;

    /// Sets the first passcode (`current` is then ignored), or replaces it after checking
    /// `current`. The policy is kept, or the default one.
    fn set(&self, current: &Passcode, new: &Passcode) -> Result<LockPolicy, LockError>;

    /// Turns the lock off after checking `current`.
    fn clear(&self, current: &Passcode) -> Result<(), LockError>;

    /// Stores the settings of the lock.
    fn set_policy(&self, policy: LockPolicy) -> Result<(), LockError>;

    /// Notes that the app locks now, before the window is covered: an app that ends right after it
    /// still starts locked. The only call that is quick enough for the UI thread: it creates an
    /// empty file. [`AppLock::mark_locked`] follows, and does it again if it failed.
    fn note_locked(&self);

    /// Records for good that the app is locked, so that a restart does not open it. Does nothing
    /// when the app was unlocked since [`AppLock::note_locked`]. An error means that nothing says
    /// it to the next start: try again.
    fn mark_locked(&self) -> Result<(), LockError>;

    /// Turns the lock off without a passcode. Only once every account is signed out.
    fn forget(&self) -> Result<(), LockError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_passcode() {
        let text = format!("{:?}", Passcode::new("hunter2".to_owned()));
        assert!(!text.contains("hunter2"), "{text}");
    }

    #[test]
    fn length_counts_characters() {
        assert!(Passcode::new("éàü".to_owned()).too_short());
        assert!(!Passcode::new("éàüö".to_owned()).too_short());
    }

    #[test]
    fn policy_reads_an_older_record() {
        let policy: LockPolicy = serde_json::from_str(r#"{"idle_minutes":15}"#).unwrap();
        assert_eq!(policy.idle_minutes, Some(15));
        assert!(policy.at_start && policy.hide_notifications);
    }
}
