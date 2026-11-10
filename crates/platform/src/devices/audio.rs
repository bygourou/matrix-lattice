//! Microphones and speakers, through `cpal`. cpal hides the OS behind one API (ALSA or
//! PipeWire on Linux, CoreAudio on macOS, WASAPI on Windows), so this file has no per-OS part.
//!
//! Compiled only with the `audio` feature. It needs the system audio headers (ALSA on Linux).

use cpal::Device;
use cpal::DeviceId;
use cpal::traits::DeviceTrait;
use cpal::traits::HostTrait;

use super::DevicesError;
use super::MediaDevice;
use super::MediaKind;
use super::sorted;

/// Lists the microphones (inputs) or the speakers (outputs) of the default host, through
/// [`sorted`]. A device whose id or name cannot be read is skipped. Camera is not an audio
/// kind and gives [`DevicesError::Unsupported`].
pub fn list(kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError> {
    let host = cpal::default_host();
    match kind {
        MediaKind::Microphone => {
            let default = host
                .default_input_device()
                .and_then(|device| device.id().ok());
            let found = host
                .input_devices()
                .map_err(|err| DevicesError::Os(err.to_string()))?;
            Ok(sorted(describe(found, default.as_ref())))
        }
        MediaKind::Speaker => {
            let default = host
                .default_output_device()
                .and_then(|device| device.id().ok());
            let found = host
                .output_devices()
                .map_err(|err| DevicesError::Os(err.to_string()))?;
            Ok(sorted(describe(found, default.as_ref())))
        }
        MediaKind::Camera => Err(DevicesError::Unsupported),
    }
}

/// Turns the devices into [`MediaDevice`]s, marking the one whose id is `default`.
fn describe(devices: impl Iterator<Item = Device>, default: Option<&DeviceId>) -> Vec<MediaDevice> {
    devices
        .filter_map(|device| {
            let id = match device.id() {
                Ok(id) => id,
                Err(err) => {
                    tracing::debug!(error = %err, "skipping audio device without an id");
                    return None;
                }
            };
            let name = match device.description() {
                Ok(description) => description.name().to_owned(),
                Err(err) => {
                    tracing::debug!(error = %err, "skipping audio device without a name");
                    return None;
                }
            };
            Some(MediaDevice {
                id: id.to_string(),
                name,
                is_default: default == Some(&id),
            })
        })
        .collect()
}
