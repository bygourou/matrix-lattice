//! Tray icon on Windows, through tray-icon's Win32 backend. Implements the [`Tray`] port.
//!
//! Not compiled on Linux. It was type-checked with clippy for the Windows target on its own (the
//! whole crate needs the Windows SDK for its C dependencies) and has not run on Windows. It
//! mirrors `linux.rs`, without the GTK thread.
//!
//! [`WindowsTray::new`] must run on the thread that runs the window event loop (winit, iced):
//! tray-icon sends its events through that loop. The icon is not `Send`, so it lives in a
//! thread-local of that thread. [`Tray`] calls from another thread (the unread worker) are kept
//! in [`PENDING`] and applied by a Win32 timer on the icon's thread, which the event loop runs
//! every [`APPLY_EVERY_MS`]. Dropping the tray
//! on another thread does not remove the icon: it stays visible, without a callback, until
//! the creating thread drops it or creates a new tray.
//!
//! A left click (button released) toggles the window. A double click sends two such clicks,
//! so it toggles the window twice. A right click opens the menu.
//!
//! One tray per process: a second [`WindowsTray::new`] fails while the first one lives.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;

use core_api::ports::PortError;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::icon::{self, IconRgba};
use super::{
    MENU_ID_LOCK, MENU_ID_QUIT, MENU_ID_TOGGLE, Tray, TrayCallback, TrayEvent, TrayLabels,
    TrayState, claim, release,
};

/// Side of the icon in pixels. Windows scales it to the DPI.
const ICON_SIZE: u32 = 32;

/// `true` while a [`WindowsTray`] is alive.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Where click events go. tray-icon keeps only the first event handler of the process, so
/// the handler reads the callback from here rather than capture it.
static CALLBACK: Mutex<Option<TrayCallback>> = Mutex::new(None);

/// How often the icon's thread applies the changes asked from other threads.
const APPLY_EVERY_MS: u32 = 250;

/// Changes asked from a thread other than the icon's, applied by [`apply_pending`].
static PENDING: Mutex<Pending> = Mutex::new(Pending {
    state: None,
    visible: None,
});

/// The latest change of each kind; an older one is overwritten.
struct Pending {
    state: Option<(TrayState, String)>,
    visible: Option<bool>,
}

