//! macOS autostart: a Launch Agent (`~/Library/LaunchAgents/<app name>.plist`).
//!
//! Not compiled on Linux: keep it plain, mirror `linux.rs`.

use auto_launch::{AutoLaunchBuilder, MacOSLaunchMode};

use super::AutostartError;

/// The program to launch at login: the executable itself, inside the bundle (launchd runs the
/// Launch Agent's `ProgramArguments`, which cannot be the `.app` directory).
pub fn app_path() -> Result<String, AutostartError> {
    let exe = std::env::current_exe().map_err(|err| AutostartError::Os(err.to_string()))?;
    Ok(exe.to_string_lossy().into_owned())
}

/// Makes a Launch Agent.
pub fn configure(builder: &mut AutoLaunchBuilder) {
    builder.set_macos_launch_mode(MacOSLaunchMode::LaunchAgent);
}
