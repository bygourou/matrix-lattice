//! Menu-bar icon on macOS (an `NSStatusItem`, through tray-icon), and the Dock icon's reopen.
//! Implements the [`Tray`] port. Element Desktop has no tray on macOS; Lattice has one so the
//! app keeps running when its window closes, as on Linux and Windows (D39).
//!
//! AppKit objects live on the main thread, and tray-icon wants the event loop running before
//! the icon is made. So [`MacTray::new`] only queues the work on the main dispatch queue: it runs
//! once winit runs the application, and every later [`Tray`] call is queued the same way from
//! any thread. A failure there is logged, not returned.
//!
//! A click opens the menu (Show/Hide, Quit), as menu-bar extras do on macOS; the menu events
//! reach the app through the menu handler of [`crate::menu`]. A click on the Dock icon while the
//! window is hidden sends [`TrayEvent::ShowWindow`]: the reopen Apple Event (`kAEReopenApplication`)
//! is handled here, since winit has no hook for `applicationShouldHandleReopen`.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the macOS target
//! on its own (the whole crate needs the macOS SDK for its C dependencies) and has not run on
//! macOS.
//!
//! One tray per process: a second [`MacTray::new`] fails while the first one lives.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;

use core_api::ports::PortError;
use dispatch2::DispatchQueue;
use muda::{Menu, MenuItem, PredefinedMenuItem};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, define_class, msg_send, sel};
use objc2_foundation::{NSAppleEventManager, NSObject};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::icon::{self, IconRgba};
use super::{
    MENU_ID_LOCK, MENU_ID_QUIT, MENU_ID_TOGGLE, Tray, TrayCallback, TrayEvent, TrayLabels,
    TrayState, claim, release,
};

/// Side of the icon in pixels; the menu bar shows it at 22 points, so this is sharp at 2x.
const ICON_SIZE: u32 = 44;

/// `kCoreEventClass` ('aevt') and `kAEReopenApplication` ('rapp'), from the Apple Event headers.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN_APPLICATION: u32 = u32::from_be_bytes(*b"rapp");

/// `true` while a [`MacTray`] is alive.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Where the Dock reopen goes.
static CALLBACK: Mutex<Option<TrayCallback>> = Mutex::new(None);

thread_local! {
    /// The icon, on the main thread. Empty on every other thread.
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    /// The reopen handler: the Apple Event manager does not retain it.
    static REOPEN: RefCell<Option<Retained<ReopenHandler>>> = const { RefCell::new(None) };
}

/// The menu-bar icon. Created with [`MacTray::new`].
#[derive(Debug)]
pub struct MacTray;

impl MacTray {
    /// Queues the icon with its menu (texts of `labels`) and the Dock reopen handler on the main
    /// thread. Fails only when a tray already exists in this process.
    pub fn new(callback: TrayCallback, labels: TrayLabels) -> Result<MacTray, PortError> {
        claim(&ACTIVE)?;
        set_callback(callback);
        // Always queued, even from the main thread: the app calls this before winit runs the
        // application, and both the icon and the reopen handler need it launched.
        DispatchQueue::main().exec_async(move || {
            if let Err(err) = start(&labels) {
                tracing::warn!(%err, "no menu-bar icon");
            }
            install_reopen_handler();
        });
        Ok(MacTray)
    }
}

impl Drop for MacTray {
    fn drop(&mut self) {
        // The slot is released only once the icon is gone, so a new tray cannot be removed by
        // this late cleanup.
        on_main(|| {
            TRAY.with(|cell| drop(cell.take()));
            remove_reopen_handler();
            clear_callback();
            release(&ACTIVE);
        });
    }
}

impl Tray for MacTray {
    fn set_state(&self, state: TrayState, tooltip: &str) -> Result<(), PortError> {
        let tooltip = tooltip.to_owned();
        on_main(move || {
            let applied = with_tray(|tray| {
                tray.set_icon(Some(icon_for(state)?)).map_err(icon_error)?;
                tray.set_tooltip(Some(&tooltip)).map_err(icon_error)
            });
            if let Err(err) = applied {
                tracing::warn!(%err, "cannot update the menu-bar icon");
            }
        });
        Ok(())
    }

