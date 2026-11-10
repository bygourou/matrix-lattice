//! Windows autostart: a value in the current user's `Run` registry key. No admin rights needed.
//!
//! Not compiled on Linux: keep it plain, mirror `linux.rs`.

use auto_launch::{AutoLaunchBuilder, WindowsEnableMode};

use super::AutostartError;

/// The program to launch at login: this executable, quoted. auto-launch writes
/// `<path> <args>` to the `Run` value as is, so a path with spaces (`C:\Program Files\…`) needs
/// the quotes.
pub fn app_path() -> Result<String, AutostartError> {
    let exe = std::env::current_exe().map_err(|err| AutostartError::Os(err.to_string()))?;
    Ok(format!("\"{}\"", exe.to_string_lossy()))
}

/// Writes the entry for the current user only.
pub fn configure(builder: &mut AutoLaunchBuilder) {
    builder.set_windows_enable_mode(WindowsEnableMode::CurrentUser);
}
