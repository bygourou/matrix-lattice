//! Cameras, through `nokhwa` (V4L2 on Linux, AVFoundation on macOS, Media Foundation on
//! Windows). Compiled only with the `camera` feature. nokhwa names no default camera, so none
//! is marked as one; the list is ordered by name through [`sorted`].
//!
//! [`NokhwaCamera`] is the `core` [`CameraSource`] port. A nokhwa `Camera` is not `Send` in our
//! build, so each capture owns its camera on a thread of its own and sends RGBA frames out.
//!
//! On macOS the camera needs the user's permission (TCC): [`list`] and
//! [`NokhwaCamera::start`] first ask for it through nokhwa (`AVCaptureDevice
//! requestAccessForMediaType:`), which shows the system prompt once. [`list`] (called on a
//! blocking thread, never the UI thread) waits for the answer; `start` must not block for long,
//! so it waits a second only: when the prompt is still open the start fails, and the next one
//! (after the user answered) works. The bundle needs `NSCameraUsageDescription` (packaging). The
//! microphone needs no call here: macOS prompts by itself when an input stream starts, given
//! `NSMicrophoneUsageDescription`. Not run on a Mac yet.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use lattice_core::ports::{CameraCapture, CameraSource, PortError, RgbaFrame};
use nokhwa::pixel_format::RgbAFormat;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use nokhwa::{Camera, NokhwaError};
use tokio::sync::mpsc::error::TrySendError;

use super::DevicesError;
use super::MediaDevice;
use super::sorted;

/// How long [`NokhwaCamera::start`] waits for the camera to open. Opening can block on the OS (a
/// busy or slow device), and the port must not block for long: past this the start fails, and
/// the capture thread stops by itself once its open returns.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Consecutive frame errors after which the capture gives up (the device has gone).
const MAX_FRAME_ERRORS: u32 = 30;

/// Pause between consecutive frame errors, so a failing device does not spin the thread.
const ERROR_PAUSE: Duration = Duration::from_millis(20);

/// How long [`list`] waits for the macOS permission prompt to be answered.
const LIST_PERMISSION_WAIT: Duration = Duration::from_secs(60);

/// How long [`NokhwaCamera::start`] waits for the macOS permission answer.
const START_PERMISSION_WAIT: Duration = Duration::from_secs(1);

/// Makes sure the app may use the camera, asking the user when they have not decided yet.
/// Blocks up to `wait` while the prompt is open.
#[cfg(target_os = "macos")]
fn ensure_access(wait: Duration) -> Result<(), String> {
    if nokhwa::nokhwa_check() {
        return Ok(());
    }
    let (answer_tx, answer_rx) = sync_channel::<bool>(1);
    // Answers at once when the user already refused; otherwise after the prompt.
    nokhwa::nokhwa_initialize(move |granted| {
        let _ = answer_tx.try_send(granted);
    });
    match answer_rx.recv_timeout(wait) {
        Ok(true) => Ok(()),
        Ok(false) => Err("camera access denied (System Settings > Privacy & Security)".to_owned()),
        Err(_) => Err("camera access not answered".to_owned()),
    }
}

/// Other systems ask nothing before using the camera.
#[cfg(not(target_os = "macos"))]
fn ensure_access(_wait: Duration) -> Result<(), String> {
    Ok(())
}

/// Lists the cameras, through [`sorted`]. No camera is marked as the default: nokhwa does not
/// say which one the OS uses. On macOS the camera permission is asked first.
pub fn list() -> Result<Vec<MediaDevice>, DevicesError> {
    ensure_access(LIST_PERMISSION_WAIT).map_err(DevicesError::Os)?;
    let cameras =
        nokhwa::query(ApiBackend::Auto).map_err(|err| DevicesError::Os(err.to_string()))?;
    let devices = cameras
        .iter()
        .map(|info| MediaDevice {
            id: info.index().to_string(),
            name: info.human_name(),
            is_default: false,
        })
        .collect();
    Ok(sorted(devices))
}

/// The system cameras, as the `core` camera port. Each [`start`](CameraSource::start) runs one
/// capture thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct NokhwaCamera;

impl CameraSource for NokhwaCamera {
    /// The cameras of [`list`] as (id, name). A listing that fails is no camera.
    fn devices(&self) -> Vec<(String, String)> {
        list()
            .map(|devices| {
                devices
                    .into_iter()
                    .map(|device| (device.id, device.name))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Opens the camera on a new thread named `camera-capture` and waits up to five seconds for
    /// the open result; an open failure or a timeout is an `Err`.
    ///
    /// Dropping the returned capture only sets its stop flag, and the drop never waits. The thread
    /// checks the flag between frames, so it stops after the frame it is in. `frame()` may block
    /// indefinitely on a stalled device: the thread then lingers until that call returns (there is
    /// no watchdog). The thread is not joined.
    fn start(
        &self,
        device: Option<&str>,
        frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    ) -> Result<CameraCapture, PortError> {
        let index = parse_device(device)?;
        ensure_access(START_PERMISSION_WAIT).map_err(PortError::Failed)?;
        let stop = Arc::new(AtomicBool::new(false));
        // Capacity 1: the thread never blocks on reporting, even when nobody waits any more.
        let (opened_tx, opened_rx) = sync_channel::<Result<(), String>>(1);
        let thread_stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("camera-capture".to_owned())
            .spawn(move || {
                // A backend panic ends this capture only; the start then reports the thread stopped.
                let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    capture(index, frames, thread_stop, opened_tx)
                }));
                if outcome.is_err() {
                    tracing::error!("the camera capture panicked");
                }
            })
            .map_err(|err| PortError::Failed(format!("cannot start the camera thread: {err}")))?;
        match opened_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(())) => Ok(CameraCapture(Box::new(StopGuard(stop)))),
            Ok(Err(message)) => Err(PortError::Failed(message)),
            Err(RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::Release);
                Err(PortError::Failed(format!(
                    "camera {index} did not open within {} s",
                    OPEN_TIMEOUT.as_secs()
                )))
            }
            Err(RecvTimeoutError::Disconnected) => Err(PortError::Failed(
                "the camera thread stopped before opening the camera".to_owned(),
            )),
        }
    }
}

