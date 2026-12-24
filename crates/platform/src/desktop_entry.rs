//! App menu entry for a Lattice that no package installed (Linux): a raw binary or an AppImage.
//! Packages (.deb, pacman) ship their own entry under `/usr`; a raw binary has none, so the
//! desktop's app menu would not list it and `matrix:` links would not reach it.
//!
//! When the setting is on, [`sync`] writes `<data home>/applications/<APP_ID>.desktop` (the data
//! home is `XDG_DATA_HOME`, else `~/.local/share`) and the icons under
//! `<data home>/icons/hicolor/<size>/apps/<APP_ID>.png`. The entry launches the AppImage file when
//! the app runs from one (`APPIMAGE`: the executable inside the mounted image disappears at exit),
//! else the current executable. It is rewritten only when its text changes (the binary moved, a
//! new AppImage), so a start that finds it up to date writes nothing.
//!
//! Our entry carries [`MARKER`]. A file without it was written by someone else: it is never
//! overwritten nor removed. When the setting is off, [`sync`] removes our entry and our icons.
//!
//! Blocking file work: call [`sync`] off the UI thread. Never does anything on Windows or macOS
//! ([`supported`] is `false` there).

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Key that marks an entry Lattice wrote.
pub const MARKER: &str = "X-Lattice-Generated=true";

/// The icons of the packages, embedded (about 22 kB together): `(size, PNG bytes)`.
const ICONS: [(u32, &[u8]); 7] = [
    (16, include_bytes!("../../../packaging/icons/16x16.png")),
    (32, include_bytes!("../../../packaging/icons/32x32.png")),
    (48, include_bytes!("../../../packaging/icons/48x48.png")),
    (64, include_bytes!("../../../packaging/icons/64x64.png")),
    (128, include_bytes!("../../../packaging/icons/128x128.png")),
    (256, include_bytes!("../../../packaging/icons/256x256.png")),
    (512, include_bytes!("../../../packaging/icons/512x512.png")),
];

/// Folders a package manager installs into: a binary under one of them is installed, and its
/// package ships the entry.
const SYSTEM_DIRS: [&str; 8] = [
    "/usr/", "/opt/", "/bin/", "/sbin/", "/snap/", "/nix/", "/app/", "/gnu/",
];

/// What [`sync`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The entry (and its icons) was written.
    Written,
    /// Our entry was already up to date: nothing written.
    Unchanged,
    /// A file not written by Lattice is in the way: left alone.
    Foreign,
    /// Our entry and icons were removed.
    Removed,
    /// Nothing to do: no entry of ours, or this run needs none (installed, other OS).
    Nothing,
}

/// Where the entry and icons go, and what the entry launches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The data home: `XDG_DATA_HOME`, else `~/.local/share`.
    pub data_home: PathBuf,
    /// The program the entry launches.
    pub launcher: PathBuf,
}

/// Whether this run needs an entry of its own: Linux, not installed by a package.
pub fn supported() -> bool {
    current_target().is_some()
}

/// Writes (`enabled`) or removes our entry and icons for this run, then refreshes the desktop
/// database when something changed. Blocking. Does nothing when [`supported`] is `false`.
pub fn sync(enabled: bool) -> io::Result<Outcome> {
    let Some(target) = current_target() else {
        return Ok(Outcome::Nothing);
    };
    let outcome = if enabled {
        install(&target)?
    } else {
        remove(&target.data_home)?
    };
    if matches!(outcome, Outcome::Written | Outcome::Removed) {
        refresh_database(&target.data_home.join("applications"));
    }
    Ok(outcome)
}

/// The target of this process; `None` off Linux or when installed.
#[cfg(target_os = "linux")]
fn current_target() -> Option<Target> {
    let launcher = launcher(
        std::env::var_os("APPIMAGE").as_deref(),
        std::env::var_os("APPDIR").as_deref(),
        std::env::var_os("FLATPAK_ID").is_some() || std::env::var_os("SNAP").is_some(),
        &std::env::current_exe().ok()?,
    )?;
    let data_home = current_data_home()?;
    Some(Target {
        data_home,
        launcher,
    })
}

/// No entry off Linux.
#[cfg(not(target_os = "linux"))]
fn current_target() -> Option<Target> {
    None
}

