//! Device position: where the machine is, asked once by the UI. This file holds the plain data
//! ([`Position`]), the answer errors ([`GeoError`]) and the checks shared by every OS.
//!
//! The per-OS answers are in `linux.rs` (GeoClue2 on the system bus), `macos.rs` (CoreLocation)
//! and `windows.rs` (Windows.Devices.Geolocation). Only the file for the target OS is compiled.
//! `macos.rs` and `windows.rs` cannot be built on Linux. Live location sharing asks again for
//! each update, so a one-shot answer is all each OS gives.
//!
//! Coordinates are personal data: they are returned to the caller and never logged.

use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use self::linux::current_position as os_position;
#[cfg(target_os = "macos")]
use self::macos::current_position as os_position;
#[cfg(target_os = "windows")]
use self::windows::current_position as os_position;

/// How long the OS may take to answer before the call gives up.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// A position on the Earth with the accuracy the OS reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    /// Latitude in degrees, `-90..=90`, north positive.
    pub latitude: f64,
    /// Longitude in degrees, `-180..=180`, east positive.
    pub longitude: f64,
    /// Accuracy radius in metres, when the OS gives one.
    pub accuracy_m: Option<f64>,
}

/// Why the OS gave no position. The messages are short English texts, never coordinates.
#[derive(Debug, thiserror::Error)]
pub enum GeoError {
    /// This OS has no position service in this build.
    #[error("device position is not supported on this system")]
    Unsupported,
    /// The position was refused, by the user or by the system.
    #[error("device position access denied")]
    Denied,
    /// The position service is missing or failed; the reason follows.
    #[error("device position unavailable: {0}")]
    Unavailable(String),
    /// The position service did not answer in time.
    #[error("device position timed out")]
    Timeout,
    /// The position service answered with values that are not a place on the Earth.
    #[error("device position is invalid")]
    Invalid,
}

/// Asks the OS once for the device position and waits at most `timeout` for it. Blocking: call
/// it on `spawn_blocking`, the call can take the whole `timeout`.
pub fn current_position(timeout: Duration) -> Result<Position, GeoError> {
    os_position(timeout)
}

/// The OS without a position service: always [`GeoError::Unsupported`].
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn os_position(_timeout: Duration) -> Result<Position, GeoError> {
    Err(GeoError::Unsupported)
}

/// Builds a [`Position`] from the numbers the OS gave, refusing values that are not a place on
/// the Earth (a non-finite or out-of-range coordinate is [`GeoError::Invalid`]). A non-finite or
/// negative accuracy is dropped (`None`). The error never carries the values.
pub fn checked(
    latitude: f64,
    longitude: f64,
    accuracy_m: Option<f64>,
) -> Result<Position, GeoError> {
    let in_range = latitude.is_finite()
        && longitude.is_finite()
        && (-90.0..=90.0).contains(&latitude)
        && (-180.0..=180.0).contains(&longitude);
    if !in_range {
        return Err(GeoError::Invalid);
    }
    let accuracy_m = accuracy_m.filter(|metres| metres.is_finite() && *metres >= 0.0);
    Ok(Position {
        latitude,
        longitude,
        accuracy_m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_accepts_bounds() {
        let north_east = checked(90.0, 180.0, None);
        assert!(
            matches!(north_east, Ok(Position { latitude, longitude, accuracy_m: None })
            if latitude == 90.0 && longitude == 180.0)
        );
        let south_west = checked(-90.0, -180.0, Some(3.5));
        assert!(
            matches!(south_west, Ok(Position { latitude, longitude, accuracy_m: Some(a) })
            if latitude == -90.0 && longitude == -180.0 && a == 3.5)
        );
    }

    #[test]
    fn checked_rejects_out_of_range() {
        assert!(matches!(checked(90.5, 0.0, None), Err(GeoError::Invalid)));
        assert!(matches!(checked(-91.0, 0.0, None), Err(GeoError::Invalid)));
        assert!(matches!(checked(0.0, 180.5, None), Err(GeoError::Invalid)));
        assert!(matches!(checked(0.0, -181.0, None), Err(GeoError::Invalid)));
    }

    #[test]
    fn checked_rejects_nan() {
        assert!(matches!(
            checked(f64::NAN, 0.0, None),
            Err(GeoError::Invalid)
        ));
        assert!(matches!(
            checked(0.0, f64::NAN, None),
            Err(GeoError::Invalid)
        ));
        assert!(matches!(
            checked(f64::INFINITY, 0.0, None),
            Err(GeoError::Invalid)
        ));
    }

    #[test]
    fn checked_drops_bad_accuracy() {
        let accuracy = |value: f64| match checked(1.0, 2.0, Some(value)) {
            Ok(position) => position.accuracy_m,
            Err(_) => Some(f64::NAN),
        };
        assert_eq!(accuracy(-1.0), None);
        assert_eq!(accuracy(f64::NAN), None);
        assert_eq!(accuracy(f64::INFINITY), None);
        assert_eq!(accuracy(0.0), Some(0.0));
        assert_eq!(accuracy(5.0), Some(5.0));
    }
}
