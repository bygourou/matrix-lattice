//! Notifications on Windows, through WinRT toasts. Notifications are attributed to the
//! app through the AUMID `brand::APP_ID`, which must match the Start menu shortcut made
//! by the installer. A click on the toast body is routed back to the app only with that
//! AUMID registered; the click watcher then calls `on_click` with the click payload. The
//! account label goes on the toast's second line (its subtitle slot).

use std::sync::Arc;

use lattice_core::ports::PortError;
use notify_rust::NotificationResponse;

use super::watchers::Watchers;
use super::{Dnd, Notification, Notifier, account_subtitle, base_notification, click_payload};

/// Shows notifications as Windows toasts.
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
        note.app_id(brand::APP_ID);
        if let Some(subtitle) = account_subtitle(n) {
            note.subtitle(&subtitle);
        }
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
                        // wait_for_action would report a body click as "__closed" on
                        // Windows, so the typed response is used instead.
                        let waited = handle.wait_for_response(|response: &NotificationResponse| {
                            if response.is_default_action() {
                                on_click(payload);
                            }
                        });
                        if let Err(err) = waited {
                            tracing::warn!(%err, "cannot read the notification response");
                        }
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
