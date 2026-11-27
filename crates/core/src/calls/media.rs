//! Audio of a call (8.2a): the identity of a LiveKit participant, the choice of an audio device, and,
//! with the `calls` feature, the LiveKit glue: the platform audio (devices, processing, remote
//! playback), the microphone track, and the view-model of a remote participant.
//!
//! The pure helpers are not feature-gated, so they are tested in every build. Without the `calls`
//! feature the glue is not built, and the items only it uses are unused.

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

use std::sync::Arc;

use tracing::debug;
#[cfg(feature = "calls")]
use tracing::warn;

#[cfg(feature = "calls")]
use livekit::options::TrackPublishOptions;
#[cfg(feature = "calls")]
use livekit::prelude::{
    LocalAudioTrack, LocalTrack, LocalTrackPublication, RemoteParticipant, TrackKind, TrackSource,
};
#[cfg(feature = "calls")]
use livekit::{PlatformAudio, PlayoutDeviceInfo, RecordingDeviceInfo};
#[cfg(feature = "calls")]
use std::collections::HashMap;

#[cfg(feature = "calls")]
use crate::api::calls::CallParticipantVm;
use crate::api::calls::{AudioDeviceVm, AudioSettings, ScreenSourceInfo};
use crate::api::{DeviceId, UserId};
use crate::ports::{CameraSource, ScreenSource};

/// What a join starts the media with: the microphone muted or not, and the audio settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct JoinMedia {
    /// Whether the microphone is published muted.
    pub(crate) mic_muted: bool,
    /// The audio settings the join starts with.
    pub(crate) settings: AudioSettings,
    /// Whether the camera is published at join (it goes on without the camera when it cannot start).
    pub(crate) camera_on: bool,
    /// The camera the join starts with; `None` is the default camera.
    pub(crate) camera_device: Option<String>,
}

/// Splits a LiveKit identity (`@user:server:DEVICE`) into its user and device. The device is the part
/// after the last `:`, so a server with a port (`@bob:host:8448:DEV`) keeps it. An identity without a
/// device part (its user part is not a valid user ID) gives `(None, None)`.
pub(crate) fn parse_identity(identity: &str) -> (Option<UserId>, Option<DeviceId>) {
    let Some((user, device)) = identity.rsplit_once(':') else {
        return (None, None);
    };
    if device.is_empty() || matrix_sdk::ruma::UserId::parse(user).is_err() {
        return (None, None);
    }
    (Some(UserId::from(user)), Some(DeviceId::from(device)))
}

/// The index in `devices` of the device `wanted`. `None` (the system default) and an ID that is not
/// listed both give `None`: the default device is used, and an unknown ID is only logged.
pub(crate) fn pick_device(devices: &[AudioDeviceVm], wanted: Option<&str>) -> Option<usize> {
    let wanted = wanted?;
    let found = devices.iter().position(|device| device.id == wanted);
    if found.is_none() {
        debug!("audio device {wanted} is not listed: the default device is used");
    }
    found
}

/// Opens the platform audio and applies `settings` to it. `None` when there is no audio device (or
/// the platform refuses it): the join goes on without audio. Device I/O: call it on a blocking thread.
#[cfg(feature = "calls")]
pub(crate) fn open_audio(settings: &AudioSettings) -> Option<PlatformAudio> {
    let audio = match PlatformAudio::new() {
        Ok(audio) => audio,
        Err(err) => {
            debug!("no audio device, the call has no audio: {err}");
            return None;
        }
    };
    apply_audio_settings(&audio, settings);
    Some(audio)
}

/// Selects the devices of `settings` and sets the processing. A device that cannot be selected, or a
/// processing setting the platform refuses, is logged and skipped. Device I/O: call it on a blocking
/// thread.
#[cfg(feature = "calls")]
pub(crate) fn apply_audio_settings(audio: &PlatformAudio, settings: &AudioSettings) {
    let inputs: Vec<RecordingDeviceInfo> = audio.recording_devices().collect();
    let input_list: Vec<AudioDeviceVm> = inputs
        .iter()
        .map(|device| AudioDeviceVm {
            id: device.id.as_str().to_owned(),
            name: device.name.clone(),
        })
        .collect();
    if let Some(device) =
        pick_device(&input_list, settings.input.as_deref()).and_then(|index| inputs.get(index))
        && let Err(err) = audio.switch_recording_device(&device.id)
    {
        debug!("cannot select the microphone: {err}");
    }

    let outputs: Vec<PlayoutDeviceInfo> = audio.playout_devices().collect();
    let output_list: Vec<AudioDeviceVm> = outputs
        .iter()
        .map(|device| AudioDeviceVm {
            id: device.id.as_str().to_owned(),
            name: device.name.clone(),
        })
        .collect();
    if let Some(device) =
        pick_device(&output_list, settings.output.as_deref()).and_then(|index| outputs.get(index))
        && let Err(err) = audio.switch_playout_device(&device.id)
    {
        debug!("cannot select the speaker: {err}");
    }
}

