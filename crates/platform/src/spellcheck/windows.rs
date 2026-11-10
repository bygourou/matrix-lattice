//! Windows spellcheck: the dictionaries in a `dictionaries` folder next to the executable. No
//! dictionary is shipped with the app yet, so the list is empty in practice. The system locale
//! is not read yet (`None`): the app falls back to `en_US`.
//!
//! Not compiled on Linux: keep it plain, mirror `linux.rs`.

use std::path::{Path, PathBuf};

/// The directories searched for dictionaries, in order: the `dictionaries` folder next to the
/// executable.
pub fn dictionary_dirs() -> Vec<PathBuf> {
    let Some(dir) = exe_dir() else {
        return Vec::new();
    };
    vec![dir.join("dictionaries")]
}

/// The locale of the user. Not read on Windows yet.
pub fn system_locale() -> Option<String> {
    None
}

/// The folder that holds the executable.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}
