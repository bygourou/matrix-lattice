//! Desktop notifications. Implements the [`Notifier`] port: one notification per
//! new message, with a click callback that opens the room.
//!
//! This file holds the plain data, the port, the text formatting and the pieces shared
//! by every OS. Each OS has its own file that provides [`DesktopNotifier`]:
//! - `linux.rs`: Linux and the BSDs (click callback through `wait_for_action`).
//! - `macos.rs`: notifications are attributed to the app bundle, so they only show from
//!   a packaged `.app` whose bundle identifier is [`brand::APP_ID`]. Clicks reach the app
//!   only in that case: otherwise the notification is attributed to Finder and the click
//!   is not routed to us. The notification has an "Open" button: macOS does report a
//!   click, but notify-rust (through mac-notification-sys) only waits for a response when
//!   the notification has an action button. `on_click` gets `"default"` for the body and
//!   for the button alike.
//! - `windows.rs`: notifications are attributed through the AUMID [`brand::APP_ID`],
//!   which must match the Start menu shortcut made by the installer. A body click is
//!   routed back to the app only with that AUMID registered.
//!
//! Each OS notifier waits for its click on a thread of its own, one per shown
//! notification, counted by the `watchers` module (cap: 16 threads).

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

use core_api::ports::PortError;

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

/// Click-watcher bookkeeping for the OS notifiers: a cap on the threads alive at once.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "windows",
    target_os = "macos"
))]
mod watchers {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Most click-watcher threads alive at once. Beyond this, notifications are still shown
    /// but their click is not handled.
    const MAX_WATCHERS: usize = 16;

    /// Counts the click-watcher threads alive now, at most [`MAX_WATCHERS`]. A waiter that
    /// never gets a response keeps its slot for the rest of the session, so after
    /// `MAX_WATCHERS` such waiters clicks are no longer handled.
    #[derive(Debug, Default)]
    pub(super) struct Watchers(Arc<AtomicUsize>);

    impl Watchers {
        /// Takes a slot for a new watcher, or returns `None` when `MAX_WATCHERS` are taken.
        pub(super) fn acquire(&self) -> Option<WatcherSlot> {
            if self.0.fetch_add(1, Ordering::AcqRel) >= MAX_WATCHERS {
                self.0.fetch_sub(1, Ordering::AcqRel);
                return None;
            }
            Some(WatcherSlot(Arc::clone(&self.0)))
        }
    }

    /// A slot taken from [`Watchers`], released when dropped. The watcher thread owns it, so
    /// a thread that never starts, or panics, releases it too.
    #[derive(Debug)]
    pub(super) struct WatcherSlot(Arc<AtomicUsize>);

    impl Drop for WatcherSlot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn watcher_cap_skips_beyond_limit() {
            let watchers = Watchers::default();
            let mut slots: Vec<WatcherSlot> = (0..MAX_WATCHERS)
                .filter_map(|_| watchers.acquire())
                .collect();
            assert_eq!(slots.len(), MAX_WATCHERS);
            assert!(watchers.acquire().is_none());
            assert!(
                watchers.acquire().is_none(),
                "refused attempts take no slot"
            );

            slots.pop();
            assert!(watchers.acquire().is_some());
        }

        #[test]
        fn watcher_slot_released_on_drop() {
            let watchers = Watchers::default();
            let slot = watchers.acquire();
            assert!(slot.is_some());
            drop(slot);

            let all: Vec<WatcherSlot> = (0..MAX_WATCHERS)
                .filter_map(|_| watchers.acquire())
                .collect();
            assert_eq!(all.len(), MAX_WATCHERS);
        }

        #[test]
        fn watcher_slot_released_after_panic() {
            let watchers = Watchers::default();
            let mut held: Vec<WatcherSlot> = (0..MAX_WATCHERS - 1)
                .filter_map(|_| watchers.acquire())
                .collect();
            let slot = watchers.acquire().expect("the last slot is free");
            assert!(watchers.acquire().is_none());

            // The guarded closure owns the slot, as the watcher thread does.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let _slot = slot;
                panic!("watcher panicked");
            }));
            assert!(result.is_err());
            assert!(watchers.acquire().is_some());
            held.clear();
        }
    }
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
    /// Display name of the account that got the message, shown when several accounts are
    /// signed in. `None` for a single account.
    pub account_label: Option<String>,
    /// Matrix user id of that account. Only travels in the click payload, never shown.
    pub account_id: Option<String>,
    /// Matrix event id the click opens the room at. Only travels in the click payload. `None`
    /// opens the room alone.
    pub event_id: Option<String>,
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

/// Separates the account id, the room id and the event id in a click payload. It cannot occur
/// in a Matrix id.
const PAYLOAD_SEP: char = '\u{1f}';