/// The camera index of a device id: `None` is the first camera (index 0), any other id is the
/// index that [`list`] gave.
fn parse_device(device: Option<&str>) -> Result<u32, PortError> {
    match device {
        None => Ok(0),
        Some(id) => id
            .parse::<u32>()
            .map_err(|_| PortError::Failed(format!("not a camera id: {id:?}"))),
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

/// The capture thread: opens the camera, reports the open result, then sends frames until the
/// stop flag is set, the channel is closed or the device keeps failing.
fn capture(
    index: u32,
    frames: tokio::sync::mpsc::Sender<RgbaFrame>,
    stop: Arc<AtomicBool>,
    opened: SyncSender<Result<(), String>>,
) {
    let mut camera = match open_camera(index) {
        Ok(camera) => camera,
        Err(message) => {
            let _ = opened.send(Err(message));
            return;
        }
    };
    // When the start has timed out the send fails and nobody reads it: the stop flag check
    // below ends the capture.
    let _ = opened.send(Ok(()));

    // Dropping `camera` at the end stops the stream (nokhwa's `Drop`).
    let mut errors = 0;
    while !stop.load(Ordering::Acquire) {
        let outcome = match next_frame(&mut camera) {
            Ok(Some(frame)) => Ok(frame),
            Ok(None) => Err("the decoded frame has the wrong size".to_owned()),
            Err(err) => Err(err.to_string()),
        };
        match outcome {
            Ok(frame) => {
                errors = 0;
                match frames.try_send(frame) {
                    // A full channel drops the frame: the core never waits for the camera.
                    Ok(()) | Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Closed(_)) => break,
                }
            }
            Err(message) => {
                errors += 1;
                if errors == 1 {
                    tracing::warn!(%message, "camera frame failed");
                }
                if errors >= MAX_FRAME_ERRORS {
                    tracing::warn!(%message, "camera stopped after {} frame errors in a row", MAX_FRAME_ERRORS);
                    break;
                }
                std::thread::sleep(ERROR_PAUSE);
            }
        }
    }
}

/// Opens camera `index` with its highest frame rate, in RGBA, and starts its stream.
fn open_camera(index: u32) -> Result<Camera, String> {
    let format = RequestedFormat::new::<RgbAFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
    let mut camera = Camera::new(CameraIndex::Index(index), format)
        .map_err(|err| format!("cannot open camera {index}: {err}"))?;
    camera
        .open_stream()
        .map_err(|err| format!("cannot start camera {index}: {err}"))?;
    Ok(camera)
}

/// Captures one frame and decodes it to RGBA8. `None` when the decoded size is not the frame size.
fn next_frame(camera: &mut Camera) -> Result<Option<RgbaFrame>, NokhwaError> {
    let image = camera.frame()?.decode_image::<RgbAFormat>()?;
    let (width, height) = image.dimensions();
    Ok(to_rgba_frame(width, height, image.into_raw()))
}

/// Builds an [`RgbaFrame`] from decoded RGBA8 bytes. `None` when `data` is not `width * height * 4`
/// bytes long.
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
    fn to_rgba_frame_checks_len() {
        let frame = to_rgba_frame(2, 2, vec![0; 16]);
        assert_eq!(
            frame,
            Some(RgbaFrame {
                width: 2,
                height: 2,
                data: vec![0; 16],
            })
        );
        assert_eq!(to_rgba_frame(2, 2, vec![0; 15]), None);
        assert_eq!(to_rgba_frame(2, 2, vec![0; 17]), None);
        assert_eq!(
            to_rgba_frame(0, 0, Vec::new()).map(|f| f.data.len()),
            Some(0)
        );
    }

    #[test]
    fn parse_device_none_is_index_zero() {
        assert_eq!(parse_device(None), Ok(0));
    }

    #[test]
    fn parse_device_reads_the_listed_index() {
        assert_eq!(parse_device(Some("3")), Ok(3));
    }

    #[test]
    fn parse_device_rejects_garbage() {
        for id in ["", "front", "-1", "1.5", "0x2"] {
            assert!(
                matches!(parse_device(Some(id)), Err(PortError::Failed(_))),
                "{id:?} must be refused"
            );
        }
    }

    #[test]
    fn capture_drop_sets_stop_flag() {
        let stop = Arc::new(AtomicBool::new(false));
        let capture = CameraCapture(Box::new(StopGuard(Arc::clone(&stop))));
        assert!(!stop.load(Ordering::Acquire));
        drop(capture);
        assert!(stop.load(Ordering::Acquire));
    }
}