thread_local! {
    /// The icon, on the thread that created it. Empty on every other thread.
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    /// The id of the timer that applies [`PENDING`], on the icon's thread; 0 for none.
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

/// Tray icon on the event loop thread. Created with [`WindowsTray::new`].
#[derive(Debug)]
pub struct WindowsTray;

impl WindowsTray {
    /// Shows the icon and its menu, with the texts of `labels`. Call it on the thread that runs
    /// the event loop. Fails when the icon cannot be created or when a tray already exists in
    /// this process.
    pub fn new(callback: TrayCallback, labels: TrayLabels) -> Result<WindowsTray, PortError> {
        claim(&ACTIVE)?;
        set_callback(callback);
        let tray = start(&labels);
        if tray.is_err() {
            clear_callback();
            release(&ACTIVE);
        }
        tray
    }
}

impl Drop for WindowsTray {
    fn drop(&mut self) {
        // Removes the icon and its timer only on the thread that created them.
        TRAY.with(|cell| drop(cell.take()));
        let timer = TIMER.with(|cell| cell.replace(0));
        if timer != 0 {
            // SAFETY: the thread timer set by `start` on this thread.
            let _ = unsafe { KillTimer(None, timer) };
        }
        clear_callback();
        release(&ACTIVE);
    }
}

impl Tray for WindowsTray {
    fn set_state(&self, state: TrayState, tooltip: &str) -> Result<(), PortError> {
        if on_icon_thread() {
            apply_state(state, tooltip)
        } else {
            pending().state = Some((state, tooltip.to_owned()));
            Ok(())
        }
    }

    fn set_visible(&self, visible: bool) -> Result<(), PortError> {
        if on_icon_thread() {
            with_tray(|tray| tray.set_visible(visible).map_err(icon_error))
        } else {
            pending().visible = Some(visible);
            Ok(())
        }
    }
}

fn pending() -> std::sync::MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the icon lives on this thread.
fn on_icon_thread() -> bool {
    TRAY.with(|cell| cell.borrow().is_some())
}

fn apply_state(state: TrayState, tooltip: &str) -> Result<(), PortError> {
    with_tray(|tray| {
        tray.set_icon(Some(icon_for(state)?)).map_err(icon_error)?;
        tray.set_tooltip(Some(tooltip)).map_err(icon_error)
    })
}

/// Timer callback on the icon's thread: applies the changes other threads asked for.
unsafe extern "system" fn apply_pending(_hwnd: HWND, _message: u32, _id: usize, _time: u32) {
    let (state, visible) = {
        let mut pending = pending();
        (pending.state.take(), pending.visible.take())
    };
    if let Some((state, tooltip)) = state
        && let Err(err) = apply_state(state, &tooltip)
    {
        tracing::warn!(%err, "cannot update the tray icon");
    }
    if let Some(visible) = visible
        && let Err(err) = with_tray(|tray| tray.set_visible(visible).map_err(icon_error))
    {
        tracing::warn!(%err, "cannot show or hide the tray icon");
    }
}

/// Builds the icon with its menu and keeps it in [`TRAY`].
fn start(labels: &TrayLabels) -> Result<WindowsTray, PortError> {
    install_event_handler();
    let menu = build_menu(labels)?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        // Left click toggles the window; only the right click opens the menu.
        .with_menu_on_left_click(false)
        .with_tooltip(brand::APP_NAME)
        .with_icon(icon_for(TrayState::Idle)?)
        .build()
        .map_err(|err| PortError::Failed(format!("cannot create the tray icon: {err}")))?;
    TRAY.with(|cell| *cell.borrow_mut() = Some(tray));
    // SAFETY: a thread timer (no window) with a callback; this thread runs the event loop, whose
    // message dispatch calls it. Killed in `Drop` on this thread.
    let timer = unsafe { SetTimer(None, 0, APPLY_EVERY_MS, Some(apply_pending)) };
    if timer == 0 {
        tracing::warn!("no tray timer: unread changes will not reach the tray icon");
    }
    TIMER.with(|cell| cell.set(timer));
    Ok(WindowsTray)
}

/// Runs `f` on the icon of this thread, or fails when there is none here.
fn with_tray(f: impl FnOnce(&TrayIcon) -> Result<(), PortError>) -> Result<(), PortError> {
    TRAY.with(|cell| {
        let guard = cell.borrow();
        match guard.as_ref() {
            Some(tray) => f(tray),
            None => Err(PortError::Unavailable(
                "the tray icon is not on the thread that created it".to_owned(),
            )),
        }
    })
}

/// Builds the menu: the toggle and lock items, a separator, the quit item, with the texts of `labels`.
fn build_menu(labels: &TrayLabels) -> Result<Menu, PortError> {
    let menu = Menu::new();
    let show_hide = MenuItem::with_id(MENU_ID_TOGGLE, &labels.toggle, true, None);
    let lock = MenuItem::with_id(MENU_ID_LOCK, &labels.lock, true, None);
    let quit = MenuItem::with_id(MENU_ID_QUIT, &labels.quit, true, None);
    let separator = PredefinedMenuItem::separator();
    menu.append(&show_hide).map_err(menu_error)?;
    menu.append(&lock).map_err(menu_error)?;
    menu.append(&separator).map_err(menu_error)?;
    menu.append(&quit).map_err(menu_error)?;
    Ok(menu)
}

/// Routes tray-icon click events to the callback. Menu events reach the app through the
/// menu handler of [`crate::menu`]. A later handler is a no-op, so this one reads
/// [`CALLBACK`].
fn install_event_handler() {
    TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
        let mapped = match event {
            TrayIconEvent::Click {
                button,
                button_state,
                ..
            } => event_for_click(button, button_state),
            _ => None,
        };
        if let Some(tray_event) = mapped {
            emit(tray_event);
        }
    }));
}

/// Renders the icon for `state` as a tray-icon icon.
fn icon_for(state: TrayState) -> Result<Icon, PortError> {
    let IconRgba {
        width,
        height,
        rgba,
    } = icon::render(state, ICON_SIZE);
    Icon::from_rgba(rgba, width, height)
        .map_err(|err| PortError::Failed(format!("bad tray icon: {err}")))
}

/// Maps a click to the event it sends: only a left button release toggles the window.
fn event_for_click(button: MouseButton, state: MouseButtonState) -> Option<TrayEvent> {
    match (button, state) {
        (MouseButton::Left, MouseButtonState::Up) => Some(TrayEvent::ToggleWindow),
        _ => None,
    }
}

fn set_callback(callback: TrayCallback) {
    *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = Some(callback);
}

fn clear_callback() {
    *CALLBACK.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Passes `event` to the current callback, if any.
fn emit(event: TrayEvent) {
    let callback = CALLBACK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if let Some(callback) = callback {
        callback(event);
    }
}

fn menu_error(err: muda::Error) -> PortError {
    PortError::Failed(format!("cannot build the tray menu: {err}"))
}

fn icon_error(err: tray_icon::Error) -> PortError {
    PortError::Failed(format!("tray icon error: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_builds_for_every_state() {
        for state in [TrayState::Idle, TrayState::Unread, TrayState::Highlight] {
            assert!(icon_for(state).is_ok(), "{state:?}");
        }
    }

    #[test]
    fn only_left_click_release_toggles() {
        assert_eq!(
            event_for_click(MouseButton::Left, MouseButtonState::Up),
            Some(TrayEvent::ToggleWindow)
        );
        assert_eq!(
            event_for_click(MouseButton::Left, MouseButtonState::Down),
            None
        );
        assert_eq!(
            event_for_click(MouseButton::Right, MouseButtonState::Up),
            None
        );
        assert_eq!(
            event_for_click(MouseButton::Middle, MouseButtonState::Up),
            None
        );
    }
}
