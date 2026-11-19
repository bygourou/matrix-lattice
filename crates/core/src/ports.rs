//! OS ports: the only way `core` reaches the operating system.
//!
//! `core` never depends on `platform`. Implementations live in `platform` (keyring,
//! system browser, …) and `app` injects them through [`CoreConfig`].

use std::path::PathBuf;
use std::sync::Arc;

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
}

impl std::fmt::Debug for CoreConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreConfig")
            .field("data_dir", &self.data_dir)
            .field("cache_dir", &self.cache_dir)
            .finish_non_exhaustive()
    }
}
