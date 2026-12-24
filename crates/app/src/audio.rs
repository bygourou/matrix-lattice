//! Glue between the voice message I/O of the platform and the UI host: the recorder and the
//! player the Host calls, with the microphone and speaker of the settings. Without the `audio`
//! feature the Host reports voice messages as unsupported.

use std::path::PathBuf;
use std::sync::Arc;

#[cfg(feature = "audio")]
use std::path::Path;

#[cfg(feature = "audio")]
use ui::host::{HostPlayback, HostRecording, PlaybackProgress, RecordedVoice, RecordingProgress};
use ui::host::{PlayAudioFn, PlaySoundFn, StartRecordingFn, ValidateAudioFn};

/// Whether audio works in this build, and the Host's recorder and players. The devices are read
/// from the settings in `data_dir` at each call, so a change applies to the next recording or
/// playback.
#[cfg(feature = "audio")]
pub fn audio(
    data_dir: PathBuf,
) -> (
    bool,
    Arc<StartRecordingFn>,
    Arc<PlayAudioFn>,
    Arc<PlaySoundFn>,
    Arc<ValidateAudioFn>,
) {
    use lattice_core::api::settings::{AUDIO_INPUT_DEVICE, AUDIO_OUTPUT_DEVICE};
    use platform::audio::{CpalPlayer, CpalRecorder, Player, Recorder};

    let input_dir = data_dir.clone();
    let start_recording: Arc<StartRecordingFn> = Arc::new(move || {
        let device = device_setting(&input_dir, AUDIO_INPUT_DEVICE);
        CpalRecorder
            .start(device.as_deref())
            .map(|recording| -> Box<dyn HostRecording> { Box::new(VoiceRecording(recording)) })
            .map_err(|err| err.to_string())
    });
    let play_dir = data_dir.clone();
    let play_audio: Arc<PlayAudioFn> =
        Arc::new(move |bytes: Vec<u8>| decode_and_play(&bytes, 100, &play_dir));
    let sound_dir = data_dir;
    let play_sound: Arc<PlaySoundFn> =
        Arc::new(move |bytes: Vec<u8>, volume: u8| decode_and_play(&bytes, volume, &sound_dir));
    let validate_audio: Arc<ValidateAudioFn> = Arc::new(|bytes: &[u8]| {
        let pcm = platform::audio::decode(bytes).map_err(|err| err.to_string())?;
        if pcm.sample_rate == 0 {
            return Err("invalid sample rate".to_owned());
        }
        Ok(std::time::Duration::from_secs_f64(
            pcm.samples.len() as f64 / f64::from(pcm.sample_rate),
        ))
    });
    (
        true,
        start_recording,
        play_audio,
        play_sound,
        validate_audio,
    )
}

/// Decodes `bytes`, scales the samples to `volume` percent and starts playing on the speaker of
/// the settings in `data_dir`.
#[cfg(feature = "audio")]
fn decode_and_play(
    bytes: &[u8],
    volume: u8,
    data_dir: &Path,
) -> Result<Box<dyn HostPlayback>, String> {
    use lattice_core::api::settings::AUDIO_OUTPUT_DEVICE;
    use platform::audio::{CpalPlayer, Player};

    let mut pcm = platform::audio::decode(bytes).map_err(|err| err.to_string())?;
    let volume = f32::from(volume.min(100)) / 100.0;
    if (volume - 1.0).abs() > f32::EPSILON {
        for sample in &mut pcm.samples {
            *sample *= volume;
        }
    }
    let device = device_setting(data_dir, AUDIO_OUTPUT_DEVICE);
    CpalPlayer
        .play(pcm, device.as_deref())
        .map(|playback| -> Box<dyn HostPlayback> { Box::new(VoicePlayback(playback)) })
        .map_err(|err| err.to_string())
}

/// Without the `audio` feature: no microphone and no speaker, so audio is unsupported.
#[cfg(not(feature = "audio"))]
pub fn audio(
    _data_dir: PathBuf,
) -> (
    bool,
    Arc<StartRecordingFn>,
    Arc<PlayAudioFn>,
    Arc<PlaySoundFn>,
    Arc<ValidateAudioFn>,
) {
    let host = ui::host::Host::default();
    (
        host.audio_supported,
        host.start_recording,
        host.play_audio,
        host.play_sound,
        host.validate_audio,
    )
}

/// A device the settings choose: the stored id, or `None` when absent or empty (the default).
#[cfg(feature = "audio")]
fn device_setting(data_dir: &Path, key: &str) -> Option<String> {
    lattice_core::settings::read_device_value(data_dir, key)
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|id| !id.is_empty())
}

/// A recording of the platform, as the Host holds it.
#[cfg(feature = "audio")]
struct VoiceRecording(Box<dyn platform::audio::Recording>);

#[cfg(feature = "audio")]
impl HostRecording for VoiceRecording {
    fn progress(&self) -> RecordingProgress {
        let status = self.0.status();
        RecordingProgress {
            duration_ms: millis(status.duration),
            level: status.level,
            full: status.full,
        }
    }

    fn stop(self: Box<Self>) -> Result<RecordedVoice, String> {
        let this = *self;
        let clip = this.0.stop().map_err(|err| err.to_string())?;
        Ok(RecordedVoice {
            ogg: clip.ogg,
            duration_ms: millis(clip.duration),
            waveform: clip.waveform,
        })
    }

    fn cancel(self: Box<Self>) {
        let this = *self;
        this.0.cancel();
    }
}

/// A playback of the platform, as the Host holds it.
#[cfg(feature = "audio")]
struct VoicePlayback(Box<dyn platform::audio::Playback>);

#[cfg(feature = "audio")]
impl HostPlayback for VoicePlayback {
    fn progress(&self) -> PlaybackProgress {
        let status = self.0.status();
        PlaybackProgress {
            position_ms: millis(status.position),
            duration_ms: millis(status.duration),
            playing: status.playing,
            finished: status.finished,
        }
    }

    fn pause(&self) {
        self.0.pause();
    }

    fn resume(&self) {
        self.0.resume();
    }

    fn seek(&self, position_ms: u64) {
        self.0.seek(std::time::Duration::from_millis(position_ms));
    }

    fn set_speed(&self, speed: f32) {
        self.0.set_speed(speed);
    }

    fn stop(self: Box<Self>) {
        let this = *self;
        this.0.stop();
    }
}

/// A length in whole milliseconds, saturated at `u64::MAX`.
#[cfg(feature = "audio")]
fn millis(length: std::time::Duration) -> u64 {
    u64::try_from(length.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(all(test, not(feature = "audio")))]
mod tests {
    use super::*;

    #[test]
    fn audio_unsupported_without_feature() {
        let (supported, start_recording, play_audio, play_sound, validate_audio) =
            audio(PathBuf::from("unused"));
        assert!(!supported);
        assert!(start_recording().is_err());
        assert!(play_audio(Vec::new()).is_err());
        assert!(play_sound(Vec::new(), 100).is_err());
        assert!(validate_audio(&[]).is_err());
    }
}
