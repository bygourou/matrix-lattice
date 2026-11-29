//! Main window state: position, size, maximised and fullscreen flags, zoom, and the
//! start-hidden decision. Pure logic, no windowing calls: the iced glue reads the
//! monitors and applies the result.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default window width, in logical pixels.
pub const DEFAULT_WIDTH: u32 = 1100;
/// Default window height, in logical pixels.
pub const DEFAULT_HEIGHT: u32 = 750;
/// Smallest width the window may be restored to.
pub const MIN_WIDTH: u32 = 600;
/// Smallest height the window may be restored to.
pub const MIN_HEIGHT: u32 = 400;

/// Least overlap, in pixels, between the window and a monitor for a saved position to be kept.
const MIN_VISIBLE_WIDTH: i64 = 100;
const MIN_VISIBLE_HEIGHT: i64 = 50;

/// Zoom levels, from smallest to largest.
pub const ZOOM_STEPS: [f32; 13] = [
    0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];
const ZOOM_MIN: f32 = ZOOM_STEPS[0];
const ZOOM_MAX: f32 = ZOOM_STEPS[ZOOM_STEPS.len() - 1];
const ZOOM_RESET: f32 = 1.0;

/// Device-level setting: start with the window hidden. Lattice's own key (Element Desktop
/// only has the `--hidden` argument, which `auto-launch` passes).
pub const SETTING_START_MINIMISED: &str = lattice_core::api::settings::START_MINIMISED.key;

/// Name of the saved window state file inside the config directory.
const STATE_FILE: &str = "window-state.json";

/// Errors from [`save`]. Loading never fails, see [`load`].
#[derive(Debug, Error)]
pub enum WindowError {
    /// A file or directory could not be written.
    #[error("cannot write window state {}: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The state could not be turned into JSON.
    #[error("cannot serialise window state: {0}")]
    Serialize(#[source] serde_json::Error),
}

/// Saved state of the main window. Missing fields take their default, so files written
/// by other versions still load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    /// Left edge in logical pixels; `None` lets the OS place the window.
    pub x: Option<i32>,
    /// Top edge in logical pixels; `None` lets the OS place the window.
    pub y: Option<i32>,
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// Whether the window was maximised.
    pub maximised: bool,
    /// Whether the window was fullscreen.
    pub fullscreen: bool,
    /// Content zoom factor, one of [`ZOOM_STEPS`] when saved by this module.
    pub zoom: f32,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            maximised: false,
            fullscreen: false,
            zoom: ZOOM_RESET,
        }
    }
}

/// A monitor's rectangle in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// Makes a restored state usable on the monitors that are connected now.
///
/// The size is clamped to the minimum size and to the largest monitor (by area). The
/// minimum wins when a monitor is smaller than it. A saved position is dropped unless the
/// window overlaps some monitor by at least 100x50 pixels. With no monitors known, the
/// position is kept. The zoom is clamped into [`ZOOM_STEPS`]'s range, and NaN or infinite
/// zoom becomes 1.0.
pub fn sanitise(state: WindowState, monitors: &[Rect]) -> WindowState {
    let largest = monitors
        .iter()
        .max_by_key(|monitor| u64::from(monitor.width) * u64::from(monitor.height));
    let (width, height) = match largest {
        Some(monitor) => (
            fit(state.width, MIN_WIDTH, monitor.width),
            fit(state.height, MIN_HEIGHT, monitor.height),
        ),
        None => (state.width.max(MIN_WIDTH), state.height.max(MIN_HEIGHT)),
    };
    let (x, y) = match (state.x, state.y) {
        (Some(x), Some(y)) if monitors.is_empty() || is_visible(x, y, width, height, monitors) => {
            (Some(x), Some(y))
        }
        _ => (None, None),
    };
    WindowState {
        x,
        y,
        width,
        height,
        maximised: state.maximised,
        fullscreen: state.fullscreen,
        zoom: sanitise_zoom(state.zoom),
    }
}

/// Clamps `size` to `[min, monitor]`. Never panics: the upper bound is at least `min`.
fn fit(size: u32, min: u32, monitor: u32) -> u32 {
    size.clamp(min, monitor.max(min))
}

/// True when the window rectangle overlaps one monitor by enough pixels.
fn is_visible(x: i32, y: i32, width: u32, height: u32, monitors: &[Rect]) -> bool {
    monitors.iter().any(|monitor| {
        let overlap_x = overlap(
            i64::from(x),
            i64::from(width),
            i64::from(monitor.x),
            i64::from(monitor.width),
        );
        let overlap_y = overlap(
            i64::from(y),
            i64::from(height),
            i64::from(monitor.y),
            i64::from(monitor.height),
        );
        overlap_x >= MIN_VISIBLE_WIDTH && overlap_y >= MIN_VISIBLE_HEIGHT
    })
}

