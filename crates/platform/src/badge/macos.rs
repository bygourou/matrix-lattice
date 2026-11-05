//! macOS badge: the label of the Dock tile (`NSDockTile.badgeLabel`).
//!
//! The Dock badge is text only, so the highlight flag has no effect here. AppKit accepts
//! UI calls on the main thread only: `set` returns [`PortError::Unavailable`] anywhere
//! else.
//!
//! This file cannot be compiled on Linux. It is checked only by CI on macOS runners, and
//! it has no unit tests of its own.

use lattice_core::ports::PortError;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;

use super::Badge;
use super::UnreadBadge;
use super::label;

/// Dock tile badge of the running application.
#[derive(Debug, Default)]
pub struct DockBadge;

impl DockBadge {
    /// Creates the badge. The Dock tile is looked up on each [`UnreadBadge::set`].
    pub fn new() -> Self {
        Self
    }
}

impl UnreadBadge for DockBadge {
    fn set(&self, badge: Badge) -> Result<(), PortError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            PortError::Unavailable("the dock badge must be set on the main thread".to_owned())
        })?;
        let tile = NSApplication::sharedApplication(mtm).dockTile();
        let text = label(badge.count).map(|text| NSString::from_str(&text));
        tile.setBadgeLabel(text.as_deref());
        Ok(())
    }
}
