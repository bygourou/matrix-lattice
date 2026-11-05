//! Desktop notifications. Implements the [`Notifier`] port: one notification per
//! new message, with a click callback that opens the room.
//!
//! This file holds the plain data, the port, the text formatting and the pieces shared
//! by every OS. Each OS has its own file that provides [`DesktopNotifier`]:
//! - `linux.rs`: Linux and the BSDs (click callback through `wait_for_action`).
//! - `macos.rs`: notifications are attributed to the app bundle, so they only show from
//!   a packaged `.app` whose bundle identifier is [`brand::APP_ID`]. No click callback.
//! - `windows.rs`: notifications are attributed through the AUMID [`brand::APP_ID`],
//!   which must match the Start menu shortcut made by the installer. No click callback.

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
mod linux;
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub use linux::DesktopNotifier;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::DesktopNotifier;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::DesktopNotifier;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use lattice_core::ports::PortError;

/// Longest message body shown, in characters. Longer bodies are cut and get `…`.
const MAX_BODY_CHARS: usize = 200;

/// Sound played for a non-silent notification, as the OS names it.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const DEFAULT_SOUND: &str = "message-new-instant";
/// Sound played for a non-silent notification, as the OS names it.
#[cfg(target_os = "windows")]
const DEFAULT_SOUND: &str = "Default";
/// Sound played for a non-silent notification, as the OS names it.
#[cfg(target_os = "macos")]
const DEFAULT_SOUND: &str = "NSUserNotificationDefaultSoundName";

/// Returns the sound name to set on a notification, or `None` when it must be silent.
/// Only the OS `show` implementations use it.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "windows",
    target_os = "macos"
))]
fn sound_for(silent: bool) -> Option<&'static str> {
    if silent { None } else { Some(DEFAULT_SOUND) }
}

/// Do-not-disturb switch, shared by every notifier.
#[derive(Debug, Default)]
struct Dnd(AtomicBool);

impl Dnd {
    fn set(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }

    /// Returns `true` when notifications must not be shown.
    fn is_on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A message to show to the user. Plain data, no matrix types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub room_id: String,
    pub room_name: String,
    pub sender_name: String,
    pub body: String,
    /// Local file with the sender's avatar, if any.
    pub avatar_path: Option<PathBuf>,
    /// When `true`, the notification plays no sound.
    pub silent: bool,
}

/// Shows notifications and handles do-not-disturb. Implemented by [`DesktopNotifier`]
/// and by [`MemoryNotifier`] for tests.
pub trait Notifier: Send + Sync + 'static {
    /// Shows `n`. Returns `Ok` without showing anything while do-not-disturb is on.
    fn show(&self, n: &Notification) -> Result<(), PortError>;

    /// Turns do-not-disturb on or off.
    fn set_dnd(&self, on: bool);
}

/// Returns `(title, body)` for `n`.
///
/// The title is the room name. In a group room the body is prefixed with the sender
/// (`"Alice: hi"`). In a DM, where the room is named after the sender, the body is the
/// message alone. Bodies longer than 200 characters are cut on a character boundary and
/// end with `…`.
pub fn format(n: &Notification) -> (String, String) {
    let body = truncate(&n.body, MAX_BODY_CHARS);
    let body = if n.room_name == n.sender_name {
        body
    } else {
        format!("{}: {body}", n.sender_name)
    };
    (n.room_name.clone(), body)
}

/// Keeps the first `max` characters of `s` and appends `…` when something was cut.
fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((idx, _)) => format!("{}…", &s[..idx]),
        None => s.to_owned(),
    }
}

/// Builds the OS notification fields shared by every platform: title, body, avatar
/// and sound. Each OS `show` adds its own fields and then shows it.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "macos",
    target_os = "windows"
))]
fn base_notification(n: &Notification) -> notify_rust::Notification {
    let (title, body) = format(n);
    let mut note = notify_rust::Notification::new();
    note.appname(brand::APP_NAME).summary(&title).body(&body);
    if let Some(path) = &n.avatar_path {
        match path.to_str() {
            Some(path) => {
                note.image_path(path);
            }
            None => tracing::warn!(
                path = %path.display(),
                "avatar path is not valid UTF-8, notification shown without it"
            ),
        }
    }
    if let Some(sound) = sound_for(n.silent) {
        note.sound_name(sound);
    }
    note
}

/// Keeps shown notifications in memory. For tests and for other crates that need a
/// [`Notifier`] without an OS service.
#[derive(Debug, Default)]
pub struct MemoryNotifier {
    shown: Mutex<Vec<Notification>>,
    dnd: Dnd,
}

impl MemoryNotifier {
    /// Returns the notifications shown so far, oldest first.
    pub fn shown(&self) -> Vec<Notification> {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Notifier for MemoryNotifier {
    fn show(&self, n: &Notification) -> Result<(), PortError> {
        if self.dnd.is_on() {
            return Ok(());
        }
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(n.clone());
        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(room: &str, sender: &str, body: &str) -> Notification {
        Notification {
            room_id: "!room:example.org".to_owned(),
            room_name: room.to_owned(),
            sender_name: sender.to_owned(),
            body: body.to_owned(),
            avatar_path: None,
            silent: false,
        }
    }

    #[test]
    fn format_prefixes_sender_in_group_room() {
        let (title, body) = format(&note("Team", "Alice", "hi"));
        assert_eq!(title, "Team");
        assert_eq!(body, "Alice: hi");
    }

    #[test]
    fn format_dm_omits_sender_prefix() {
        let (title, body) = format(&note("Alice", "Alice", "hi"));
        assert_eq!(title, "Alice");
        assert_eq!(body, "hi");
    }

    #[test]
    fn format_truncates_long_body_on_char_boundary() {
        let long: String = "é".repeat(250);
        let (_, body) = format(&note("Alice", "Alice", &long));
        assert_eq!(body.chars().count(), MAX_BODY_CHARS + 1);
        assert!(body.ends_with('…'));
        assert!(body.starts_with("éé"));

        let short = "a".repeat(MAX_BODY_CHARS);
        let (_, body) = format(&note("Alice", "Alice", &short));
        assert_eq!(body, short);
    }

    #[test]
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "windows",
        target_os = "macos"
    ))]
    fn sound_is_none_when_silent() {
        assert_eq!(sound_for(true), None);
        assert_eq!(sound_for(false), Some(DEFAULT_SOUND));
    }

    #[test]
    fn memory_notifier_records_shown() {
        let notifier = MemoryNotifier::default();
        let n = note("Team", "Alice", "hi");
        assert!(notifier.show(&n).is_ok());
        assert_eq!(notifier.shown(), vec![n]);
    }

    #[test]
    fn memory_notifier_skips_when_dnd() {
        let notifier = MemoryNotifier::default();
        notifier.set_dnd(true);
        assert!(notifier.show(&note("Team", "Alice", "hi")).is_ok());
        assert!(notifier.shown().is_empty());

        notifier.set_dnd(false);
        assert!(notifier.show(&note("Team", "Alice", "hi")).is_ok());
        assert_eq!(notifier.shown().len(), 1);
    }
}
