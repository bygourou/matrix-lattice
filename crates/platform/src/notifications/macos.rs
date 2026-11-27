//! Notifications on macOS, through the notification centre. Notifications are attributed
//! to the app bundle: they only show from a packaged `.app` whose bundle identifier is
//! `brand::APP_ID`. Clicks reach the app only from that bundle.
//!
//! notify-rust sends a macOS notification when its handle is waited on or dropped. The
//! click watcher waits on a thread of its own, which sends the notification and blocks
//! until the user acts on it; the main run loop must keep running for that. A handle
//! dropped on the UI thread (over the watcher cap) is sent on a thread of its own too, so
//! the UI thread does not wait for the delivery.

use std::sync::Arc;

use lattice_core::ports::PortError;

use super::watchers::Watchers;
use super::{Dnd, Notification, Notifier, account_subtitle, base_notification, click_payload};

/// Shows notifications through the macOS notification centre.
///
/// `on_click` receives the click payload of a notification the user clicked.
pub struct DesktopNotifier {
    on_click: Arc<dyn Fn(String) + Send + Sync>,
    dnd: Dnd,
    /// Click-watcher threads alive now, at most 16.
    watchers: Watchers,
}

impl DesktopNotifier {
    /// Creates a notifier. `on_click` is called with the click payload when the user clicks
    /// the notification.
    pub fn new(on_click: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            on_click: Arc::new(on_click),
            dnd: Dnd::default(),
            watchers: Watchers::default(),
        }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, n: &Notification) -> Result<(), PortError> {
        if self.dnd.is_on() {
            return Ok(());
        }
        // The button is what makes notify-rust wait for a click: see the module doc.
        let mut note = base_notification(n);
        if let Some(subtitle) = account_subtitle(n) {
            note.subtitle(&subtitle);
        }
        note.action("default", "Open");
        let payload = click_payload(n.account_id.as_deref(), &n.room_id);

        let handle = note
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;

        match self.watchers.acquire() {
            None => {
                tracing::warn!(
                    room_id = %n.room_id,
                    "too many notifications waiting for a click, this click is not handled"
                );
                // Dropping the handle sends the notification; do it off the UI thread.
                let sent = std::thread::Builder::new()
                    .name("lattice-notification-send".to_owned())
                    .spawn(move || drop(handle));
                if let Err(err) = sent {
                    tracing::warn!(%err, "cannot send notification off the UI thread, sent here");
                }
            }
            Some(slot) => {
                let on_click = Arc::clone(&self.on_click);
                let spawned = std::thread::Builder::new()
                    .name("lattice-notification".to_owned())
                    .spawn(move || {
                        handle.wait_for_action(|action| {
                            if action == "default" {
                                on_click(payload);
                            }
                        });
                        drop(slot);
                    });
                if let Err(err) = spawned {
                    tracing::warn!(
                        %err,
                        "cannot watch notification clicks, notification shown without click handling"
                    );
                }
            }
        }

        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
}
