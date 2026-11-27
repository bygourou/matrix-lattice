//! Lists the microphones, speakers and cameras of this machine, for the Voice & Video settings.
//! Implements the [`MediaDevices`] port: [`SystemDevices`] asks the OS (through `cpal` for
//! audio and `nokhwa` for cameras, both behind features), [`MemoryDevices`] gives fixed lists
//! to tests and the gallery.
//!
//! The `id` of a [`MediaDevice`] is the string that a later recorder or call opens the device
//! with. It is only meaningful to this module's backends.
//!
//! The listing is blocking: call it off the UI thread.

use std::collections::HashMap;
use std::collections::HashSet;

use thiserror::Error;

#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "camera")]
mod camera;
#[cfg(feature = "screen-capture")]
mod screen;

#[cfg(feature = "camera")]
pub use camera::NokhwaCamera;
#[cfg(feature = "screen-capture")]
pub use screen::XcapScreen;

/// The kinds of media device the settings list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKind {
    /// An audio input.
    Microphone,
    /// An audio output.
    Speaker,
    /// A video input.
    Camera,
}

/// A microphone, speaker or camera as the OS names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaDevice {
    /// The backend's identifier of the device, the string a recorder or call opens it with.
    pub id: String,
    /// The name to show to the user.
    pub name: String,
    /// Whether the OS uses this device by default for its kind.
    pub is_default: bool,
}

/// Errors from listing the devices.
#[derive(Debug, Error)]
pub enum DevicesError {
    /// This build cannot list this kind of device (its feature is off).
    #[error("device listing is not in this build")]
    Unsupported,
    /// The OS refused or failed the listing. The message is the OS error.
    #[error("cannot list the devices: {0}")]
    Os(String),
}

/// The microphones, speakers and cameras. Its calls are blocking: call them off the UI thread.
pub trait MediaDevices: Send + Sync + 'static {
    /// The devices of `kind`, in the order of [`sorted`].
    fn list(&self, kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError>;
}

/// The devices of this machine, through the OS backends enabled by the `audio` and `camera`
/// features. Without a feature, its kind lists fail with [`DevicesError::Unsupported`].
#[derive(Debug, Default)]
pub struct SystemDevices;

impl MediaDevices for SystemDevices {
    fn list(&self, kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError> {
        match kind {
            MediaKind::Microphone | MediaKind::Speaker => list_audio(kind),
            MediaKind::Camera => list_camera(),
        }
    }
}

#[cfg(feature = "audio")]
fn list_audio(kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError> {
    audio::list(kind)
}

#[cfg(not(feature = "audio"))]
fn list_audio(_kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError> {
    Err(DevicesError::Unsupported)
}

#[cfg(feature = "camera")]
fn list_camera() -> Result<Vec<MediaDevice>, DevicesError> {
    camera::list()
}

#[cfg(not(feature = "camera"))]
fn list_camera() -> Result<Vec<MediaDevice>, DevicesError> {
    Err(DevicesError::Unsupported)
}

/// Orders the devices for display: the default one first, then by name (case-insensitive,
/// then by id). A device whose id was already seen is dropped, keeping the first one.
pub fn sorted(devices: Vec<MediaDevice>) -> Vec<MediaDevice> {
    let mut seen = HashSet::new();
    let mut unique: Vec<MediaDevice> = devices
        .into_iter()
        .filter(|device| seen.insert(device.id.clone()))
        .collect();
    unique.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    unique
}

/// Fixed device lists, for tests and the gallery. A kind without a list gives an empty list.
#[derive(Debug, Default)]
pub struct MemoryDevices {
    lists: HashMap<MediaKind, Result<Vec<MediaDevice>, String>>,
}

impl MemoryDevices {
    /// Sets the devices of `kind`, returned as given (no sorting).
    pub fn with(mut self, kind: MediaKind, devices: Vec<MediaDevice>) -> Self {
        self.lists.insert(kind, Ok(devices));
        self
    }

    /// Makes listing `kind` fail with [`DevicesError::Os`] carrying `message`.
    pub fn failing(mut self, kind: MediaKind, message: impl Into<String>) -> Self {
        self.lists.insert(kind, Err(message.into()));
        self
    }
}

impl MediaDevices for MemoryDevices {
    fn list(&self, kind: MediaKind) -> Result<Vec<MediaDevice>, DevicesError> {
        match self.lists.get(&kind) {
            None => Ok(Vec::new()),
            Some(Ok(devices)) => Ok(devices.clone()),
            Some(Err(message)) => Err(DevicesError::Os(message.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, is_default: bool) -> MediaDevice {
        MediaDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default,
        }
    }

    #[test]
    fn sorted_puts_default_first_then_by_name() {
        let ids: Vec<String> = sorted(vec![
            device("b", "Zoom", false),
            device("a", "alsa mic", false),
            device("d", "Default Mic", true),
            device("c", "bravo", false),
        ])
        .into_iter()
        .map(|device| device.id)
        .collect();
        assert_eq!(ids, ["d", "a", "c", "b"]);
    }

    #[test]
    fn sorted_drops_duplicate_ids() {
        let devices = sorted(vec![
            device("x", "First", false),
            device("x", "Again", false),
            device("y", "Other", false),
        ]);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "First");
        assert_eq!(devices[1].id, "y");
    }

    #[test]
    fn memory_devices_lists_and_fails_per_kind() {
        let devices = MemoryDevices::default()
            .with(MediaKind::Microphone, vec![device("m1", "Mic", true)])
            .failing(MediaKind::Speaker, "no audio server");

        assert_eq!(
            devices.list(MediaKind::Microphone).ok(),
            Some(vec![device("m1", "Mic", true)])
        );
        assert!(matches!(
            devices.list(MediaKind::Speaker),
            Err(DevicesError::Os(message)) if message == "no audio server"
        ));
        assert_eq!(devices.list(MediaKind::Camera).ok(), Some(Vec::new()));
    }

    #[test]
    #[cfg(not(feature = "audio"))]
    fn system_devices_audio_unsupported_without_feature() {
        let devices = SystemDevices;
        assert!(matches!(
            devices.list(MediaKind::Microphone),
            Err(DevicesError::Unsupported)
        ));
        assert!(matches!(
            devices.list(MediaKind::Speaker),
            Err(DevicesError::Unsupported)
        ));
    }

    #[test]
    #[cfg(not(feature = "camera"))]
    fn system_devices_camera_unsupported_without_feature() {
        let devices = SystemDevices;
        assert!(matches!(
            devices.list(MediaKind::Camera),
            Err(DevicesError::Unsupported)
        ));
    }
}
