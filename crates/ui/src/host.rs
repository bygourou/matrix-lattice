//! The interface between the UI and the OS layer. `app` builds a [`Host`] from the platform
//! services and gives it to [`crate::run`]. Plain data and callbacks only: no platform type
//! reaches this crate.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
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

/// An event from the OS layer (tray, second launch, notification click) for the UI.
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
    /// Show the window and open this room: the user clicked its desktop notification.
    OpenRoom(String),
}

/// A desktop notification the UI asks the OS to show. Plain text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostNotification {
    /// The room the message is in, so a click can open it.
    pub room_id: String,
    /// The room's display name, shown as the title.
    pub room_name: String,
    /// The sender's display name.
    pub sender_name: String,
    /// The message body as plain text.
    pub body: String,
    /// When `true`, the notification plays no sound.
    pub silent: bool,
}

/// The answer of a native file dialog, awaited off the UI thread (`Task::perform`).
pub type DialogFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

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
    /// Called with each desktop notification the UI wants shown. Must not block the UI thread.
    pub on_notification: Arc<dyn Fn(HostNotification) + Send + Sync>,
    /// Whether closing the window hides it (the app keeps running) instead of quitting.
    pub close_to_tray: bool,
    /// Opens the OS file picker with this title; the chosen files, empty when cancelled.
    pub pick_files: Arc<dyn Fn(String) -> DialogFuture<Vec<PathBuf>> + Send + Sync>,
    /// Opens the OS save dialog with `(title, suggested file name)`; `None` when cancelled.
    pub save_file: Arc<dyn Fn(String, String) -> DialogFuture<Option<PathBuf>> + Send + Sync>,
    /// Writes bytes to a path the user chose, readable by the current user only (secrets such
    /// as a recovery key). Blocking: the UI calls it on `spawn_blocking`.
    pub write_private_file: Arc<PrivateFileWriter>,
}

/// Writes a file readable by the current user only: see [`Host::write_private_file`].
pub type PrivateFileWriter = dyn Fn(&Path, &[u8]) -> std::io::Result<()> + Send + Sync;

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
            on_notification: Arc::new(|_| {}),
            close_to_tray: false,
            pick_files: Arc::new(|_| Box::pin(async { Vec::new() })),
            save_file: Arc::new(|_, _| Box::pin(async { None })),
            write_private_file: Arc::new(|path, bytes| std::fs::write(path, bytes)),
        }
    }
}
