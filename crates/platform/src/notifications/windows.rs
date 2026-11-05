//! Notifications on Windows, through WinRT toasts. Notifications are attributed to the
//! app through the AUMID `brand::APP_ID`, which must match the Start menu shortcut made
//! by the installer.

use lattice_core::ports::PortError;

use super::{Dnd, Notification, Notifier, base_notification};

/// Shows notifications as Windows toasts.
///
/// No click callback on Windows yet: the closure given to [`DesktopNotifier::new`] is
/// dropped, so the API matches the other platforms.
pub struct DesktopNotifier {
    dnd: Dnd,
}

impl DesktopNotifier {
    /// Creates a notifier. The click callback is not used on Windows.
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
        let mut note = base_notification(n);
        note.app_id(brand::APP_ID);
        let _handle = note
            .show()
            .map_err(|err| PortError::Failed(format!("cannot show notification: {err}")))?;
        Ok(())
    }

    fn set_dnd(&self, on: bool) {
        self.dnd.set(on);
    }
}
