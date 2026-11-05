//! Notifications on macOS, through the notification centre. Notifications are attributed
//! to the app bundle: they only show from a packaged `.app` whose bundle identifier is
//! `brand::APP_ID`.

use lattice_core::ports::PortError;

use super::{Dnd, Notification, Notifier, base_notification};

/// Shows notifications through the macOS notification centre.
///
/// No click callback on macOS yet: the closure given to [`DesktopNotifier::new`] is
/// dropped, so the API matches the other platforms.
pub struct DesktopNotifier {
    dnd: Dnd,
}

impl DesktopNotifier {
    /// Creates a notifier. The click callback is not used on macOS.
    pub fn new(_on_click: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            dnd: Dnd::default(),
        }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, n: &Notification) -> Result<(), PortError> {
        if self.dnd.is_on() {
            return Ok(());
        }
        let _handle = base_notification(n)
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;
        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
}
