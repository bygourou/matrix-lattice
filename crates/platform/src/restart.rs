//! Restarting the app: a new process with the same command line, started once this one has shut
//! down. For the few settings only a new process can apply (the renderer, the network proxy).
//!
//! The caller must drop its single-instance guard and finish its shutdown BEFORE calling
//! [`relaunch`]: otherwise the new process forwards its start to the old one and exits (as for
//! the updater, see `updater::relaunch`).

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What to start: the program, its arguments, and the environment variables to clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The program to run.
    pub program: PathBuf,
    /// Its arguments: the ones this process was started with.
    pub args: Vec<OsString>,
    /// Environment variables the new process must not inherit.
    pub env_remove: Vec<&'static str>,
}

/// The launch that replaces this process. A Linux AppImage starts the AppImage again (the running
/// binary is inside its read-only mount, which goes away with this process); the AppImage runner
/// variables are cleared so that the new one sets its own. Otherwise the running executable
/// starts again. `renderer_var` is [`crate::window::renderer_var_to_clear`].
pub fn plan(
    exe: &Path,
    appimage: Option<OsString>,
    args: impl IntoIterator<Item = OsString>,
    renderer_var: Option<&'static str>,
) -> Launch {
    let mut env_remove: Vec<&'static str> = Vec::new();
    let program = match appimage.filter(|path| !path.is_empty()) {
        Some(path) => {
            env_remove.extend(["APPDIR", "OWD", "ARGV0"]);
            PathBuf::from(path)
        }
        None => exe.to_path_buf(),
    };
    env_remove.extend(renderer_var);
    Launch {
        program,
        args: args.into_iter().collect(),
        env_remove,
    }
}

/// Starts a new instance of the app with the command line of this one. Returns once it is
/// spawned: the caller exits right after.
pub fn relaunch() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let launch = plan(
        &exe,
        std::env::var_os("APPIMAGE"),
        std::env::args_os().skip(1),
        crate::window::renderer_var_to_clear(),
    );
    let mut command = Command::new(&launch.program);
    command.args(&launch.args);
    for name in &launch.env_remove {
        command.env_remove(name);
    }
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_plain_binary_starts_again_with_its_arguments() {
        let launch = plan(
            Path::new("/opt/lattice/lattice"),
            None,
            args(&["--profile", "work"]),
            None,
        );
        assert_eq!(launch.program, PathBuf::from("/opt/lattice/lattice"));
        assert_eq!(launch.args, args(&["--profile", "work"]));
        assert!(launch.env_remove.is_empty());
    }

    #[test]
    fn an_appimage_starts_the_appimage_and_clears_the_runner_variables() {
        let launch = plan(
            Path::new("/tmp/.mount_x/usr/bin/lattice"),
            Some(OsString::from("/home/u/Lattice.AppImage")),
            args(&[]),
            None,
        );
        assert_eq!(launch.program, PathBuf::from("/home/u/Lattice.AppImage"));
        assert_eq!(launch.env_remove, ["APPDIR", "OWD", "ARGV0"]);
    }

    #[test]
    fn an_empty_appimage_variable_is_ignored() {
        let launch = plan(
            Path::new("/bin/lattice"),
            Some(OsString::new()),
            args(&[]),
            None,
        );
        assert_eq!(launch.program, PathBuf::from("/bin/lattice"));
    }

    #[test]
    fn the_renderer_variable_set_by_the_app_is_not_passed_on() {
        let launch = plan(
            Path::new("/bin/lattice"),
            None,
            args(&[]),
            Some("ICED_BACKEND"),
        );
        assert_eq!(launch.env_remove, ["ICED_BACKEND"]);
    }
}