/// The account label without surrounding blanks; `None` when absent or blank.
fn label(n: &Notification) -> Option<&str> {
    n.account_label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
}

/// Linux summary: the title with the account label appended (`"Team · Work"`). The
/// freedesktop summary has no other slot for it.
#[cfg_attr(
    not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )),
    allow(dead_code)
)]
pub fn title_with_account(n: &Notification) -> String {
    let (title, _) = format(n);
    match label(n) {
        Some(label) => format!("{title} · {label}"),
        None => title,
    }
}

/// macOS subtitle and Windows second toast line: the account label alone, `None` without
/// one.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn account_subtitle(n: &Notification) -> Option<String> {
    label(n).map(str::to_owned)
}

/// What a click on a notification opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickTarget {
    /// Matrix user id of the account it was for, when known.
    pub account_id: Option<String>,
    /// The room to open.
    pub room_id: String,
    /// The event to open the room at, if any.
    pub event_id: Option<String>,
}

/// The text an OS notifier hands back when the user clicks `n`: the room id alone (the oldest
/// format), after the account id when there is one, and before the event id when there is one
/// (the account id is then written even when empty). The parts are split by a unit separator.
/// Decode with [`parse_click_payload`].
pub fn click_payload(n: &Notification) -> String {
    let given = |id: &Option<String>| id.clone().filter(|id| !id.is_empty());
    let room = &n.room_id;
    match (given(&n.account_id), given(&n.event_id)) {
        (account, Some(event)) => {
            let account = account.unwrap_or_default();
            format!("{account}{PAYLOAD_SEP}{room}{PAYLOAD_SEP}{event}")
        }
        (Some(account), None) => format!("{account}{PAYLOAD_SEP}{room}"),
        (None, None) => room.clone(),
    }
}

/// Reads a click payload. The older formats, without an event or without an account, read too.
pub fn parse_click_payload(payload: &str) -> ClickTarget {
    let given = |id: &str| (!id.is_empty()).then(|| id.to_owned());
    let mut parts = payload.splitn(3, PAYLOAD_SEP);
    let first = parts.next().unwrap_or_default();
    match parts.next() {
        Some(room) => ClickTarget {
            account_id: given(first),
            room_id: room.to_owned(),
            event_id: parts.next().and_then(given),
        },
        None => ClickTarget {
            account_id: None,
            room_id: first.to_owned(),
            event_id: None,
        },
    }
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
            account_label: None,
            account_id: None,
            event_id: None,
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
    fn title_with_account_appends_label() {
        let mut n = note("Team", "Alice", "hi");
        assert_eq!(title_with_account(&n), "Team");
        n.account_label = Some("  Work ".to_owned());
        assert_eq!(title_with_account(&n), "Team · Work");
        n.account_label = Some("   ".to_owned());
        assert_eq!(title_with_account(&n), "Team");
    }

    #[test]
    fn account_subtitle_is_label_or_none() {
        let mut n = note("Team", "Alice", "hi");
        assert_eq!(account_subtitle(&n), None);
        n.account_label = Some("Work".to_owned());
        assert_eq!(account_subtitle(&n).as_deref(), Some("Work"));
        n.account_label = Some(String::new());
        assert_eq!(account_subtitle(&n), None);
    }

    /// A notification for a click on `account`, the test room and `event`.
    fn click(account: Option<&str>, event: Option<&str>) -> Notification {
        Notification {
            account_id: account.map(str::to_owned),
            event_id: event.map(str::to_owned),
            ..note("Team", "Alice", "hi")
        }
    }

    #[test]
    fn click_payload_round_trips_every_mix_of_parts() {
        for account in [None, Some("@alice:example.org")] {
            for event in [None, Some("$event:example.org")] {
                assert_eq!(
                    parse_click_payload(&click_payload(&click(account, event))),
                    ClickTarget {
                        account_id: account.map(str::to_owned),
                        room_id: "!room:example.org".to_owned(),
                        event_id: event.map(str::to_owned),
                    }
                );
            }
        }
    }

    #[test]
    fn click_payload_without_account_nor_event_is_room_only() {
        assert_eq!(click_payload(&click(None, None)), "!room:example.org");
        assert_eq!(
            click_payload(&click(Some(""), Some(""))),
            "!room:example.org"
        );
    }

    #[test]
    fn click_payload_old_formats_decode() {
        let room_only = ClickTarget {
            account_id: None,
            room_id: "!room:example.org".to_owned(),
            event_id: None,
        };
        assert_eq!(parse_click_payload("!room:example.org"), room_only);
        assert_eq!(parse_click_payload("\u{1f}!room:example.org"), room_only);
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