/// The data home of this process.
fn current_data_home() -> Option<PathBuf> {
    data_home(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// For a run that needs no entry (installed by a package): removes an entry an earlier raw binary
/// or AppImage wrote, which would shadow the package's entry and launch the old file. Blocking.
/// Does nothing off Linux.
pub fn remove_stale() -> io::Result<Outcome> {
    if !cfg!(target_os = "linux") || current_target().is_some() {
        return Ok(Outcome::Nothing);
    }
    let Some(data_home) = current_data_home() else {
        return Ok(Outcome::Nothing);
    };
    let outcome = remove(&data_home)?;
    if outcome == Outcome::Removed {
        refresh_database(&data_home.join("applications"));
    }
    Ok(outcome)
}

/// The program an entry should launch: the AppImage file when this process runs from it (`exe`
/// inside the mounted image `appdir`; a child of another AppImage inherits `APPIMAGE` without
/// running from it), else `exe` unless a package installed it (`sandboxed`: Flatpak or Snap,
/// which ship their own entry). `None` when installed, or when the path holds a control
/// character, which an entry cannot carry.
pub fn launcher(
    appimage: Option<&OsStr>,
    appdir: Option<&OsStr>,
    sandboxed: bool,
    exe: &Path,
) -> Option<PathBuf> {
    let from_image = appimage.filter(|path| !path.is_empty()).filter(|_| {
        appdir
            .filter(|dir| !dir.is_empty())
            .is_some_and(|dir| exe.starts_with(dir))
    });
    let path = match from_image {
        Some(appimage) => PathBuf::from(appimage),
        None => {
            let text = exe.to_string_lossy();
            if sandboxed || SYSTEM_DIRS.iter().any(|dir| text.starts_with(dir)) {
                return None;
            }
            exe.to_path_buf()
        }
    };
    (!path.to_string_lossy().chars().any(char::is_control)).then_some(path)
}

/// The data home: an absolute `XDG_DATA_HOME`, else `$HOME/.local/share`.
pub fn data_home(xdg_data_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(dir) = xdg_data_home.map(Path::new).filter(|dir| dir.is_absolute()) {
        return Some(dir.to_path_buf());
    }
    let home = Path::new(home.filter(|home| !home.is_empty())?);
    Some(home.join(".local").join("share"))
}

/// Path of our entry under `data_home`.
pub fn entry_path(data_home: &Path) -> PathBuf {
    data_home
        .join("applications")
        .join(format!("{}.desktop", brand::APP_ID))
}

/// Path of the icon of `size` pixels under `data_home`.
fn icon_path(data_home: &Path, size: u32) -> PathBuf {
    data_home
        .join("icons")
        .join("hicolor")
        .join(format!("{size}x{size}"))
        .join("apps")
        .join(format!("{}.png", brand::APP_ID))
}

/// The text of our entry, launching `launcher`. Mirrors the packages' entry
/// (`packaging/linux/lattice.desktop`) and handles the same link schemes.
pub fn entry_text(launcher: &Path) -> String {
    let id = brand::APP_ID;
    let schemes: String = ["matrix", brand::APP_SCHEME, id]
        .iter()
        .map(|scheme| format!("x-scheme-handler/{scheme};"))
        .collect();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment=Matrix client\n\
         Exec={exec} %U\n\
         Icon={id}\n\
         StartupWMClass={id}\n\
         Categories=Network;InstantMessaging;\n\
         Terminal=false\n\
         MimeType={schemes}\n\
         {MARKER}\n",
        name = brand::APP_NAME,
        exec = exec_arg(launcher),
    )
}

/// `path` as a quoted Exec argument of the Desktop Entry spec: `"`, `` ` ``, `$` and `\` are
/// backslash-escaped inside the quotes, then backslashes are doubled for the string value, and
/// `%` is doubled for the field codes.
fn exec_arg(path: &Path) -> String {
    let mut quoted = String::from("\"");
    for character in path.to_string_lossy().chars() {
        match character {
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(character);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// Whether `text` is an entry Lattice wrote.
fn is_ours(text: &str) -> bool {
    text.lines().any(|line| line.trim() == MARKER)
}

/// Writes our entry and icons under `target.data_home`, unless a foreign file is in the way or
/// our entry is already up to date.
pub fn install(target: &Target) -> io::Result<Outcome> {
    let path = entry_path(&target.data_home);
    let wanted = entry_text(&target.launcher);
    let outcome = match read_optional(&path)? {
        Some(existing) if !is_ours(&existing) => return Ok(Outcome::Foreign),
        Some(existing) if existing == wanted => Outcome::Unchanged,
        _ => {
            write_atomically(&path, wanted.as_bytes())?;
            Outcome::Written
        }
    };
    // Icons the user deleted come back, without touching the entry.
    for (size, png) in ICONS {
        let icon = icon_path(&target.data_home, size);
        if fs::read(&icon).ok().as_deref() != Some(png) {
            write_atomically(&icon, png)?;
        }
    }
    Ok(outcome)
}

/// Removes our entry and icons under `data_home`. A foreign entry and its icons stay.
pub fn remove(data_home: &Path) -> io::Result<Outcome> {
    let path = entry_path(data_home);
    match read_optional(&path)? {
        Some(existing) if is_ours(&existing) => {
            fs::remove_file(&path)?;
            for (size, _) in ICONS {
                match fs::remove_file(icon_path(data_home, size)) {
                    Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                    _ => {}
                }
            }
            Ok(Outcome::Removed)
        }
        Some(_) => Ok(Outcome::Foreign),
        None => Ok(Outcome::Nothing),
    }
}

/// The text of `path`, `None` when it does not exist. A file that is not UTF-8 counts as foreign
/// text.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder, so a reader never sees
/// half a file. Creates the folders.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent folder"))?;
    fs::create_dir_all(dir)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = dir.join(name);
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path)
}

/// Runs `update-desktop-database` on `dir` when it is installed; a failure is only logged.
fn refresh_database(dir: &Path) {
    match std::process::Command::new("update-desktop-database")
        .arg(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        Ok(status) if !status.success() => {
            tracing::debug!(%status, "update-desktop-database failed");
        }
        Err(err) => tracing::debug!(%err, "update-desktop-database is not available"),
        Ok(_) => {}
    }
}

#[cfg(test)]
mod tests;