/// The microphones and speakers of the platform. Without an audio device, both lists are empty.
#[cfg(feature = "calls")]
pub(crate) async fn list_audio_devices() -> (Vec<AudioDeviceVm>, Vec<AudioDeviceVm>) {
    let listed = tokio::task::spawn_blocking(|| {
        PlatformAudio::new().ok().map(|audio| {
            let inputs = audio
                .recording_devices()
                .map(|device| AudioDeviceVm {
                    id: device.id.as_str().to_owned(),
                    name: device.name,
                })
                .collect();
            let outputs = audio
                .playout_devices()
                .map(|device| AudioDeviceVm {
                    id: device.id.as_str().to_owned(),
                    name: device.name,
                })
                .collect();
            (inputs, outputs)
        })
    })
    .await;
    match listed {
        Ok(Some(lists)) => lists,
        Ok(None) => (Vec::new(), Vec::new()),
        Err(err) => {
            warn!("cannot list the audio devices: {err}");
            (Vec::new(), Vec::new())
        }
    }
}

/// The microphones and speakers: without the `calls` feature there is no audio, so both are empty.
#[cfg(not(feature = "calls"))]
pub(crate) async fn list_audio_devices() -> (Vec<AudioDeviceVm>, Vec<AudioDeviceVm>) {
    (Vec::new(), Vec::new())
}

/// The cameras of `port`, listed off the async runtime. Without a port, or when the listing fails,
/// none.
pub(crate) async fn list_cameras(port: Option<Arc<dyn CameraSource>>) -> Vec<AudioDeviceVm> {
    let Some(port) = port else {
        return Vec::new();
    };
    match tokio::task::spawn_blocking(move || port.devices()).await {
        Ok(devices) => devices
            .into_iter()
            .map(|(id, name)| AudioDeviceVm { id, name })
            .collect(),
        Err(err) => {
            debug!("cannot list the cameras: {err}");
            Vec::new()
        }
    }
}

/// The screens and windows of `port`, listed off the async runtime. Without a port, none. A listing
/// that does not run to its end (the blocking task failed) is an error, with its message.
pub(crate) async fn list_screens(
    port: Option<Arc<dyn ScreenSource>>,
) -> Result<Vec<ScreenSourceInfo>, String> {
    let Some(port) = port else {
        return Ok(Vec::new());
    };
    match tokio::task::spawn_blocking(move || port.sources()).await {
        Ok(sources) => Ok(sources),
        Err(err) => {
            debug!("cannot list the screens: {err}");
            Err(err.to_string())
        }
    }
}

/// Publishes the microphone of `audio` in `live`, muted when `mic_muted`. `None` when the publish
/// fails: the call goes on without a microphone.
#[cfg(feature = "calls")]
pub(crate) async fn publish_mic(
    live: &livekit::Room,
    audio: &PlatformAudio,
    mic_muted: bool,
) -> Option<LocalTrackPublication> {
    let track = LocalAudioTrack::create_audio_track("mic", audio.rtc_source());
    // Muted before it is published, so no audio leaves before the publication is muted.
    if mic_muted {
        track.mute();
    }
    let options = TrackPublishOptions {
        source: TrackSource::Microphone,
        ..Default::default()
    };
    match live
        .local_participant()
        .publish_track(LocalTrack::Audio(track), options)
        .await
    {
        Ok(publication) => {
            if mic_muted {
                publication.mute();
            }
            Some(publication)
        }
        Err(err) => {
            warn!("cannot publish the microphone: {err}");
            None
        }
    }
}

/// The view-model of the remote participant `participant` with LiveKit identity `identity`: its
/// microphone and camera, from its published tracks.
#[cfg(feature = "calls")]
pub(crate) fn participant_vm(identity: &str, participant: &RemoteParticipant) -> CallParticipantVm {
    let (user, device) = parse_identity(identity);
    let mut vm = CallParticipantVm {
        identity: identity.to_owned(),
        user,
        device,
        has_mic: false,
        mic_muted: false,
        has_camera: false,
    };
    let publications: HashMap<_, _> = participant.track_publications();
    for publication in publications.values() {
        match publication.source() {
            TrackSource::Microphone if matches!(publication.kind(), TrackKind::Audio) => {
                vm.has_mic = true;
                vm.mic_muted = publication.is_muted();
            }
            TrackSource::Camera => vm.has_camera = true,
            _ => {}
        }
    }
    vm
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str) -> AudioDeviceVm {
        AudioDeviceVm {
            id: id.to_owned(),
            name: format!("device {id}"),
        }
    }

    #[test]
    fn parse_identity_splits_user_and_device() {
        let (user, device) = parse_identity("@bob:localhost:PHONE");

        assert_eq!(user, Some(UserId::from("@bob:localhost")));
        assert_eq!(device, Some(DeviceId::from("PHONE")));
    }

    #[test]
    fn parse_identity_keeps_server_port() {
        let (user, device) = parse_identity("@bob:host:8448:DEV");

        assert_eq!(user, Some(UserId::from("@bob:host:8448")));
        assert_eq!(device, Some(DeviceId::from("DEV")));
    }

    #[test]
    fn parse_identity_without_device_is_none() {
        assert_eq!(parse_identity("@bob:localhost"), (None, None));
        assert_eq!(parse_identity("not an identity"), (None, None));
        assert_eq!(parse_identity("@bob:localhost:"), (None, None));
    }

    #[test]
    fn pick_device_finds_id() {
        let devices = [device("a"), device("b")];

        assert_eq!(pick_device(&devices, Some("b")), Some(1));
    }

    #[test]
    fn pick_device_unknown_id_is_default() {
        let devices = [device("a")];

        assert_eq!(pick_device(&devices, Some("gone")), None);
        assert_eq!(pick_device(&devices, None), None);
    }

    #[test]
    fn audio_settings_default_is_system_devices() {
        let settings = AudioSettings::default();

        assert_eq!(settings.input, None);
        assert_eq!(settings.output, None);
    }
}
