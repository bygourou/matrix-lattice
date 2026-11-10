//! Start at login: the OS entry that launches the app when the user logs in. Implements the
//! [`Autostart`] port with `auto-launch`.
//!
//! This file holds the port, the errors, the launch arguments and the pieces shared by every
//! OS: [`SystemAutostart`] (the real entry) and [`MemoryAutostart`] (tests). The per-OS part is
//! the executable to launch and the launch mode, in `linux.rs` (XDG autostart), `macos.rs`
//! (Launch Agent) and `windows.rs` (current-user Run key). Only the file for the target OS is
//! compiled. `macos.rs` and `windows.rs` cannot be built on Linux.
//!
//! The entry opens the profile it was made for. It passes no `--hidden`: the start-minimised
//! setting decides whether the window opens.

use std::sync::Mutex;
use std::sync::PoisonError;

use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use thiserror::Error;

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod os;

/// Errors from the autostart entry.
#[derive(Debug, Error)]
pub enum AutostartError {
    /// This system has no autostart mechanism that Lattice supports.
    #[error("autostart is not supported on this system")]
    Unsupported,
    /// The OS refused or failed the change. The message is the OS error.
    #[error("autostart failed: {0}")]
    Os(String),
}

/// The start-at-login entry. Its calls are blocking (they write files or the registry): call
/// them off the UI thread.
pub trait Autostart: Send + Sync + 'static {
    /// Whether the login entry exists.
    fn is_enabled(&self) -> Result<bool, AutostartError>;

    /// Creates the login entry, or removes it.
    fn set_enabled(&self, enabled: bool) -> Result<(), AutostartError>;
}

/// Arguments of the login launch: `--profile <name>` for an alternate profile, none for the
/// default one.
pub fn launch_args(profile: Option<&str>) -> Vec<String> {
    match profile {
        Some(name) => vec!["--profile".to_owned(), name.to_owned()],
        None => Vec::new(),
    }
}

/// The autostart entry of this OS, made with `auto-launch`.
pub struct SystemAutostart {
    inner: AutoLaunch,
}

impl SystemAutostart {
    /// Describes the entry for this executable, launching `profile` (see [`launch_args`]).
    /// Building it does not touch the OS: only [`Autostart::set_enabled`] writes the entry.
    pub fn new(profile: Option<&str>) -> Result<Self, AutostartError> {
        let app_path = os::app_path()?;
        let args = launch_args(profile);
        let mut builder = AutoLaunchBuilder::new();
        builder
            .set_app_name(brand::APP_NAME)
            .set_app_path(&app_path)
            .set_args(&args);
        os::configure(&mut builder);
        let inner = builder
            .build()
            .map_err(|err| AutostartError::Os(err.to_string()))?;
        Ok(Self { inner })
    }
}

impl Autostart for SystemAutostart {
    fn is_enabled(&self) -> Result<bool, AutostartError> {
        self.inner
            .is_enabled()
            .map_err(|err| AutostartError::Os(err.to_string()))
    }

    fn set_enabled(&self, enabled: bool) -> Result<(), AutostartError> {
        let result = if enabled {
            self.inner.enable()
        } else {
            self.inner.disable()
        };
        result.map_err(|err| AutostartError::Os(err.to_string()))
    }
}

/// Keeps the login entry in memory. For tests. [`MemoryAutostart::failing`] makes every call
/// fail with [`AutostartError::Os`].
#[derive(Debug, Default)]
pub struct MemoryAutostart {
    enabled: Mutex<bool>,
    failing: bool,
}

impl MemoryAutostart {
    /// An autostart whose every call fails.
    pub fn failing() -> Self {
        Self {
            failing: true,
            ..Self::default()
        }
    }

    fn check(&self) -> Result<(), AutostartError> {
        if self.failing {
            Err(AutostartError::Os("test failure".to_owned()))
        } else {
            Ok(())
        }
    }
}

impl Autostart for MemoryAutostart {
    fn is_enabled(&self) -> Result<bool, AutostartError> {
        self.check()?;
        Ok(*self.enabled.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn set_enabled(&self, enabled: bool) -> Result<(), AutostartError> {
        self.check()?;
        *self.enabled.lock().unwrap_or_else(PoisonError::into_inner) = enabled;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_args_with_and_without_profile() {
        assert_eq!(launch_args(Some("work")), ["--profile", "work"]);
        assert!(launch_args(None).is_empty());
    }

    #[test]
    fn memory_autostart_remembers_and_fails_when_asked() {
        let autostart = MemoryAutostart::default();
        assert!(matches!(autostart.is_enabled(), Ok(false)));
        assert!(autostart.set_enabled(true).is_ok());
        assert!(matches!(autostart.is_enabled(), Ok(true)));
        assert!(autostart.set_enabled(false).is_ok());
        assert!(matches!(autostart.is_enabled(), Ok(false)));

        let failing = MemoryAutostart::failing();
        assert!(matches!(failing.is_enabled(), Err(AutostartError::Os(_))));
        assert!(matches!(
            failing.set_enabled(true),
            Err(AutostartError::Os(_))
        ));
    }
}
