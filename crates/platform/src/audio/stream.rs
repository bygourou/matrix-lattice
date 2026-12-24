//! Voice message I/O, device-independent: the traits the rest of the app sees, the playback
//! core shared with the cpal implementation (`cpal_io`), and in-memory implementations for
//! tests and headless runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use super::{AudioError, Pcm, VoiceClip, VoiceEncoder};

/// State of a recording in progress, polled by the UI.
#[derive(Clone, Debug, Default)]
pub struct RecordingStatus {
    /// Length recorded so far.
    pub duration: Duration,
    /// RMS of the latest frame, in `0..=1`, for the live meter.
    pub level: f32,
    /// The recording reached `MAX_SECONDS`: it should be stopped now.
    pub full: bool,
}

/// A recording in progress. Dropping it discards the audio.
pub trait Recording: Send {
    /// Current state. Cheap: safe to call from the UI thread.
    fn status(&self) -> RecordingStatus;
    /// Ends the recording and returns the voice message.
    fn stop(self: Box<Self>) -> Result<VoiceClip, AudioError>;
    /// Ends the recording and discards the audio.
    fn cancel(self: Box<Self>);
}

/// Starts recordings. `device` is the id of a microphone (`cpal` device id as text), or `None`
/// for the default one. An unknown id falls back to the default.
pub trait Recorder: Send + Sync {
    /// Opens the microphone and starts recording.
    fn start(&self, device: Option<&str>) -> Result<Box<dyn Recording>, AudioError>;
}

/// State of a playback, polled by the UI.
#[derive(Clone, Debug, Default)]
pub struct PlaybackStatus {
    /// Position of the playback head.
    pub position: Duration,
    /// Length of the audio.
    pub duration: Duration,
    /// Not paused and not finished.
    pub playing: bool,
    /// The audio ran out. `seek` brings the playback back.
    pub finished: bool,
}

/// A playback in progress. Dropping it stops the sound.
pub trait Playback: Send {
    /// Current state. Cheap: safe to call from the UI thread.
    fn status(&self) -> PlaybackStatus;
    /// Silences the output, keeping the position.
    fn pause(&self);
    /// Resumes after `pause`.
    fn resume(&self);
    /// Moves the playback head, clamped to the length. Also clears `finished`.
    fn seek(&self, to: Duration);
    /// Changes the playback speed (1.0 is normal; the player clamps it to a usable range).
    fn set_speed(&self, speed: f32);
    /// Stops the sound and releases the device.
    fn stop(self: Box<Self>);
}

/// Starts playbacks. `device` is the id of a speaker (`cpal` device id as text), or `None` for
/// the default one. An unknown id falls back to the default.
pub trait Player: Send + Sync {
    /// Starts playing `pcm` (mono, at its own sample rate) from the beginning.
    fn play(&self, pcm: Pcm, device: Option<&str>) -> Result<Box<dyn Playback>, AudioError>;
}

/// Playback position over mono samples at the output rate. The audio callback reads it through
/// `fill`; the UI pauses, resumes, seeks and reads the status. Every mutable field is atomic, so
/// the audio callback takes no lock.
pub(crate) struct Cursor {
    samples: Arc<[f32]>,
    rate: u32,
    /// Position of the next mono sample to play, in source samples (fractional for speed changes).
    position: AtomicU64,
    /// Playback speed, as the bits of an `f32`.
    speed: AtomicU32,
    paused: AtomicBool,
    finished: AtomicBool,
}

/// The slowest playback speed a cursor accepts.
pub(crate) const MIN_SPEED: f32 = 0.25;
/// The fastest playback speed a cursor accepts.
pub(crate) const MAX_SPEED: f32 = 4.0;

impl Cursor {
    /// A cursor at the start of `samples`, which play at `rate` Hz.
    pub(crate) fn new(samples: Arc<[f32]>, rate: u32) -> Self {
        Self {
            samples,
            rate: rate.max(1),
            position: AtomicU64::new(0.0_f64.to_bits()),
            speed: AtomicU32::new(1.0_f32.to_bits()),
            paused: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        }
    }

