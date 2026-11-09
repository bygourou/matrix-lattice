//! Application directories: config, data, cache and logs, optionally per profile.

use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use lattice_core::ports::PortError;

/// Directories used by the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// Persistent data (matrix-sdk stores, one sub-directory per account).
    pub data_dir: PathBuf,
    /// Disposable cache (media).
    pub cache_dir: PathBuf,
    /// Log files.
    pub log_dir: PathBuf,
}

impl AppPaths {
    /// Creates all three directories if they do not exist.
    pub fn create_all(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.log_dir)
    }
}

fn project_dirs() -> Result<ProjectDirs, PortError> {
    ProjectDirs::from(brand::ORG_QUALIFIER, brand::ORG_NAME, brand::APP_NAME)
        .ok_or_else(|| PortError::Unavailable("no home directory".into()))
}

/// Returns the platform's standard directories for the application
/// (`brand::APP_NAME`). Fails with `Unavailable` when no home directory can be found.
pub fn system() -> Result<AppPaths, PortError> {
    let dirs = project_dirs()?;
    Ok(AppPaths {
        data_dir: dirs.data_dir().to_path_buf(),
        cache_dir: dirs.cache_dir().to_path_buf(),
        log_dir: dirs.data_local_dir().join("logs"),
    })
}

/// Returns the standard directories for `--profile <name>` (or [`system`] when `None`).
/// Each directory gets a `profile-<name>` sub-directory, so profiles never share state.
/// Fails with `Failed` when the name is empty or has characters other than
/// `[A-Za-z0-9_-]`.
pub fn for_profile(profile: Option<&str>) -> Result<AppPaths, PortError> {
    let Some(name) = profile else {
        return system();
    };
    let suffix = profile_suffix(name)?;
    let base = system()?;
    Ok(AppPaths {
        data_dir: base.data_dir.join(&suffix),
        cache_dir: base.cache_dir.join(&suffix),
        log_dir: base.log_dir.join(&suffix),
    })
}

/// Returns the standard config directory (holds `config.json`).
pub fn config_dir() -> Result<PathBuf, PortError> {
    Ok(project_dirs()?.config_dir().to_path_buf())
}

/// Returns the config directory for `--profile <name>` (or [`config_dir`] when `None`).
/// Same name rules as [`for_profile`].
pub fn config_dir_for_profile(profile: Option<&str>) -> Result<PathBuf, PortError> {
    let Some(name) = profile else {
        return config_dir();
    };
    let suffix = profile_suffix(name)?;
    Ok(config_dir()?.join(suffix))
}

/// Validates a profile name and returns its directory name, `profile-<name>`.
fn profile_suffix(name: &str) -> Result<String, PortError> {
    let valid = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err(PortError::Failed(format!(
            "invalid profile name {name:?}: use letters, digits, '-' or '_'"
        )));
    }
    Ok(format!("profile-{name}"))
}

/// Lays out all directories under `root` (`root/data`, `root/cache`, `root/logs`).
/// Used by tests and for custom layouts.
pub fn under(root: &Path) -> AppPaths {
    AppPaths {
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        log_dir: root.join("logs"),
    }
}

/// Writes `bytes` to `path` (a file the user chose, e.g. a saved recovery key), readable by
/// the current user only: mode 0600 on unix, also when the file already existed. On Windows
/// the file inherits the ACL of its folder (user folders are private by default). Blocking.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        let file = options.open(path)?;
        // `mode` only applies when the file is created: tighten an existing one too.
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        let mut file = file;
        file.write_all(bytes)?;
        file.sync_all()
    }
    #[cfg(not(unix))]
    {
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn private_file_is_owner_only_even_when_it_existed() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.txt");
        std::fs::write(&path, b"old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        write_private_file(&path, b"new").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn paths_under_root_layout() {
        let root = Path::new("/profile");
        let paths = under(root);
        assert_eq!(paths.data_dir, root.join("data"));
        assert_eq!(paths.cache_dir, root.join("cache"));
        assert_eq!(paths.log_dir, root.join("logs"));
    }

    #[test]
    fn create_all_creates_dirs() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = under(tmp.path());
        paths.create_all()?;
        assert!(paths.data_dir.is_dir());
        assert!(paths.cache_dir.is_dir());
        assert!(paths.log_dir.is_dir());
        Ok(())
    }

    #[test]
    fn for_profile_rejects_bad_name() {
        for name in ["", "a b", "../escape", "a/b", "é", "a.b"] {
            assert!(
                matches!(for_profile(Some(name)), Err(PortError::Failed(_))),
                "name {name:?} should be rejected"
            );
            assert!(
                matches!(
                    config_dir_for_profile(Some(name)),
                    Err(PortError::Failed(_))
                ),
                "config name {name:?} should be rejected"
            );
        }
    }

    #[test]
    fn for_profile_appends_profile_dir() -> Result<(), PortError> {
        let base = system()?;
        let paths = for_profile(Some("work_2-b"))?;
        assert_eq!(paths.data_dir, base.data_dir.join("profile-work_2-b"));
        assert_eq!(paths.cache_dir, base.cache_dir.join("profile-work_2-b"));
        assert_eq!(paths.log_dir, base.log_dir.join("profile-work_2-b"));
        assert_eq!(for_profile(None)?, base);
        Ok(())
    }

    #[test]
    fn config_dir_for_profile_appends_profile_dir() -> Result<(), PortError> {
        let base = config_dir()?;
        assert_eq!(
            config_dir_for_profile(Some("work"))?,
            base.join("profile-work")
        );
        assert_eq!(config_dir_for_profile(None)?, base);
        Ok(())
    }
}
