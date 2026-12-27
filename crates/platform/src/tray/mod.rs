//! Tray icon: the icon in the system tray or notification area, with a left click that
//! toggles the window and a menu with Show/Hide, Lock and Quit. Implements the [`Tray`] port.
//! Behaviour follows Element Desktop (`apps/desktop/src/tray.ts`).
//!
//! This file holds the plain data, the port, the close and toggle policies, the procedural
//! icon ([`icon`]) and the pieces shared by every OS. Implementations are per OS, one file
//! per OS like notifications: each OS provides its own [`Tray`]. On macOS it is a menu-bar icon
//! (Element has none there; Lattice keeps running when the window closes, D39). [`NoopTray`]
//! is for builds without the `tray` feature, [`MemoryTray`] for tests.
//!
//! Events (click, menu items) reach the app through a [`TrayCallback`] given to the OS
//! implementation at construction.
//!
//! With the `tray` feature, `linux.rs` (ksni StatusNotifierItem, own thread), `windows.rs` (event loop thread) and
//! `macos.rs` (main dispatch queue, plus the Dock icon's reopen) implement [`Tray`] with
//! tray-icon and muda. The menu texts are not English literals here:
//! the app gives them as [`TrayLabels`] at construction, already translated.

pub mod icon;
#[cfg(all(feature = "tray", target_os = "linux"))]
pub mod linux;
#[cfg(all(feature = "tray", target_os = "macos"))]
pub mod macos;
#[cfg(all(feature = "tray", target_os = "windows"))]
pub mod windows;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};

use core_api::ports::PortError;

use crate::badge::Badge;

/// Device-level settings key for "show the tray icon and hide the window to it on close".
/// Same key as Element Desktop's setting (its store key is `minimizeToTray`). On macOS it is
/// the menu-bar icon.
pub const SETTING_MINIMISE_TO_TRAY: &str = core_api::settings::MINIMISE_TO_TRAY.key;

/// What the tray icon shows. Derived from the unread [`Badge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrayState {
    #[default]
    Idle,
    Unread,
    Highlight,
}

impl TrayState {
    /// Returns the state for `badge`: no unread is [`TrayState::Idle`], a highlight is
    /// [`TrayState::Highlight`], anything else is [`TrayState::Unread`].
    pub fn from_badge(badge: Badge) -> TrayState {
        if badge.count == 0 {
            TrayState::Idle
        } else if badge.highlight {
            TrayState::Highlight
        } else {
            TrayState::Unread
        }
    }
}

/// A user action on the tray, sent to the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Left click, or the "Show/Hide" menu item.
    ToggleWindow,
    /// Show the window without toggling it.
    ShowWindow,
    /// The "Lock" menu item: closes the app lock (17.12).
    Lock,
    /// The "Quit" menu item.
    Quit,
}

/// Texts of the tray menu items. Already translated by the app (its i18n): this module has
/// no English literal of its own, and the menu shows these strings as given. The app passes
/// English ("Show/Hide", "Lock", "Quit") when it has no translation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayLabels {
    /// Text of the "Show/Hide" item.
    pub toggle: String,
    /// Text of the "Lock" item.
    pub lock: String,
    /// Text of the "Quit" item.
    pub quit: String,
}

#[cfg(test)]
impl TrayLabels {
    /// The English labels, for tests.
    pub(crate) fn english() -> Self {
        Self {
            toggle: "Show/Hide".to_owned(),
            lock: "Lock".to_owned(),
            quit: "Quit".to_owned(),
        }
    }
}

/// Menu item id of "Show/Hide" in the tray menu. The app's menu handler routes it with
/// [`event_for_menu_id`].
pub const MENU_ID_TOGGLE: &str = "tray.toggle";
/// Menu item id of "Lock" in the tray menu.
pub const MENU_ID_LOCK: &str = "tray.lock";
/// Menu item id of "Quit" in the tray menu.
pub const MENU_ID_QUIT: &str = "tray.quit";

