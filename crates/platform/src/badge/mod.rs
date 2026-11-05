//! Unread badge: the count shown on the app icon (dock tile, taskbar overlay, launcher
//! entry). The caller gives the unread state as plain data ([`Badge`]); each OS turns it
//! into its own badge.
//!
//! This file holds the plain data, the platform-local [`UnreadBadge`] trait, the label
//! formatting and the pieces shared by every OS: [`NoopBadge`] (OS without a badge),
//! [`MemoryBadge`] (tests) and [`Deduplicating`] (skips unchanged updates).
//!
//! The per-OS implementations are in `linux.rs` (Unity launcher entry, D-Bus signal),
//! `macos.rs` (Dock tile label) and `windows.rs` (taskbar overlay icon). Only the file for
//! the target OS is compiled. `macos.rs` and `windows.rs` cannot be built on Linux.

use std::sync::Mutex;
use std::sync::PoisonError;

use lattice_core::ports::PortError;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

/// Largest count shown as a number. Above it the label is `"99+"`.
pub const MAX_LABEL: u32 = 99;

/// The unread state shown on the app icon. Plain data, no OS types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Badge {
    /// Unread messages or rooms, as the caller decides.
    pub count: u32,
    /// `true` when at least one mention or keyword is unread. Shown in red.
    pub highlight: bool,
}

/// Returns the text shown on the badge for `count`: `None` for 0, the number up to
/// [`MAX_LABEL`], then `"99+"`.
pub fn label(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=MAX_LABEL => Some(count.to_string()),
        _ => Some(format!("{MAX_LABEL}+")),
    }
}

/// Sets the unread badge of the app icon. Implemented per OS, by [`NoopBadge`] and by
/// [`MemoryBadge`] for tests.
///
/// Callers do not dedupe: an unchanged badge may be set again and again, so
/// implementations should skip no-op updates (see [`Deduplicating`]).
pub trait UnreadBadge: Send + Sync + 'static {
    /// Shows `badge` on the app icon.
    fn set(&self, badge: Badge) -> Result<(), PortError>;
}

/// Badge for an OS without one. Accepts every update and shows nothing.
#[derive(Debug, Default)]
pub struct NoopBadge;

impl UnreadBadge for NoopBadge {
    fn set(&self, _badge: Badge) -> Result<(), PortError> {
        Ok(())
    }
}

/// Keeps every badge set, in order. For tests.
#[derive(Debug, Default)]
pub struct MemoryBadge {
    history: Mutex<Vec<Badge>>,
}

impl MemoryBadge {
    /// Returns the last badge set, if any.
    pub fn last(&self) -> Option<Badge> {
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .copied()
    }

