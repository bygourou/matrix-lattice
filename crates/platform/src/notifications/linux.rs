//! Notifications on Linux and the BSDs, through the freedesktop notification service.
//! A click on the notification calls the `on_click` callback with the room id.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lattice_core::ports::PortError;

use super::{Dnd, Notification, Notifier, base_notification};

/// Most click-watcher threads alive at once. Beyond this, notifications are still shown
/// but their click is not handled.
const MAX_WATCHERS: usize = 16;

/// Shows notifications with the freedesktop notification service.
///
/// `on_click` receives the `room_id` of a notification the user clicked.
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
        let mut note = base_notification(n);
        note.action("default", "Open");

        let handle = note
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;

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

        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
}
