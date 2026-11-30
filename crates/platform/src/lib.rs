//! OS integration behind the `core` ports. The only crate with `#[cfg(target_os)]`
//! and `unsafe`.

#[cfg(feature = "audio")]
pub mod audio;
pub mod autostart;
pub mod badge;
pub mod cli;
pub mod clipboard;
pub mod config;
pub mod devices;
pub mod dialogs;
pub mod geolocation;
pub mod instance;
pub mod logging;
pub mod memory;
pub mod menu;
pub mod notifications;
pub mod open;
pub mod paths;
pub mod rageshake;
pub mod restart;
pub mod secrets;
pub mod spellcheck;
pub mod tray;
#[cfg(feature = "updater")]
pub mod updater;
pub mod window;