    /// Writes the next samples into `out`, interleaved with `channels` per frame. Each mono
    /// sample goes to every channel. Silence while paused or finished; `finished` is set when
    /// the samples run out. A seek made while this runs wins over the position it advances.
    ///
    /// The speed scales how far the head moves per output frame, interpolating between samples
    /// (the pitch follows the speed, as with a tape player).
    pub(crate) fn fill(&self, out: &mut [f32], channels: usize) {
        if self.paused.load(Ordering::Acquire) || self.finished.load(Ordering::Acquire) {
            out.fill(0.0);
            return;
        }
        let start = f64::from_bits(self.position.load(Ordering::Acquire));
        let speed = f64::from(self.speed());
        let len = self.samples.len() as f64;
        let mut position = start;
        for frame in out.chunks_mut(channels.max(1)) {
            let sample = if position >= len {
                self.finished.store(true, Ordering::Release);
                0.0
            } else {
                let index = position.floor() as usize;
                let fraction = position - index as f64;
                let a = self.samples.get(index).copied().unwrap_or(0.0);
                let b = self.samples.get(index + 1).copied().unwrap_or(a);
                position += speed;
                if position >= len {
                    self.finished.store(true, Ordering::Release);
                }
                a + (b - a) * fraction as f32
            };
            frame.fill(sample);
        }
        let position = position.min(len);
        let _ = self.position.compare_exchange(
            start.to_bits(),
            position.to_bits(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Current state.
    pub(crate) fn status(&self) -> PlaybackStatus {
        let paused = self.paused.load(Ordering::Acquire);
        let finished = self.finished.load(Ordering::Acquire);
        PlaybackStatus {
            position: self.time_of(f64::from_bits(self.position.load(Ordering::Acquire))),
            duration: self.time_of(self.samples.len() as f64),
            playing: !paused && !finished,
            finished,
        }
    }

    /// Silences the output, keeping the position.
    pub(crate) fn pause(&self) {
        self.paused.store(true, Ordering::Release);
    }

    /// Lifts a pause.
    pub(crate) fn resume(&self) {
        self.paused.store(false, Ordering::Release);
    }

    /// Moves the playback head to `to`, clamped to the length, and clears `finished`.
    pub(crate) fn seek(&self, to: Duration) {
        let frame = to.as_secs_f64() * f64::from(self.rate);
        let frame = frame.min(self.samples.len() as f64);
        self.position.store(frame.to_bits(), Ordering::Release);
        self.finished.store(false, Ordering::Release);
    }

    /// Changes the playback speed, clamped to [`MIN_SPEED`]..=[`MAX_SPEED`].
    pub(crate) fn set_speed(&self, speed: f32) {
        let speed = if speed.is_finite() {
            speed.clamp(MIN_SPEED, MAX_SPEED)
        } else {
            1.0
        };
        self.speed.store(speed.to_bits(), Ordering::Release);
    }

    /// The playback speed now.
    pub(crate) fn speed(&self) -> f32 {
        f32::from_bits(self.speed.load(Ordering::Acquire))
    }

    /// Time of a mono sample index.
    fn time_of(&self, frames: f64) -> Duration {
        Duration::from_secs_f64(frames / f64::from(self.rate))
    }
}

/// Linear resampling of mono samples from `from` Hz to `to` Hz. Output sample `k` sits at input
/// position `k * from / to`. Returns nothing when a rate is zero.
pub(crate) fn resample_linear(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == 0 || to == 0 {
        return Vec::new();
    }
    if from == to {
        return samples.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let len = (samples.len() as f64 / step) as usize;
    (0..len)
        .map_while(|k| {
            let position = k as f64 * step;
            let index = position as usize;
            let a = *samples.get(index)?;
            let b = samples.get(index + 1).copied().unwrap_or(a);
            Some(a + (b - a) * (position - index as f64) as f32)
        })
        .collect()
}

/// The status of a recording, read from its encoder.
pub(crate) fn recording_status(encoder: &VoiceEncoder) -> RecordingStatus {
    RecordingStatus {
        duration: encoder.duration(),
        level: encoder.levels().last().copied().unwrap_or(0.0),
        full: encoder.is_full(),
    }
}

/// Recorder that replays fixed samples, for tests and headless runs. `start` feeds all the
/// samples into a `VoiceEncoder` at once, so the status is final from the start. The device
/// argument is ignored.
pub struct MemoryRecorder {
    samples: Vec<f32>,
    rate: u32,
}

impl MemoryRecorder {
    /// A recorder that will "record" `samples` (mono) at `rate` Hz.
    pub fn new(samples: Vec<f32>, rate: u32) -> Self {
        Self { samples, rate }
    }
}

impl Recorder for MemoryRecorder {
    fn start(&self, _device: Option<&str>) -> Result<Box<dyn Recording>, AudioError> {
        let mut encoder = VoiceEncoder::new(self.rate, 1)?;
        encoder.push(&self.samples);
        Ok(Box::new(MemoryRecording { encoder }))
    }
}

/// The recording of a `MemoryRecorder`.
struct MemoryRecording {
    encoder: VoiceEncoder,
}

impl Recording for MemoryRecording {
    fn status(&self) -> RecordingStatus {
        recording_status(&self.encoder)
    }

    fn stop(self: Box<Self>) -> Result<VoiceClip, AudioError> {
        let this = *self;
        this.encoder.finish()
    }

    fn cancel(self: Box<Self>) {
        drop(self);
    }
}

/// Player that outputs nothing, for tests and headless runs. The sound is not played and the
/// position does not move with time: it moves only with `seek`, so tests drive the playback
/// through `Playback::seek` and `status`. The device argument is ignored, and the samples keep
/// their own sample rate (no resampling).
pub struct MemoryPlayer;

impl Player for MemoryPlayer {
    fn play(&self, pcm: Pcm, _device: Option<&str>) -> Result<Box<dyn Playback>, AudioError> {
        if pcm.sample_rate == 0 {
            return Err(AudioError::Format(
                "sample rate must not be zero".to_owned(),
            ));
        }
        let cursor = Cursor::new(pcm.samples.into(), pcm.sample_rate);
        Ok(Box::new(MemoryPlayback {
            cursor: Arc::new(cursor),
        }))
    }
}

/// The playback of a `MemoryPlayer`.
struct MemoryPlayback {
    cursor: Arc<Cursor>,
}

impl Playback for MemoryPlayback {
    fn status(&self) -> PlaybackStatus {
        self.cursor.status()
    }

    fn pause(&self) {
        self.cursor.pause();
    }

    fn resume(&self) {
        self.cursor.resume();
    }

    fn seek(&self, to: Duration) {
        self.cursor.seek(to);
    }

    fn set_speed(&self, speed: f32) {
        self.cursor.set_speed(speed);
    }

    fn stop(self: Box<Self>) {
        drop(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{SAMPLE_RATE, WAVEFORM_LEN};

    fn cursor_of(samples: &[f32], rate: u32) -> Cursor {
        Cursor::new(samples.into(), rate)
    }

    fn assert_secs(actual: Duration, expected: f64) {
        assert!(
            (actual.as_secs_f64() - expected).abs() < 1e-6,
            "{actual:?} is not {expected} s"
        );
    }

    #[test]
    fn cursor_fills_all_channels_and_finishes() {
        let cursor = cursor_of(&[0.5, 0.25], 1);
        let mut out = [9.0; 6];
        cursor.fill(&mut out, 2);
        assert_eq!(out, [0.5, 0.5, 0.25, 0.25, 0.0, 0.0]);
        let status = cursor.status();
        assert!(status.finished);
        assert!(!status.playing);
    }

    #[test]
    fn cursor_silent_while_paused() {
        let cursor = cursor_of(&[0.5; 4], 1);
        cursor.pause();
        let mut out = [1.0; 4];
        cursor.fill(&mut out, 2);
        assert_eq!(out, [0.0; 4]);
        assert_eq!(cursor.status().position, Duration::ZERO);
        assert!(!cursor.status().playing);

        cursor.resume();
        cursor.fill(&mut out, 2);
        assert_eq!(out, [0.5; 4]);
    }

    #[test]
    fn cursor_seek_moves_position() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let cursor = cursor_of(&samples, 10);
        cursor.seek(Duration::from_millis(500));
        assert_secs(cursor.status().position, 0.5);
        let mut out = [0.0; 2];
        cursor.fill(&mut out, 1);
        assert_eq!(out, [5.0, 6.0]);
        assert_secs(cursor.status().position, 0.7);
        assert_secs(cursor.status().duration, 10.0);

        // Seeking past the end clamps to the end, and a later seek back clears `finished`.
        cursor.seek(Duration::from_secs(60));
        assert_secs(cursor.status().position, 10.0);
        cursor.fill(&mut out, 1);
        assert!(cursor.status().finished);
        cursor.seek(Duration::ZERO);
        assert!(!cursor.status().finished);
    }

    #[test]
    fn cursor_speed_advances_faster_and_slower() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let cursor = cursor_of(&samples, 10);
        cursor.set_speed(2.0);
        let mut out = [0.0; 4];
        cursor.fill(&mut out, 1);
        assert_eq!(out, [0.0, 2.0, 4.0, 6.0]);
        assert_secs(cursor.status().position, 0.8);

        cursor.seek(Duration::ZERO);
        cursor.set_speed(0.5);
        cursor.fill(&mut out, 1);
        assert_eq!(out, [0.0, 0.5, 1.0, 1.5]);
        assert_secs(cursor.status().position, 0.2);

        // Out-of-range and non-finite speeds are clamped or ignored.
        cursor.set_speed(100.0);
        assert_eq!(cursor.speed(), MAX_SPEED);
        cursor.set_speed(-1.0);
        assert_eq!(cursor.speed(), MIN_SPEED);
        cursor.set_speed(f32::NAN);
        assert_eq!(cursor.speed(), 1.0);
    }

    #[test]
    fn cursor_clamps_position_and_finishes_at_double_speed() {
        let cursor = cursor_of(&[0.0, 1.0, 2.0], 3);
        cursor.set_speed(2.0);
        let mut out = [0.0; 4];
        cursor.fill(&mut out, 1);
        let status = cursor.status();
        assert_eq!(status.position, status.duration);
        assert!(status.finished);
        assert!(!status.playing);
    }

    #[test]
    fn resample_linear_doubles_rate() {
        let out = resample_linear(&[0.0, 1.0, 0.0], 1, 2);
        assert_eq!(out.len(), 6);
        let expected = [0.0, 0.5, 1.0, 0.5, 0.0, 0.0];
        for (got, want) in out.iter().zip(expected) {
            assert!((got - want).abs() < 1e-6, "{out:?}");
        }
        assert_eq!(resample_linear(&[0.25, 0.5], 48_000, 48_000), [0.25, 0.5]);
        assert!(resample_linear(&[0.25], 0, 48_000).is_empty());
    }

    #[test]
    fn memory_recorder_produces_clip() -> Result<(), AudioError> {
        // Half a second of a sine wave at 48 kHz.
        let samples: Vec<f32> = (0..24_000).map(|i| 0.5 * (i as f32 * 0.05).sin()).collect();
        let recording = MemoryRecorder::new(samples, SAMPLE_RATE).start(None)?;

        let status = recording.status();
        assert!((status.duration.as_secs_f64() - 0.5).abs() < 0.01);
        assert!(status.level > 0.0);
        assert!(!status.full);

        let clip = recording.stop()?;
        assert!((clip.duration.as_secs_f64() - 0.5).abs() < 0.01);
        assert_eq!(clip.waveform.len(), WAVEFORM_LEN);
        assert!(!clip.ogg.is_empty());
        Ok(())
    }

    #[test]
    fn memory_player_reports_duration() -> Result<(), AudioError> {
        // Two seconds at 1 kHz.
        let pcm = Pcm {
            samples: vec![0.0; 2_000],
            sample_rate: 1_000,
        };
        let playback = MemoryPlayer.play(pcm, None)?;
        let status = playback.status();
        assert_secs(status.duration, 2.0);
        assert!(status.playing);

        playback.seek(Duration::from_millis(1_500));
        assert_secs(playback.status().position, 1.5);
        playback.pause();
        assert!(!playback.status().playing);
        playback.stop();
        Ok(())
    }
}