/// Length of the overlap between `[start, start + len)` and `[other, other + other_len)`.
/// Zero or negative when they do not overlap.
fn overlap(start: i64, len: i64, other: i64, other_len: i64) -> i64 {
    (start + len).min(other + other_len) - start.max(other)
}

fn sanitise_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(ZOOM_MIN, ZOOM_MAX)
    } else {
        ZOOM_RESET
    }
}

/// The next zoom step above `current` (the nearest one for off-grid values), or the
/// largest step.
pub fn zoom_in(current: f32) -> f32 {
    let current = sanitise_zoom(current);
    ZOOM_STEPS
        .iter()
        .copied()
        .find(|step| *step > current)
        .unwrap_or(ZOOM_MAX)
}

/// The next zoom step below `current` (the nearest one for off-grid values), or the
/// smallest step.
pub fn zoom_out(current: f32) -> f32 {
    let current = sanitise_zoom(current);
    ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|step| *step < current)
        .unwrap_or(ZOOM_MIN)
}

/// The zoom level after a reset.
pub fn zoom_reset() -> f32 {
    ZOOM_RESET
}

/// Whether the window starts hidden: `--hidden` on the command line or the device setting
/// [`SETTING_START_MINIMISED`].
pub fn start_hidden(cli_hidden: bool, setting_start_minimised: bool) -> bool {
    cli_hidden || setting_start_minimised
}

/// Environment variable that selects iced's renderer (`wgpu` or `tiny-skia`).
const ICED_BACKEND_VAR: &str = "ICED_BACKEND";

/// The iced renderer for the hardware-acceleration setting: `None` keeps iced's default (the
/// GPU), `Some("tiny-skia")` selects the software renderer.
pub fn renderer_backend(hardware_acceleration: bool) -> Option<&'static str> {
    if hardware_acceleration {
        None
    } else {
        Some("tiny-skia")
    }
}

/// Selects the renderer for the hardware-acceleration setting, through `ICED_BACKEND`. A value
/// the user already set in the environment wins.
///
/// Must be called at the very start of `main`, before any other thread exists: changing the
/// environment is only sound while no other thread can read or write it.
pub fn apply_renderer(hardware_acceleration: bool) {
    let Some(value) = renderer_backend(hardware_acceleration) else {
        return;
    };
    if std::env::var_os(ICED_BACKEND_VAR).is_some() {
        return;
    }
    // SAFETY: the caller runs this at the start of `main`, before any other thread exists, so no
    // other thread can read or write the environment at the same time.
    unsafe { std::env::set_var(ICED_BACKEND_VAR, value) };
    RENDERER_SET_BY_APP.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether [`apply_renderer`] set `ICED_BACKEND` in this process (and not the user).
static RENDERER_SET_BY_APP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The environment variable a restart must not pass on, when this process set it from the
/// hardware-acceleration setting: the new process reads the setting again, and a value left in
/// the environment would win over it. `None` when the user set the variable themselves.
pub fn renderer_var_to_clear() -> Option<&'static str> {
    RENDERER_SET_BY_APP
        .load(std::sync::atomic::Ordering::SeqCst)
        .then_some(ICED_BACKEND_VAR)
}

/// Path of the window state file in `config_dir`.
pub fn state_path(config_dir: &Path) -> PathBuf {
    config_dir.join(STATE_FILE)
}

/// Loads the saved state. A missing or unreadable file gives the default, and so does a
/// corrupt one (with a warning): a bad state file must not block startup.
pub fn load(path: &Path) -> WindowState {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!(path = %path.display(), error = %err, "ignoring corrupt window state");
                WindowState::default()
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => WindowState::default(),
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "cannot read window state");
            WindowState::default()
        }
    }
}

