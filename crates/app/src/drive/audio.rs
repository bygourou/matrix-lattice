//! The microphone and the speaker of a drive instance: a recording is a tone as long as the time it
//! ran, and what would play is noted with the notifications, so no real device is used. `HostNotification`
//! lines say whether they are silent, so a tester can count the sounds of a notification.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use platform::audio::VoiceEncoder;
use ui::host::{HostPlayback, HostRecording, PlaybackProgress, RecordedVoice, RecordingProgress};

/// The sample rate of the tone, in Hz.
const RATE: u32 = 48_000;
/// The pitch of the tone, in Hz.
const PITCH: f32 = 440.0;
/// How long everything plays, in milliseconds.
const PLAY_MS: u64 = 1_000;

/// The lines a tester reads with `notifications`.
type Notes = Arc<Mutex<Vec<String>>>;

fn note(notes: &Notes, line: String) {
    notes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(line);
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A recording in progress. The notes say when the microphone opens and closes.
pub struct Recording {
    started: Instant,
    notes: Notes,
}

impl Recording {
    pub fn start(notes: Notes) -> Self {
        note(&notes, "microphone: on".to_owned());
        Self {
            started: Instant::now(),
            notes,
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        note(&self.notes, "microphone: off".to_owned());
    }
}

impl HostRecording for Recording {
    fn progress(&self) -> RecordingProgress {
        RecordingProgress {
            duration_ms: elapsed_ms(self.started),
            level: 0.5,
            full: false,
        }
    }

    fn stop(self: Box<Self>) -> Result<RecordedVoice, String> {
        tone(elapsed_ms(self.started))
    }

    fn cancel(self: Box<Self>) {}
}

/// An Ogg Opus file of `length_ms` of tone.
fn tone(length_ms: u64) -> Result<RecordedVoice, String> {
    let samples: Vec<f32> = (0..length_ms * u64::from(RATE) / 1000)
        .map(|at| {
            // Whole periods: the position in a second is enough, and stays exact.
            let second = (at % u64::from(RATE)) as f32 / RATE as f32;
            (second * PITCH * std::f32::consts::TAU).sin() * 0.3
        })
        .collect();
    let mut encoder = VoiceEncoder::new(RATE, 1).map_err(|err| err.to_string())?;
    encoder.push(&samples);
    let clip = encoder.finish().map_err(|err| err.to_string())?;
    Ok(RecordedVoice {
        ogg: clip.ogg,
        duration_ms: u64::try_from(clip.duration.as_millis()).unwrap_or(u64::MAX),
        waveform: clip.waveform,
    })
}

/// A sound that plays nowhere, for [`PLAY_MS`].
pub struct Playback(Instant);

impl Playback {
    /// Notes that `what` plays.
    pub fn start(notes: &Notes, what: &str) -> Self {
        note(notes, format!("plays: {what}"));
        Self(Instant::now())
    }
}

impl HostPlayback for Playback {
    fn progress(&self) -> PlaybackProgress {
        let position_ms = elapsed_ms(self.0).min(PLAY_MS);
        PlaybackProgress {
            position_ms,
            duration_ms: PLAY_MS,
            playing: position_ms < PLAY_MS,
            finished: position_ms == PLAY_MS,
        }
    }

    fn pause(&self) {}

    fn resume(&self) {}

    fn seek(&self, _position_ms: u64) {}

    fn set_speed(&self, _speed: f32) {}

    fn stop(self: Box<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_is_a_voice_message_of_its_length() {
        let voice = tone(500).expect("a voice message");
        assert!((450..=550).contains(&voice.duration_ms), "{voice:?}");
        assert!(platform::audio::decode(&voice.ogg).is_ok());
    }

    #[test]
    fn the_microphone_is_noted_on_and_off() {
        let notes = Notes::default();
        Box::new(Recording::start(Arc::clone(&notes))).cancel();
        assert_eq!(
            *notes.lock().expect("the notes"),
            ["microphone: on", "microphone: off"]
        );
    }
}
