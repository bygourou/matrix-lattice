//! OS ports: the only way `core` reaches the operating system.
//!
//! `core` never depends on `platform`. Implementations live in `platform` (keyring,
//! system browser, …) and `app` injects them through [`CoreConfig`].

use std::path::PathBuf;
use std::sync::Arc;

use crate::api::calls::ScreenSourceInfo;
use crate::shared::SharedStores;

/// Error from an OS port.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PortError {
    /// The backend is missing (no Secret Service, no URL handler).
    #[error("not available: {0}")]
    Unavailable(String),
    /// The backend is present but the operation failed.
    #[error("{0}")]
    Failed(String),
}

/// Secret storage (OS keyring).
///
/// Calls may block (keyring access): the core calls them from
/// `tokio::task::spawn_blocking`. Keys are namespaced by the caller, for example
/// `"<user_id>/store-passphrase"`.
pub trait SecretStore: Send + Sync + 'static {
    /// Returns the value stored under `key`, or `None` when the key is absent.
    fn get(&self, key: &str) -> Result<Option<String>, PortError>;

    /// Stores `value` under `key`, replacing any previous value.
    fn set(&self, key: &str, value: &str) -> Result<(), PortError>;

    /// Removes `key`. Deleting a missing key is `Ok`.
    fn delete(&self, key: &str) -> Result<(), PortError>;
}

/// Opens a URL in the system browser (SSO/OIDC login, links).
pub trait UrlOpener: Send + Sync + 'static {
    /// Opens `url` with the system handler.
    fn open(&self, url: &url::Url) -> Result<(), PortError>;
}

/// One decoded camera frame, RGBA8, rows packed (stride = `width * 4`).
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, R, G, B, A per pixel, row after row.
    pub data: Vec<u8>,
}

impl std::fmt::Debug for RgbaFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RgbaFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.data.len())
            .finish()
    }
}

/// A running camera capture: the capture stops when this is dropped. The guard is `Sync` so that
/// the futures holding a call (and its captures) by reference stay `Send`.
pub struct CameraCapture(pub Box<dyn Send + Sync>);

impl std::fmt::Debug for CameraCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CameraCapture")
    }
}

/// The system cameras (W8 calls). Implemented in `platform` (nokhwa, own capture thread).
pub trait CameraSource: Send + Sync + 'static {
    /// Starts capturing `device` (an id from the platform camera list; `None` = the first camera)
    /// and sends every decoded frame to `frames` (frames are dropped when the channel is full).
    /// Must not block for long: opening the camera happens on the capture thread, and an open
    /// failure there ends the capture (the `frames` channel closes).
    fn start(
        &self,
        device: Option<&str>,
        frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    ) -> Result<CameraCapture, PortError>;

    /// The cameras as (id, name), the ids `start` accepts; blocking, call it off the async runtime.
    /// Default: none.
    fn devices(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

impl std::fmt::Debug for dyn CameraSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CameraSource")
    }
}

/// A running screen capture: the capture stops when this is dropped. Same guard as [`CameraCapture`].
pub type ScreenCapture = CameraCapture;

/// The system screens and windows that can be shared (W8 calls). Implemented in `platform`.
pub trait ScreenSource: Send + Sync + 'static {
    /// The screens and windows that can be shared now, with the IDs `start` accepts. Blocking: call
    /// it off the async runtime.
    fn sources(&self) -> Vec<ScreenSourceInfo>;

    /// Starts capturing `source` (an ID from `sources`) and sends every decoded frame to `frames`
    /// (frames are dropped when the channel is full). Same contract as [`CameraSource::start`]: the
    /// capture may open on its own thread, and a failure there ends it (the channel closes).
    fn start(
        &self,
        source: &str,
        frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    ) -> Result<ScreenCapture, PortError>;
}

impl std::fmt::Debug for dyn ScreenSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScreenSource")
    }
}

/// Which saved account a core works on: restore, re-authentication and the browser re-login read
/// it, and logout without a client erases it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AccountSlot {
    /// The saved account with this user ID; the others are not read, and not erased by its logout.
    Saved(String),
    /// No saved account: restore answers `LoginRequired` without touching the keyring, and logout
    /// without a client erases nothing.
    Fresh,
    /// The first account of the index (the single-account behaviour; the default).
    #[default]
    FirstSaved,
}

/// Runtime configuration injected by `app`.
#[derive(Clone)]
pub struct CoreConfig {
    /// Holds the matrix-sdk stores, one sub-directory per account.
    pub data_dir: PathBuf,
    /// Media cache directory.
    pub cache_dir: PathBuf,
    /// Secret storage implementation.
    pub secrets: Arc<dyn SecretStore>,
    /// System browser implementation.
    pub url_opener: Arc<dyn UrlOpener>,
    /// Proxy for every Matrix client the core builds, as `http://`, `https://`, `socks5://` or
    /// `socks5h://` URL. Applied when the client is built, so a change needs a restart. `None`
    /// keeps reqwest's defaults: `HTTP_PROXY`, `HTTPS_PROXY` and `NO_PROXY` from the environment,
    /// then the OS proxy settings. An invalid value is logged and ignored.
    pub proxy: Option<String>,
    /// The saved account this core works on; [`AccountSlot::FirstSaved`] keeps the single-account
    /// behaviour.
    pub account: AccountSlot,
    /// The stores and account claims every core of the process shares: build one with
    /// [`SharedStores::new`] and clone it into each core's config.
    pub shared: SharedStores,
}

impl std::fmt::Debug for CoreConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreConfig")
            .field("data_dir", &self.data_dir)
            .field("cache_dir", &self.cache_dir)
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}
