//! Windows position: not written yet. It will ask `Windows.Devices.Geolocation.Geolocator`.
//! Until then every call answers [`GeoError::Unsupported`].
//!
//! This file cannot be compiled on Linux. It is checked only by CI on Windows runners, and it
//! has no unit tests of its own.

use std::time::Duration;

use super::{GeoError, Position};

/// Answers [`GeoError::Unsupported`]: the Geolocator is not wired yet.
pub(super) fn current_position(_timeout: Duration) -> Result<Position, GeoError> {
    Err(GeoError::Unsupported)
}