/// Maps a menu item id to the tray event it sends. Returns `None` for any other id.
pub fn event_for_menu_id(id: &str) -> Option<TrayEvent> {
    match id {
        MENU_ID_TOGGLE => Some(TrayEvent::ToggleWindow),
        MENU_ID_LOCK => Some(TrayEvent::Lock),
        MENU_ID_QUIT => Some(TrayEvent::Quit),
        _ => None,
    }
}

/// Claims the one-tray slot `slot` of the process. Fails when it is already taken.
#[cfg_attr(
    not(all(
        feature = "tray",
        any(target_os = "linux", target_os = "windows", target_os = "macos")
    )),
    allow(dead_code)
)]
pub(crate) fn claim(slot: &AtomicBool) -> Result<(), PortError> {
    if slot.swap(true, Ordering::SeqCst) {
        Err(PortError::Failed("a tray icon already exists".to_owned()))
    } else {
        Ok(())
    }
}

/// Frees the one-tray slot `slot`, after [`claim`].
#[cfg_attr(
    not(all(
        feature = "tray",
        any(target_os = "linux", target_os = "windows", target_os = "macos")
    )),
    allow(dead_code)
)]
pub(crate) fn release(slot: &AtomicBool) {
    slot.store(false, Ordering::SeqCst);
}

/// Receives the [`TrayEvent`]s of an OS tray. Given to the OS implementation at
/// construction.
///
/// It runs on the OS event thread (the ksni D-Bus thread on Linux, the event loop on Windows), so
/// it must return quickly: blocking there freezes the tray. It must not drop the tray that
/// sent the event.
pub type TrayCallback = Arc<dyn Fn(TrayEvent) + Send + Sync>;

/// Shows the tray icon and its tooltip. Implemented per OS, by [`NoopTray`] and by
/// [`MemoryTray`] for tests.
///
/// The calls come from the app thread. The Windows tray applies them on the event-loop
/// thread that created it and fails with [`PortError::Unavailable`] anywhere else. The
/// Linux tray queues them for its tray thread and returns at once, so an error that happens
/// there is logged, not returned.
pub trait Tray: Send + Sync + 'static {
    /// Sets the icon for `state` and the tooltip. The tooltip is the app name, or the
    /// window title when Element shows one (unread count).
    fn set_state(&self, state: TrayState, tooltip: &str) -> Result<(), PortError>;

    /// Shows or hides the tray icon.
    fn set_visible(&self, visible: bool) -> Result<(), PortError>;
}

/// Tray for an OS without one (macOS). Accepts every update and shows nothing.
#[derive(Debug, Default)]
pub struct NoopTray;

impl Tray for NoopTray {
    fn set_state(&self, _state: TrayState, _tooltip: &str) -> Result<(), PortError> {
        Ok(())
    }

    fn set_visible(&self, _visible: bool) -> Result<(), PortError> {
        Ok(())
    }
}

/// One call made on a [`Tray`], as recorded by [`MemoryTray`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayCall {
    SetState { state: TrayState, tooltip: String },
    SetVisible(bool),
}

/// Keeps every call made on it, in order. For tests.
#[derive(Debug, Default)]
pub struct MemoryTray {
    calls: Mutex<Vec<TrayCall>>,
}

impl MemoryTray {
    /// Returns every call made so far, oldest first.
    pub fn calls(&self) -> Vec<TrayCall> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: TrayCall) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl Tray for MemoryTray {
    fn set_state(&self, state: TrayState, tooltip: &str) -> Result<(), PortError> {
        self.record(TrayCall::SetState {
            state,
            tooltip: tooltip.to_owned(),
        });
        Ok(())
    }

    fn set_visible(&self, visible: bool) -> Result<(), PortError> {
        self.record(TrayCall::SetVisible(visible));
        Ok(())
    }
}

/// What the window does when its close button is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Hide the window; the app keeps running in the tray.
    Hide,
    /// Quit the app.
    Quit,
}

