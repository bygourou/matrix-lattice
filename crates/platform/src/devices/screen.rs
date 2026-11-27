//! Screens and windows, through `xcap` (Windows, macOS, Linux X11 and Wayland). Compiled only with
//! the `screen-capture` feature.
//!
//! [`XcapScreen`] is the `core` [`ScreenSource`] port. A monitor is captured by its video recorder,
//! which the OS drives; a window is polled at [`WINDOW_FPS`]. Each capture owns its xcap objects on
//! a thread of its own (as the camera does) and sends RGBA frames out.
//!
//! The frames need no conversion here: xcap's recorders and window captures already return RGBA8
//! on every OS (its macOS and Windows recorders swap the BGRA buffers themselves).

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use lattice_core::api::calls::{ScreenSourceInfo, ScreenSourceKind};
use lattice_core::ports::{CameraCapture, PortError, RgbaFrame, ScreenCapture, ScreenSource};
use tokio::sync::mpsc::error::TrySendError;
use xcap::{Frame, Monitor, VideoRecorder, Window};

/// How long [`XcapScreen::start`] waits for the capture to open. Past this the start fails and the
/// capture thread stops by itself.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// How often a window is captured.
const WINDOW_FPS: u64 = 10;

/// How long the monitor thread waits for a frame before it checks the stop flag again.
const POLL: Duration = Duration::from_millis(100);

/// Consecutive window capture errors after which the capture gives up (the window has gone).
const MAX_FRAME_ERRORS: u32 = 30;

/// Prefix of the ids of monitors in [`ScreenSourceInfo::id`].
const MONITOR_PREFIX: &str = "monitor:";

/// Prefix of the ids of windows in [`ScreenSourceInfo::id`].
const WINDOW_PREFIX: &str = "window:";

/// The system screens and windows, as the `core` screen port. Each [`start`](ScreenSource::start)
/// runs one capture thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct XcapScreen;

impl ScreenSource for XcapScreen {
    /// The monitors, then the windows that have a title and are not minimized. A listing that
    /// fails is logged and left out; the other kind is still listed.
    fn sources(&self) -> Vec<ScreenSourceInfo> {
        let mut sources = list_monitors();
        sources.extend(list_windows());
        sources
    }

    /// Opens `source` on a new thread named `screen-capture` and waits up to five seconds for the
    /// open result; an unknown id, an open failure or a timeout is an `Err`.
    ///
    /// Dropping the returned capture only sets its stop flag, and the drop never waits. The thread
    /// checks the flag between frames and then stops its capture. It is not joined.
    fn start(
        &self,
        source: &str,
        frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    ) -> Result<ScreenCapture, PortError> {
        let target = parse_source(source)?;
        let stop = Arc::new(AtomicBool::new(false));
        // Capacity 1: the thread never blocks on reporting, even when nobody waits any more.
        let (opened_tx, opened_rx) = sync_channel::<Result<(), String>>(1);
        let thread_stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("screen-capture".to_owned())
            .spawn(move || {
                // A backend panic ends this capture only; the start then reports the thread stopped.
                let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    capture(target, frames, thread_stop, opened_tx)
                }));
                if outcome.is_err() {
                    tracing::error!("the screen capture panicked");
                }
            })
            .map_err(|err| PortError::Failed(format!("cannot start the screen thread: {err}")))?;
        match opened_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(())) => Ok(CameraCapture(Box::new(StopGuard(stop)))),
            Ok(Err(message)) => Err(PortError::Failed(message)),
            Err(RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::Release);
                Err(PortError::Failed(format!(
                    "screen {source} did not open within {} s",
                    OPEN_TIMEOUT.as_secs()
                )))
            }
            Err(RecvTimeoutError::Disconnected) => Err(PortError::Failed(
                "the screen thread stopped before opening the screen".to_owned(),
            )),
        }
    }
}

/// What a source id names: a monitor or a window, by the id xcap gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Monitor(u32),
    Window(u32),
}

/// The id of a monitor in [`ScreenSourceInfo::id`].
fn monitor_id(id: u32) -> String {
    format!("{MONITOR_PREFIX}{id}")
}

/// The id of a window in [`ScreenSourceInfo::id`].
fn window_id(id: u32) -> String {
    format!("{WINDOW_PREFIX}{id}")
}