/// Saves the state atomically: a synced temporary file next to `path`, then a rename over
/// it. The parent directory is created. The temporary file has a random name and is
/// created with `create_new`, so an existing file is never truncated. It is removed only
/// when this call created it and a later step failed.
pub fn save(path: &Path, state: &WindowState) -> Result<(), WindowError> {
    let text = serde_json::to_string_pretty(state).map_err(WindowError::Serialize)?;
    let dir = parent_dir(path);
    fs::create_dir_all(dir).map_err(|source| WindowError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let (tmp, file) = create_temp(path).map_err(|source| WindowError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let written = write_and_sync(file, text.as_bytes()).and_then(|()| fs::rename(&tmp, path));
    if let Err(source) = written {
        let _ = fs::remove_file(&tmp);
        return Err(WindowError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

/// Parent directory of `path`, or `.` for a bare file name.
fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Creates a new temporary file next to `path` with a random suffix. Returns its path and
/// the open file. Nothing is removed if this fails: `create_new` did not create the path.
fn create_temp(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| STATE_FILE.to_owned());
    let mut suffix = [0u8; 8];
    getrandom::fill(&mut suffix).map_err(|err| io::Error::other(err.to_string()))?;
    let tmp = parent_dir(path).join(format!(".{name}.{:016x}.tmp", u64::from_le_bytes(suffix)));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    Ok((tmp, file))
}

/// Writes `bytes` and flushes them to disk.
fn write_and_sync(mut file: fs::File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    fn at(x: i32, y: i32, width: u32, height: u32) -> WindowState {
        WindowState {
            x: Some(x),
            y: Some(y),
            width,
            height,
            ..WindowState::default()
        }
    }

    #[test]
    fn sanitise_clamps_to_min_size() {
        let small = sanitise(at(0, 0, 100, 100), &[MONITOR]);
        assert_eq!((small.width, small.height), (MIN_WIDTH, MIN_HEIGHT));

        let big = sanitise(at(0, 0, 5000, 2000), &[MONITOR]);
        assert_eq!((big.width, big.height), (1920, 1080));
    }

    #[test]
    fn sanitise_drops_offscreen_position() {
        let state = sanitise(at(5000, 5000, 800, 600), &[MONITOR]);
        assert_eq!((state.x, state.y), (None, None));
        assert_eq!((state.width, state.height), (800, 600));
    }

    #[test]
    fn sanitise_keeps_partly_visible_position() {
        // 100 px of the window are on the monitor: enough.
        let kept = sanitise(at(-700, 0, 800, 600), &[MONITOR]);
        assert_eq!((kept.x, kept.y), (Some(-700), Some(0)));

        // 99 px: not enough.
        let dropped = sanitise(at(-701, 0, 800, 600), &[MONITOR]);
        assert_eq!((dropped.x, dropped.y), (None, None));

        // Only 49 px of height on the monitor: not enough.
        let short = sanitise(at(0, 1031, 800, 600), &[MONITOR]);
        assert_eq!((short.x, short.y), (None, None));
    }

    #[test]
    fn sanitise_without_monitors_keeps_position() {
        let state = sanitise(at(5000, -300, 100, 100), &[]);
        assert_eq!((state.x, state.y), (Some(5000), Some(-300)));
        assert_eq!((state.width, state.height), (MIN_WIDTH, MIN_HEIGHT));
    }

    #[test]
    fn sanitise_resets_nan_zoom() {
        let nan = sanitise(
            WindowState {
                zoom: f32::NAN,
                ..WindowState::default()
            },
            &[MONITOR],
        );
        assert_eq!(nan.zoom, 1.0);

        let infinite = sanitise(
            WindowState {
                zoom: f32::INFINITY,
                ..WindowState::default()
            },
            &[MONITOR],
        );
        assert_eq!(infinite.zoom, 1.0);

        let high = sanitise(
            WindowState {
                zoom: 10.0,
                ..WindowState::default()
            },
            &[MONITOR],
        );
        assert_eq!(high.zoom, ZOOM_MAX);
    }

    #[test]
    fn load_missing_gives_default() -> TestResult {
        let dir = tempfile::tempdir()?;
        assert_eq!(
            load(&dir.path().join("missing.json")),
            WindowState::default()
        );
        Ok(())
    }

    #[test]
    fn load_corrupt_gives_default() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = state_path(dir.path());
        fs::write(&path, "{ not json")?;
        assert_eq!(load(&path), WindowState::default());
        Ok(())
    }

    #[test]
    fn save_then_load_roundtrips() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = state_path(dir.path());
        let state = WindowState {
            x: Some(-20),
            y: Some(40),
            width: 1400,
            height: 900,
            maximised: true,
            fullscreen: false,
            zoom: 1.25,
        };
        save(&path, &state)?;
        assert_eq!(load(&path), state);
        Ok(())
    }

    #[test]
    fn save_is_atomic_no_temp_left() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested").join(STATE_FILE);
        save(&path, &WindowState::default())?;
        let names: Vec<String> = fs::read_dir(path.parent().ok_or("no parent")?)?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()?;
        assert_eq!(names, vec![STATE_FILE.to_owned()]);

        // The rename fails when the target is a directory: the error is reported and the
        // temporary file is removed.
        let failing = tempfile::tempdir()?;
        let blocked = failing.path().join("blocked.json");
        fs::create_dir(&blocked)?;
        assert!(save(&blocked, &WindowState::default()).is_err());
        let left: Vec<_> = fs::read_dir(failing.path())?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        assert_eq!(left, vec![std::ffi::OsString::from("blocked.json")]);
        Ok(())
    }

    #[test]
    fn save_never_truncates_existing_temp_name() -> TestResult {
        // A file squatting on the old fixed temp name must survive a save.
        let dir = tempfile::tempdir()?;
        let path = state_path(dir.path());
        let squatter = dir.path().join("window-state.json.tmp");
        fs::write(&squatter, "keep me")?;
        save(&path, &WindowState::default())?;
        assert_eq!(fs::read_to_string(&squatter)?, "keep me");
        Ok(())
    }

    #[test]
    fn sanitise_handles_extreme_values() {
        let extreme = sanitise(
            WindowState {
                x: Some(i32::MAX),
                y: Some(i32::MIN),
                width: u32::MAX,
                height: u32::MAX,
                ..WindowState::default()
            },
            &[MONITOR],
        );
        assert_eq!((extreme.width, extreme.height), (1920, 1080));
        assert_eq!((extreme.x, extreme.y), (None, None));

        let huge_monitor = Rect {
            x: i32::MIN,
            y: i32::MIN,
            width: u32::MAX,
            height: u32::MAX,
        };
        let kept = sanitise(at(0, 0, 800, 600), &[huge_monitor]);
        assert_eq!((kept.width, kept.height), (800, 600));
        assert_eq!((kept.x, kept.y), (Some(0), Some(0)));
        // Right edge of the window is i32::MAX + 800: no overlap with the monitor.
        let far = sanitise(at(i32::MAX, 0, 800, 600), &[huge_monitor]);
        assert_eq!((far.x, far.y), (None, None));
    }

    #[test]
    fn sanitise_min_wins_over_small_monitor() {
        let small = Rect {
            x: 0,
            y: 0,
            width: 500,
            height: 300,
        };
        let state = sanitise(at(0, 0, 2000, 2000), &[small]);
        assert_eq!((state.width, state.height), (MIN_WIDTH, MIN_HEIGHT));
    }

    #[test]
    fn sanitise_uses_largest_monitor() {
        let small = Rect {
            x: 0,
            y: 0,
            width: 1280,
            height: 1024,
        };
        let large = Rect {
            x: 1280,
            y: 0,
            width: 2560,
            height: 1440,
        };
        // 2560x1440 has the largest area, so the width cap comes from it, not the first monitor.
        let state = sanitise(at(0, 0, 4000, 4000), &[small, large]);
        assert_eq!((state.width, state.height), (2560, 1440));
    }

    #[test]
    fn load_ignores_unknown_fields_and_fills_missing() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = state_path(dir.path());
        fs::write(&path, r#"{"width":1300,"future_field":{"a":1}}"#)?;
        let state = load(&path);
        assert_eq!(state.width, 1300);
        assert_eq!(state.height, DEFAULT_HEIGHT);
        assert_eq!(state.zoom, 1.0);
        assert_eq!((state.x, state.y), (None, None));
        Ok(())
    }

    #[test]
    fn zoom_steps_are_neighbours() {
        assert_eq!(zoom_out(1.1), 1.0);
        assert_eq!(zoom_in(1.0), 1.1);
    }

    #[test]
    fn zoom_in_steps_and_saturates() {
        assert_eq!(zoom_in(1.0), 1.1);
        assert_eq!(zoom_in(0.5), 0.67);
        assert_eq!(zoom_in(2.5), 3.0);
        assert_eq!(zoom_in(3.0), 3.0);
        assert_eq!(zoom_in(7.0), 3.0);
    }

    #[test]
    fn zoom_out_steps_and_saturates() {
        assert_eq!(zoom_out(1.0), 0.9);
        assert_eq!(zoom_out(0.67), 0.5);
        assert_eq!(zoom_out(0.5), 0.5);
        assert_eq!(zoom_out(0.0), 0.5);
        assert_eq!(zoom_reset(), 1.0);
    }

    #[test]
    fn zoom_from_off_grid_value() {
        assert_eq!(zoom_in(0.95), 1.0);
        assert_eq!(zoom_out(0.95), 0.9);
        assert_eq!(zoom_in(2.9), 3.0);
        assert_eq!(zoom_out(1.2), 1.1);
        assert_eq!(zoom_in(f32::NAN), 1.1);
    }

    #[test]
    fn start_hidden_either_source() {
        assert!(!start_hidden(false, false));
        assert!(start_hidden(true, false));
        assert!(start_hidden(false, true));
        assert!(start_hidden(true, true));
    }

    #[test]
    fn renderer_backend_follows_hardware_acceleration() {
        assert_eq!(renderer_backend(true), None);
        assert_eq!(renderer_backend(false), Some("tiny-skia"));
    }
}