/// Returns the action for a close request.
///
/// The window hides only when both `minimise_to_tray` (the [`SETTING_MINIMISE_TO_TRAY`]
/// setting) and `tray_available` are true. Without a tray, closing quits on Windows and
/// Linux, as Element does. On macOS Element hides the app instead
/// (`window-close.ts`, `resolveWindowCloseBehavior` returns hide-app). That is not ported
/// here, since there is no tray on macOS: the app glue (W9) decides.
///
/// Element's `Electron.showTrayIcon` setting creates the tray and writes Element's
/// `minimizeToTray` store key. This policy is stricter than Element, which only checks
/// that the tray exists (`hasTray`): requiring `tray_available` as well is intended.
pub fn on_close_requested(minimise_to_tray: bool, tray_available: bool) -> CloseAction {
    if minimise_to_tray && tray_available {
        CloseAction::Hide
    } else {
        CloseAction::Quit
    }
}

/// What a tray toggle does to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    Show,
    Hide,
}

/// Returns the action for a toggle, as Element's `toggleWin`: a visible, non-minimised,
/// focused window is hidden; any other state is restored, shown and focused.
pub fn toggle_action(
    window_visible: bool,
    window_minimised: bool,
    window_focused: bool,
) -> WindowAction {
    if window_visible && !window_minimised && window_focused {
        WindowAction::Hide
    } else {
        WindowAction::Show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_from_badge_cases() {
        let badge = |count, highlight| Badge { count, highlight };
        assert_eq!(TrayState::from_badge(badge(0, false)), TrayState::Idle);
        assert_eq!(TrayState::from_badge(badge(0, true)), TrayState::Idle);
        assert_eq!(TrayState::from_badge(badge(3, false)), TrayState::Unread);
        assert_eq!(TrayState::from_badge(badge(3, true)), TrayState::Highlight);
        assert_eq!(TrayState::default(), TrayState::Idle);
    }

    #[test]
    fn close_hides_only_with_tray_and_setting() {
        assert_eq!(on_close_requested(true, true), CloseAction::Hide);
        assert_eq!(on_close_requested(true, false), CloseAction::Quit);
        assert_eq!(on_close_requested(false, true), CloseAction::Quit);
        assert_eq!(on_close_requested(false, false), CloseAction::Quit);
    }

    #[test]
    fn toggle_hides_only_when_focused_visible() {
        assert_eq!(toggle_action(true, false, true), WindowAction::Hide);
        assert_eq!(toggle_action(true, false, false), WindowAction::Show);
        assert_eq!(toggle_action(false, false, true), WindowAction::Show);
    }

    #[test]
    fn toggle_shows_when_minimised() {
        assert_eq!(toggle_action(true, true, true), WindowAction::Show);
        assert_eq!(toggle_action(false, true, false), WindowAction::Show);
    }

    #[test]
    fn memory_tray_records_calls() {
        let tray = MemoryTray::default();
        assert!(tray.calls().is_empty());
        assert!(tray.set_visible(true).is_ok());
        assert!(tray.set_state(TrayState::Unread, "Lattice - 2").is_ok());
        assert_eq!(
            tray.calls(),
            vec![
                TrayCall::SetVisible(true),
                TrayCall::SetState {
                    state: TrayState::Unread,
                    tooltip: "Lattice - 2".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn menu_ids_map_to_events() {
        assert_eq!(
            event_for_menu_id(MENU_ID_TOGGLE),
            Some(TrayEvent::ToggleWindow)
        );
        assert_eq!(event_for_menu_id(MENU_ID_LOCK), Some(TrayEvent::Lock));
        assert_eq!(event_for_menu_id(MENU_ID_QUIT), Some(TrayEvent::Quit));
        assert_eq!(event_for_menu_id("menu.app.quit"), None);
    }

    #[test]
    fn english_labels_are_the_element_wording() {
        let labels = TrayLabels::english();
        assert_eq!(labels.toggle, "Show/Hide");
        assert_eq!(labels.quit, "Quit");
    }

    #[test]
    fn one_tray_per_slot() {
        let slot = AtomicBool::new(false);
        assert!(claim(&slot).is_ok());
        assert!(claim(&slot).is_err());
        release(&slot);
        assert!(claim(&slot).is_ok());
    }

    #[test]
    fn noop_tray_accepts_everything() {
        assert!(NoopTray.set_visible(false).is_ok());
        assert!(NoopTray.set_state(TrayState::Highlight, "x").is_ok());
    }
}
