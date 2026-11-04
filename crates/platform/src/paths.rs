//! Application directories: data, cache and logs.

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

/// Returns the platform's standard directories for the application
/// (`brand::APP_NAME`). Fails with `Unavailable` when no home directory can be found.
pub fn system() -> Result<AppPaths, PortError> {
    let dirs = ProjectDirs::from(brand::ORG_QUALIFIER, brand::ORG_NAME, brand::APP_NAME)
        .ok_or_else(|| PortError::Unavailable("no home directory".into()))?;
    Ok(AppPaths {
        data_dir: dirs.data_dir().to_path_buf(),
        cache_dir: dirs.cache_dir().to_path_buf(),
        log_dir: dirs.data_local_dir().join("logs"),
    })
}

/// Lays out all directories under `root` (`root/data`, `root/cache`, `root/logs`).
/// Used by tests and by the `--profile` switch W7.1 will add.
pub fn under(root: &Path) -> AppPaths {
    AppPaths {
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
        log_dir: root.join("logs"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