/// Reads a source id made by [`monitor_id`] or [`window_id`]. Anything else is a `Failed` error.
fn parse_source(source: &str) -> Result<Target, PortError> {
    let parse = |digits: &str| digits.parse::<u32>().ok();
    if let Some(id) = source.strip_prefix(MONITOR_PREFIX).and_then(parse) {
        return Ok(Target::Monitor(id));
    }
    if let Some(id) = source.strip_prefix(WINDOW_PREFIX).and_then(parse) {
        return Ok(Target::Window(id));
    }
    Err(PortError::Failed(format!("not a screen id: {source:?}")))
}

/// The monitors as sources, named by their friendly name (or their name). Empty when the listing
/// fails.
fn list_monitors() -> Vec<ScreenSourceInfo> {
    let monitors = match Monitor::all() {
        Ok(monitors) => monitors,
        Err(err) => {
            tracing::warn!(%err, "cannot list the monitors");
            return Vec::new();
        }
    };
    monitors
        .iter()
        .filter_map(|monitor| {
            let id = monitor.id().ok()?;
            let name = monitor
                .friendly_name()
                .ok()
                .filter(|name| !name.trim().is_empty())
                .or_else(|| monitor.name().ok())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| format!("Screen {id}"));
            Some(ScreenSourceInfo {
                id: monitor_id(id),
                name,
                kind: ScreenSourceKind::Monitor,
            })
        })
        .collect()
}

/// The windows with a title that are not minimized, named "<app> — <title>". Empty when the
/// listing fails.
fn list_windows() -> Vec<ScreenSourceInfo> {
    let windows = match Window::all() {
        Ok(windows) => windows,
        Err(err) => {
            tracing::warn!(%err, "cannot list the windows");
            return Vec::new();
        }
    };
    windows
        .iter()
        .filter_map(|window| {
            if window.is_minimized().unwrap_or(false) {
                return None;
            }
            let title = window.title().ok()?;
            if title.trim().is_empty() {
                return None;
            }
            let id = window.id().ok()?;
            let app = window.app_name().unwrap_or_default();
            Some(ScreenSourceInfo {
                id: window_id(id),
                name: window_name(&app, &title),
                kind: ScreenSourceKind::Window,
            })
        })
        .collect()
}

/// The name of a window in the picker: "<app> — <title>", or the title alone when the app has no
/// name.
fn window_name(app: &str, title: &str) -> String {
    if app.trim().is_empty() {
        title.to_owned()
    } else {
        format!("{app} — {title}")
    }
}

/// Holds the stop flag of a capture: dropping it asks the capture thread to stop. It holds
/// nothing else, so it is `Send + Sync`.
struct StopGuard(Arc<AtomicBool>);

impl Drop for StopGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// The capture thread: opens the source, reports the open result, then sends frames until the
/// stop flag is set, the channel is closed or the source keeps failing.
fn capture(
    target: Target,
    frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    stop: Arc<AtomicBool>,
    opened: SyncSender<Result<(), String>>,
) {
    match target {
        Target::Monitor(id) => capture_monitor(id, frames, &stop, opened),
        Target::Window(id) => capture_window(id, frames, &stop, opened),
    }
}

