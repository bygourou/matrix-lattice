//! Runtime configuration injected by `app`. The OS port traits live in
//! [`crate::api::ports`] (part of the contract) and are re-exported here.
//!
//! `core` never depends on `platform`. Implementations live in `platform` (keyring,
//! system browser, …) and `app` injects them through [`CoreConfig`].

use std::path::PathBuf;
use std::sync::Arc;

pub use crate::api::ports::*;

use crate::shared::SharedStores;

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
