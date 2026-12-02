//! macOS badge: the label of the Dock tile (`NSDockTile.badgeLabel`).
//!
//! The Dock badge is text only, so the highlight flag has no effect here. AppKit accepts UI
//! calls on the main thread only: a `set` from another thread (the unread worker) is queued on
//! the main dispatch queue and applied there.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the macOS target
//! on its own (the whole crate needs the macOS SDK for its C dependencies) and has not run on
//! macOS.

use dispatch2::DispatchQueue;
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
        let text = label(badge.count);
        match MainThreadMarker::new() {
            Some(mtm) => show(mtm, text.as_deref()),
            None => DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    show(mtm, text.as_deref());
                }
            }),
        }
        Ok(())
    }
}

/// Sets the Dock tile label, or removes it with `None`. Main thread only.
fn show(mtm: MainThreadMarker, text: Option<&str>) {
    let tile = NSApplication::sharedApplication(mtm).dockTile();
    let text = text.map(NSString::from_str);
    tile.setBadgeLabel(text.as_deref());
}