    /// Returns every badge set so far, oldest first.
    pub fn history(&self) -> Vec<Badge> {
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl UnreadBadge for MemoryBadge {
    fn set(&self, badge: Badge) -> Result<(), PortError> {
        self.history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(badge);
        Ok(())
    }
}

/// Wraps a badge and forwards to it only when the badge differs from the last one that
/// was set successfully. The first call always goes through, since the OS state is
/// unknown until then. After an error the OS state is unknown again, so the memory is
/// cleared and the next call goes through even if it equals the failed one.
#[derive(Debug)]
pub struct Deduplicating<B: UnreadBadge> {
    inner: B,
    last: Mutex<Option<Badge>>,
}

impl<B: UnreadBadge> Deduplicating<B> {
    /// Wraps `inner`.
    pub fn new(inner: B) -> Self {
        Self {
            inner,
            last: Mutex::new(None),
        }
    }
}

impl<B: UnreadBadge> UnreadBadge for Deduplicating<B> {
    fn set(&self, badge: Badge) -> Result<(), PortError> {
        // The lock is held across the inner call so two concurrent sets cannot
        // interleave and leave the OS on an older badge.
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if *last == Some(badge) {
            return Ok(());
        }
        match self.inner.set(badge) {
            Ok(()) => {
                *last = Some(badge);
                Ok(())
            }
            Err(err) => {
                *last = None;
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    fn badge(count: u32, highlight: bool) -> Badge {
        Badge { count, highlight }
    }

    /// Fails the first `set`, then delegates to a [`MemoryBadge`].
    #[derive(Debug, Default)]
    struct FailFirst {
        calls: AtomicUsize,
        inner: MemoryBadge,
    }

    impl UnreadBadge for FailFirst {
        fn set(&self, badge: Badge) -> Result<(), PortError> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(PortError::Failed("badge backend busy".to_owned()));
            }
            self.inner.set(badge)
        }
    }

    /// Fails every `set` while `fail` is `true`, then delegates to a [`MemoryBadge`].
    #[derive(Debug, Default)]
    struct Toggle {
        fail: AtomicBool,
        inner: MemoryBadge,
    }

    impl UnreadBadge for Toggle {
        fn set(&self, badge: Badge) -> Result<(), PortError> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(PortError::Failed("badge backend busy".to_owned()));
            }
            self.inner.set(badge)
        }
    }

    #[test]
    fn label_zero_is_none() {
        assert_eq!(label(0), None);
        assert_eq!(label(1).as_deref(), Some("1"));
        assert_eq!(label(99).as_deref(), Some("99"));
    }

    #[test]
    fn label_caps_at_99_plus() {
        assert_eq!(label(100).as_deref(), Some("99+"));
        assert_eq!(label(u32::MAX).as_deref(), Some("99+"));
    }

    #[test]
    fn memory_badge_records_history() {
        let memory = MemoryBadge::default();
        assert_eq!(memory.last(), None);
        assert!(memory.set(badge(1, false)).is_ok());
        assert!(memory.set(badge(2, true)).is_ok());
        assert_eq!(memory.last(), Some(badge(2, true)));
        assert_eq!(memory.history(), vec![badge(1, false), badge(2, true)]);
    }

    #[test]
    fn noop_badge_accepts_everything() {
        assert!(NoopBadge.set(badge(5, true)).is_ok());
    }

    #[test]
    fn dedup_skips_unchanged() {
        let dedup = Deduplicating::new(MemoryBadge::default());
        assert!(dedup.set(badge(3, false)).is_ok());
        assert!(dedup.set(badge(3, false)).is_ok());
        assert!(dedup.set(badge(3, false)).is_ok());
        assert_eq!(dedup.inner.history(), vec![badge(3, false)]);

        assert!(dedup.set(badge(4, false)).is_ok());
        assert_eq!(
            dedup.inner.history(),
            vec![badge(3, false), badge(4, false)]
        );
    }

    #[test]
    fn dedup_retries_after_error() {
        let dedup = Deduplicating::new(FailFirst::default());
        assert!(dedup.set(badge(1, false)).is_err());
        assert!(dedup.set(badge(1, false)).is_ok());
        assert!(dedup.set(badge(1, false)).is_ok());

        assert_eq!(dedup.inner.calls.load(Ordering::SeqCst), 2);
        assert_eq!(dedup.inner.inner.history(), vec![badge(1, false)]);
    }

    #[test]
    fn error_then_same_value_is_forwarded_again() {
        let dedup = Deduplicating::new(Toggle::default());
        assert!(dedup.set(badge(1, false)).is_ok());
        dedup.inner.fail.store(true, Ordering::SeqCst);
        assert!(dedup.set(badge(2, false)).is_err());
        dedup.inner.fail.store(false, Ordering::SeqCst);
        // Same as the last successful badge, but the OS state is unknown after the error.
        assert!(dedup.set(badge(1, false)).is_ok());

        assert_eq!(
            dedup.inner.inner.history(),
            vec![badge(1, false), badge(1, false)]
        );
    }

    #[test]
    fn dedup_forwards_highlight_change() {
        let dedup = Deduplicating::new(MemoryBadge::default());
        assert!(dedup.set(badge(2, false)).is_ok());
        assert!(dedup.set(badge(2, true)).is_ok());
        assert!(dedup.set(badge(2, true)).is_ok());
        assert_eq!(dedup.inner.history(), vec![badge(2, false), badge(2, true)]);
    }
}
