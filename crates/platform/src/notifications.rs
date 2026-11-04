//! Desktop notifications. Implements the [`Notifier`] port: one notification per
//! new message, with a click callback that opens the room.
//!
//! Platform requirements:
//! - Windows: notifications are attributed to the app through the AUMID
//!   [`brand::APP_ID`], which must match the Start menu shortcut made by the installer.
//! - macOS: notifications are attributed to the app bundle, so they only show from a
//!   packaged `.app` whose bundle identifier is [`brand::APP_ID`].
//! - Click handling (`wait_for_action`) is only wired on Linux and BSD. On Windows and
//!   macOS the notification is shown without a click callback.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lattice_core::ports::PortError;

/// Longest message body shown, in characters. Longer bodies are cut and get `…`.
const MAX_BODY_CHARS: usize = 200;

/// Most click-watcher threads alive at once. Beyond this, notifications are still shown
/// but their click is not handled.
const MAX_WATCHERS: usize = 16;

/// Sound played for a non-silent notification, as the OS names it.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const DEFAULT_SOUND: Option<&str> = Some("message-new-instant");
/// Sound played for a non-silent notification, as the OS names it.
#[cfg(target_os = "windows")]
const DEFAULT_SOUND: Option<&str> = Some("Default");
/// Sound played for a non-silent notification, as the OS names it.
#[cfg(target_os = "macos")]
const DEFAULT_SOUND: Option<&str> = Some("NSUserNotificationDefaultSoundName");
/// Sound played for a non-silent notification, as the OS names it.
#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "windows",
    target_os = "macos"
)))]
const DEFAULT_SOUND: Option<&str> = None;

/// Returns the sound name to set on a notification, or `None` when it must be silent.
fn sound_for(silent: bool) -> Option<&'static str> {
    if silent { None } else { DEFAULT_SOUND }
}

/// Do-not-disturb switch, shared by both notifiers.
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

/// Shows notifications with the OS notification service.
///
/// `on_click` receives the `room_id` of a notification the user clicked (Linux and BSD
/// only, see the module doc).
pub struct DesktopNotifier {
    on_click: Arc<dyn Fn(String) + Send + Sync>,
    dnd: Dnd,
    /// Click-watcher threads alive now, at most [`MAX_WATCHERS`].
    watchers: Arc<AtomicUsize>,
}

impl DesktopNotifier {
    /// Creates a notifier. `on_click` is called with the room id when the user clicks
    /// the notification.
    pub fn new(on_click: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            on_click: Arc::new(on_click),
            dnd: Dnd::default(),
            watchers: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, n: &Notification) -> Result<(), PortError> {
        if self.dnd.is_on() {
            return Ok(());
        }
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
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        note.action("default", "Open");
        #[cfg(target_os = "windows")]
        note.app_id(brand::APP_ID);

        let handle = note
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;

        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            if self.watchers.fetch_add(1, Ordering::AcqRel) >= MAX_WATCHERS {
                self.watchers.fetch_sub(1, Ordering::AcqRel);
                tracing::warn!(
                    room_id = %n.room_id,
                    "too many notifications waiting for a click, this click is not handled"
                );
            } else {
                let on_click = Arc::clone(&self.on_click);
                let watchers = Arc::clone(&self.watchers);
                let room_id = n.room_id.clone();
                let spawned = std::thread::Builder::new()
                    .name("lattice-notification".to_owned())
                    .spawn(move || {
                        handle.wait_for_action(|action| {
                            if action == "default" {
                                on_click(room_id);
                            }
                        });
                        watchers.fetch_sub(1, Ordering::AcqRel);
                    });
                if let Err(err) = spawned {
                    self.watchers.fetch_sub(1, Ordering::AcqRel);
                    tracing::warn!(
                        %err,
                        "cannot watch notification clicks, notification shown without click handling"
                    );
                }
            }
        }
        #[cfg(not(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        )))]
        drop(handle);

        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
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
    fn sound_is_none_when_silent() {
        assert_eq!(sound_for(true), None);
        assert_eq!(sound_for(false), DEFAULT_SOUND);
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
