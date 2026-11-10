//! Cameras, through `nokhwa` (V4L2 on Linux, AVFoundation on macOS, Media Foundation on
//! Windows). Compiled only with the `camera` feature. nokhwa names no default camera, so none
//! is marked as one; the list is ordered by name through [`sorted`].
//!
//! On macOS the camera permission prompt is not handled here: the listing may come back empty
//! until the app has the permission. This needs a check on a Mac.

use nokhwa::utils::ApiBackend;

use super::DevicesError;
use super::MediaDevice;
use super::sorted;

/// Lists the cameras, through [`sorted`]. No camera is marked as the default: nokhwa does not
/// say which one the OS uses.
pub fn list() -> Result<Vec<MediaDevice>, DevicesError> {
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
