//! Linux autostart: an XDG autostart entry (`~/.config/autostart/<app>.desktop`), which the
//! desktop session reads at login. When the app runs from an AppImage, the entry launches the
//! AppImage file (`APPIMAGE`), since the executable inside the mounted image disappears at exit.

use std::path::PathBuf;

use auto_launch::{AutoLaunchBuilder, LinuxLaunchMode};

use super::AutostartError;

/// The program to launch at login.
pub fn app_path() -> Result<String, AutostartError> {
    let path = match std::env::var_os("APPIMAGE") {
        Some(appimage) if !appimage.is_empty() => PathBuf::from(appimage),
        _ => std::env::current_exe().map_err(|err| AutostartError::Os(err.to_string()))?,
    };
    Ok(path.to_string_lossy().into_owned())
}

/// Makes an XDG autostart entry.
pub fn configure(builder: &mut AutoLaunchBuilder) {
    builder.set_linux_launch_mode(LinuxLaunchMode::XdgAutostart);
}