/// Records monitor `id` with its video recorder until the stop flag is set.
fn capture_monitor(
    id: u32,
    frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    stop: &AtomicBool,
    opened: SyncSender<Result<(), String>>,
) {
    let (recorder, received) = match open_monitor(id) {
        Ok(opened) => opened,
        Err(message) => {
            let _ = opened.send(Err(message));
            return;
        }
    };
    // When the start has timed out the send fails and nobody reads it: the stop flag ends the loop.
    let _ = opened.send(Ok(()));

    while !stop.load(Ordering::Acquire) {
        match received.recv_timeout(POLL) {
            Ok(frame) => {
                let Some(rgba) = to_rgba_frame(frame.width, frame.height, frame.raw) else {
                    continue;
                };
                match frames.try_send(rgba) {
                    // A full channel drops the frame: the core never waits for the screen.
                    Ok(()) | Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Closed(_)) => break,
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Err(err) = recorder.stop() {
        tracing::debug!(%err, "cannot stop the screen recorder");
    }
}

/// Opens the recorder of monitor `id` and starts it.
fn open_monitor(id: u32) -> Result<(VideoRecorder, Receiver<Frame>), String> {
    let monitor = Monitor::all()
        .map_err(|err| format!("cannot list the monitors: {err}"))?
        .into_iter()
        .find(|monitor| monitor.id().ok() == Some(id))
        .ok_or_else(|| format!("no monitor {id}"))?;
    let (recorder, received) = monitor
        .video_recorder()
        .map_err(|err| format!("cannot record monitor {id}: {err}"))?;
    recorder
        .start()
        .map_err(|err| format!("cannot start monitor {id}: {err}"))?;
    Ok((recorder, received))
}

/// Polls window `id` at [`WINDOW_FPS`] until the stop flag is set. The first capture is made
/// before the open is reported, so a window that cannot be captured fails the start.
fn capture_window(
    id: u32,
    frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    stop: &AtomicBool,
    opened: SyncSender<Result<(), String>>,
) {
    let window = match open_window(id) {
        Ok(window) => window,
        Err(message) => {
            let _ = opened.send(Err(message));
            return;
        }
    };
    let _ = opened.send(Ok(()));

    let interval = Duration::from_millis(1000 / WINDOW_FPS);
    let mut errors = 0;
    while !stop.load(Ordering::Acquire) {
        match window.capture_image() {
            Ok(image) => {
                errors = 0;
                let (width, height) = image.dimensions();
                let Some(rgba) = to_rgba_frame(width, height, image.into_raw()) else {
                    continue;
                };
                match frames.try_send(rgba) {
                    Ok(()) | Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Closed(_)) => break,
                }
            }
            Err(err) => {
                errors += 1;
                if errors == 1 {
                    tracing::warn!(%err, "window capture failed");
                }
                if errors >= MAX_FRAME_ERRORS {
                    tracing::warn!(
                        "window capture stopped after {MAX_FRAME_ERRORS} errors in a row"
                    );
                    break;
                }
            }
        }
        std::thread::sleep(interval);
    }
}

/// Finds window `id` and captures it once, to check that it can be captured.
fn open_window(id: u32) -> Result<Window, String> {
    let window = Window::all()
        .map_err(|err| format!("cannot list the windows: {err}"))?
        .into_iter()
        .find(|window| window.id().ok() == Some(id))
        .ok_or_else(|| format!("no window {id}"))?;
    window
        .capture_image()
        .map_err(|err| format!("cannot capture window {id}: {err}"))?;
    Ok(window)
}

/// Builds an [`RgbaFrame`] from RGBA8 bytes. `None` when `data` is not `width * height * 4` bytes.
fn to_rgba_frame(width: u32, height: u32, data: Vec<u8>) -> Option<RgbaFrame> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    (data.len() == expected).then_some(RgbaFrame {
        width,
        height,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        assert_eq!(parse_source(&monitor_id(7)), Ok(Target::Monitor(7)));
        assert_eq!(parse_source(&window_id(4242)), Ok(Target::Window(4242)));
        assert_eq!(parse_source("monitor:0"), Ok(Target::Monitor(0)));
    }

    #[test]
    fn parse_source_rejects_unknown_ids() {
        for id in [
            "",
            "monitor:",
            "window:",
            "monitor:x",
            "monitor:-1",
            "monitor:1.5",
            "screen:1",
            "Monitor:1",
            "1",
            "window:1:2",
        ] {
            assert!(
                matches!(parse_source(id), Err(PortError::Failed(_))),
                "{id:?} must be refused"
            );
        }
    }

    #[test]
    fn window_name_joins_app_and_title() {
        assert_eq!(
            window_name("Firefox", "Lattice — docs"),
            "Firefox — Lattice — docs"
        );
        assert_eq!(window_name("", "Notes"), "Notes");
        assert_eq!(window_name("  ", "Notes"), "Notes");
    }

    #[test]
    fn to_rgba_frame_checks_len() {
        assert_eq!(
            to_rgba_frame(2, 1, vec![0; 8]),
            Some(RgbaFrame {
                width: 2,
                height: 1,
                data: vec![0; 8],
            })
        );
        assert_eq!(to_rgba_frame(2, 1, vec![0; 7]), None);
        assert_eq!(to_rgba_frame(2, 1, vec![0; 9]), None);
    }

    #[test]
    fn stop_guard_sets_the_flag_on_drop() {
        let stop = Arc::new(AtomicBool::new(false));
        let guard = CameraCapture(Box::new(StopGuard(Arc::clone(&stop))));
        assert!(!stop.load(Ordering::Acquire));
        drop(guard);
        assert!(stop.load(Ordering::Acquire));
    }
}
