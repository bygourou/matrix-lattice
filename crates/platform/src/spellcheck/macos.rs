//! macOS spellcheck: the dictionaries bundled in the app, in `Contents/MacOS/dictionaries` and
//! `Contents/Resources/dictionaries`. No dictionary is shipped with the app yet, so the list is
//! empty in practice. The system locale is not read yet (`None`): the app falls back to `en_US`.
//!
//! Not compiled on Linux: keep it plain, mirror `linux.rs`.

use std::path::{Path, PathBuf};

/// The directories searched for dictionaries, in order: next to the executable, then in the
/// bundle's `Resources` folder.
pub fn dictionary_dirs() -> Vec<PathBuf> {
    let Some(dir) = exe_dir() else {
        return Vec::new();
    };
    vec![
        dir.join("dictionaries"),
        dir.join("..").join("Resources").join("dictionaries"),
    ]
}

/// The locale of the user. Not read on macOS yet.
pub fn system_locale() -> Option<String> {
    None
}

/// The folder that holds the executable.
fn exe_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.parent().map(Path::to_path_buf)
}
