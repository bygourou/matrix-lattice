//! Notifications on Linux and the BSDs, through the freedesktop notification service.
//! A click on the notification calls the `on_click` callback with the click payload
//! (see [`click_payload`](super::click_payload)); the account label is appended to the summary.

use std::sync::Arc;

use lattice_core::ports::PortError;

use super::watchers::Watchers;
use super::{Dnd, Notification, Notifier, base_notification, click_payload, title_with_account};

/// Shows notifications with the freedesktop notification service.
///
/// `on_click` receives the click payload of a notification the user clicked.
pub struct DesktopNotifier {
    on_click: Arc<dyn Fn(String) + Send + Sync>,
    dnd: Dnd,
    /// Click-watcher threads alive now, at most `MAX_WATCHERS`.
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
        let mut note = base_notification(n);
        note.summary(&title_with_account(n))
            .action("default", "Open");
        let payload = click_payload(n.account_id.as_deref(), &n.room_id);

        let handle = note
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;

        match self.watchers.acquire() {
            None => tracing::warn!(
                room_id = %n.room_id,
                "too many notifications waiting for a click, this click is not handled"
            ),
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
