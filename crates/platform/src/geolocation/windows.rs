//! Windows position: `Windows.Devices.Geolocation.Geolocator`, the location service of the OS.
//! Access is asked with `RequestAccessAsync` (Windows applies the "Location" privacy settings,
//! and may ask the user), then one fix is asked with `GetGeopositionAsyncWithAgeAndTimeout`.
//! Each async operation is polled until it ends or the deadline passes, then cancelled, so the
//! call never waits longer than its timeout.
//!
//! WinRT activation works on a thread without COM set up (windows-rs joins the process MTA), so
//! the blocking thread of the caller needs nothing.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the Windows target
//! on its own (the whole crate needs the Windows SDK for its C dependencies) and has not run on
//! Windows.

use std::time::{Duration, Instant};

use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionAccuracy};
use windows::Foundation::TimeSpan;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_TIMEOUT};
use windows::core::HRESULT;

use super::{GeoError, Position, checked};

/// How often an async operation is polled.
const POLL: Duration = Duration::from_millis(50);
/// A cached fix younger than this is good enough: live sharing asks again every few seconds.
const MAX_AGE: Duration = Duration::from_secs(5);
/// `Windows.Foundation.AsyncStatus` values (the enum lives in `windows-future`, not re-exported).
const STARTED: i32 = 0;
const CANCELED: i32 = 2;

/// Asks Windows once for the device position and waits at most `timeout`.
pub(super) fn current_position(timeout: Duration) -> Result<Position, GeoError> {
    let deadline = Instant::now() + timeout;
    request_access(deadline)?;
    let locator = Geolocator::new().map_err(map_error)?;
    locator
        .SetDesiredAccuracy(PositionAccuracy::High)
        .map_err(map_error)?;
    let left = deadline.saturating_duration_since(Instant::now());
    let operation = locator
        .GetGeopositionAsyncWithAgeAndTimeout(time_span(MAX_AGE), time_span(left))
        .map_err(map_error)?;
    let position = wait(
        deadline,
        || operation.Status().map(|s| s.0),
        || operation.Cancel(),
    )
    .and_then(|()| operation.GetResults().map_err(map_error))?;
    let coordinate = position.Coordinate().map_err(map_error)?;
    let point = coordinate
        .Point()
        .and_then(|point| point.Position())
        .map_err(map_error)?;
    let accuracy = coordinate.Accuracy().ok();
    checked(point.Latitude, point.Longitude, accuracy)
}

/// Asks for access. `Denied` is [`GeoError::Denied`]. An `Unspecified` answer, or a failed
/// request (older systems), is not fatal: the position call then gives the real error.
fn request_access(deadline: Instant) -> Result<(), GeoError> {
    let Ok(operation) = Geolocator::RequestAccessAsync() else {
        return Ok(());
    };
    wait(
        deadline,
        || operation.Status().map(|s| s.0),
        || operation.Cancel(),
    )?;
    match operation.GetResults() {
        Ok(status) if status == GeolocationAccessStatus::Denied => Err(GeoError::Denied),
        _ => Ok(()),
    }
}

/// Polls an async operation until it is no longer started. Past `deadline` it is cancelled and
/// the answer is [`GeoError::Timeout`]. A failed or cancelled operation returns `Ok(())`: its
/// `GetResults` then carries the error.
fn wait(
    deadline: Instant,
    status: impl Fn() -> windows::core::Result<i32>,
    cancel: impl Fn() -> windows::core::Result<()>,
) -> Result<(), GeoError> {
    loop {
        match status().map_err(map_error)? {
            STARTED if Instant::now() >= deadline => {
                // A cancel that fails leaves the operation to end by itself; nothing waits on it.
                let _ = cancel();
                return Err(GeoError::Timeout);
            }
            STARTED => std::thread::sleep(POLL),
            CANCELED => return Err(GeoError::Timeout),
            // Completed or Error: `GetResults` gives the value or the error.
            _ => return Ok(()),
        }
    }
}

/// A duration as a WinRT `TimeSpan` (100-nanosecond ticks).
fn time_span(duration: Duration) -> TimeSpan {
    TimeSpan {
        Duration: i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX),
    }
}

/// Maps a WinRT error: access refused is [`GeoError::Denied`], the service's own timeout is
/// [`GeoError::Timeout`], anything else is [`GeoError::Unavailable`] with the system message.
fn map_error(err: windows::core::Error) -> GeoError {
    let code = err.code();
    if code == E_ACCESSDENIED {
        GeoError::Denied
    } else if code == HRESULT::from_win32(ERROR_TIMEOUT.0) {
        GeoError::Timeout
    } else {
        GeoError::Unavailable(err.message())
    }
}