    fn set_visible(&self, visible: bool) -> Result<(), PortError> {
        on_main(move || {
            if let Err(err) = with_tray(|tray| tray.set_visible(visible).map_err(icon_error)) {
                tracing::warn!(%err, "cannot show or hide the menu-bar icon");
            }
        });
        Ok(())
    }
}

/// Runs `work` now when this is the main thread, else queues it on the main dispatch queue (it
/// runs once the application's run loop turns).
fn on_main(work: impl FnOnce() + Send + 'static) {
    if MainThreadMarker::new().is_some() {
        work();
    } else {
        DispatchQueue::main().exec_async(work);
    }
}

/// Builds the icon with its menu and keeps it in [`TRAY`]. Main thread only.
fn start(labels: &TrayLabels) -> Result<(), PortError> {
    // Clicks only open the menu; a handler keeps tray-icon from queueing their events forever.
    TrayIconEvent::set_event_handler(Some(|_event: TrayIconEvent| {}));
    let menu = build_menu(labels)?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(true)
        .with_tooltip(brand::APP_NAME)
        .with_icon(icon_for(TrayState::Idle)?)
        .build()
        .map_err(|err| PortError::Failed(format!("cannot create the menu-bar icon: {err}")))?;
    TRAY.with(|cell| *cell.borrow_mut() = Some(tray));
    Ok(())
}

/// Runs `f` on the icon, or fails when there is none on this thread.
fn with_tray(f: impl FnOnce(&TrayIcon) -> Result<(), PortError>) -> Result<(), PortError> {
    TRAY.with(|cell| {
        let guard = cell.borrow();
        match guard.as_ref() {
            Some(tray) => f(tray),
            None => Err(PortError::Unavailable(
                "the menu-bar icon is not created yet".to_owned(),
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

/// Renders the icon for `state` as a tray-icon icon.
fn icon_for(state: TrayState) -> Result<Icon, PortError> {
    let IconRgba {
        width,
        height,
        rgba,
    } = icon::render(state, ICON_SIZE);
    Icon::from_rgba(rgba, width, height)
        .map_err(|err| PortError::Failed(format!("bad menu-bar icon: {err}")))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and `ReopenHandler` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "LatticeReopenHandler"]
    struct ReopenHandler;

    impl ReopenHandler {
        /// The Dock icon was clicked (or the app launched again from Finder) while running.
        #[unsafe(method(handleReopen:withReplyEvent:))]
        fn handle_reopen(&self, _event: &AnyObject, _reply: &AnyObject) {
            emit(TrayEvent::ShowWindow);
        }
    }
);

impl ReopenHandler {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's `init` on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

/// Takes over the reopen Apple Event. Runs on the main thread after the application finished
/// launching, so AppKit's own handler (installed at launch) is replaced, not the other way round.
fn install_reopen_handler() {
    let handler = ReopenHandler::new();
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: `handler` answers `handleReopen:withReplyEvent:` (two object arguments, no
    // result), the signature the manager calls; it is kept alive in `REOPEN` while registered.
    // The class and id are the four-char codes of the reopen event.
    unsafe {
        let _: () = msg_send![
            &*manager,
            setEventHandler: &*handler,
            andSelector: sel!(handleReopen:withReplyEvent:),
            forEventClass: CORE_EVENT_CLASS,
            andEventID: REOPEN_APPLICATION
        ];
    }
    REOPEN.with(|cell| *cell.borrow_mut() = Some(handler));
}

/// Unregisters the reopen handler, if this thread registered one.
fn remove_reopen_handler() {
    let Some(handler) = REOPEN.with(|cell| cell.borrow_mut().take()) else {
        return;
    };
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: removes the registration made by `install_reopen_handler`, before the handler
    // is dropped.
    unsafe {
        let _: () = msg_send![
            &*manager,
            removeEventHandlerForEventClass: CORE_EVENT_CLASS,
            andEventID: REOPEN_APPLICATION
        ];
    }
    drop(handler);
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
    PortError::Failed(format!("cannot build the menu-bar menu: {err}"))
}

fn icon_error(err: tray_icon::Error) -> PortError {
    PortError::Failed(format!("menu-bar icon error: {err}"))
}
