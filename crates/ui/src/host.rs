//! The interface between the UI and the OS layer. `app` builds a [`Host`] from the platform
//! services and gives it to [`crate::run`]. Plain data and callbacks only: no platform type
//! reaches this crate.

use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

/// Window settings read at start-up.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInit {
    /// Initial width in logical pixels.
    pub width: f32,
    /// Initial height in logical pixels.
    pub height: f32,
    /// Initial position in logical pixels; `None` lets the OS place the window.
    pub position: Option<(f32, f32)>,
    /// Whether the window starts maximised.
    pub maximised: bool,
    /// Whether the window starts hidden (tray start or `--hidden`).
    pub start_hidden: bool,
}

/// Geometry of the main window, reported on move and resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowGeometry {
    /// Left edge in logical pixels; `None` when the platform does not report it.
    pub x: Option<i32>,
    /// Top edge in logical pixels; `None` when the platform does not report it.
    pub y: Option<i32>,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// Whether the window is maximised.
    pub maximised: bool,
}

/// An RGBA8 image read from the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixels, four bytes each (RGBA), `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// An event from the OS layer (tray, second launch) for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// Show the window when hidden, hide it when shown (tray click or menu item).
    ToggleWindow,
    /// Show the window and give it focus.
    ShowWindow,
    /// Quit the app.
    Quit,
    /// Deep links received from the command line or from a second launch.
    DeepLinks(Vec<String>),
}

/// The OS services the UI uses, given to [`crate::run`]. Headless when built with
/// [`Default`]: no events, no-op callbacks, no clipboard image.
pub struct Host {
    /// Window settings read at start-up.
    pub window: WindowInit,
    /// Host events (tray, second instance). Taken once by the subscription.
    pub events: Mutex<Option<mpsc::UnboundedReceiver<HostEvent>>>,
    /// Called on every move or resize of the main window.
    pub on_geometry: Arc<dyn Fn(WindowGeometry) + Send + Sync>,
    /// Called with `(count, highlight)` when the unread state changes.
    pub on_unread: Arc<dyn Fn(u32, bool) + Send + Sync>,
    /// Reads the clipboard image. Blocking: the UI calls it off the UI thread.
    pub read_clipboard_image: Arc<dyn Fn() -> Option<ClipboardImage> + Send + Sync>,
    /// Whether closing the window hides it (the app keeps running) instead of quitting.
    pub close_to_tray: bool,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            window: WindowInit {
                width: 1280.0,
                height: 800.0,
                position: None,
                maximised: false,
                start_hidden: false,
            },
            events: Mutex::new(None),
            on_geometry: Arc::new(|_| {}),
            on_unread: Arc::new(|_, _| {}),
            read_clipboard_image: Arc::new(|| None),
            close_to_tray: false,
        }
    }
}
