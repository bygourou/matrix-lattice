//! Voice message I/O, device-independent: the traits the rest of the app sees, the playback
//! core shared with the cpal implementation (`cpal_io`), and in-memory implementations for
//! tests and headless runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use super::stretch::Stretcher;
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
/// a [`PlaybackEngine`]; the UI pauses, resumes, seeks and reads the status. Every mutable
/// field is atomic, so the audio callback takes no lock.
pub(crate) struct Cursor {
    samples: Arc<[f32]>,
    rate: u32,
    /// Packed seek generation and target (see `pack_seek`), written by `seek`.
    seek: AtomicU64,
    /// Playback progress in source samples, written only by the audio callback.
    progress: AtomicU64,
    /// Generation the callback has acknowledged, so `status` uses the seek target until then.
    ack_gen: AtomicU64,
    /// Generation at which playback ran out (`u64::MAX` while not finished).
    finished_gen: AtomicU64,
    /// Playback speed, as the bits of an `f32`.
    speed: AtomicU32,
    paused: AtomicBool,
}

/// The slowest playback speed a cursor accepts.
pub(crate) const MIN_SPEED: f32 = 0.25;
/// The fastest playback speed a cursor accepts.
pub(crate) const MAX_SPEED: f32 = 4.0;

/// Fractional source-sample bits in a packed seek command.
const SEEK_FRAC_BITS: u32 = 16;
/// Bits reserved for the fixed-point source position in a packed seek command.
const SEEK_POS_BITS: u32 = 45;
/// Bits reserved for the seek generation in a packed seek command.
const SEEK_SEQ_BITS: u32 = 64 - SEEK_POS_BITS;
const SEEK_POS_SCALE: f64 = (1u64 << SEEK_FRAC_BITS) as f64;
const SEEK_POS_MASK: u64 = (1u64 << SEEK_POS_BITS) - 1;
const SEEK_SEQ_MASK: u64 = (1u64 << SEEK_SEQ_BITS) - 1;

/// Packs a seek generation and source position into one consistent atomic value.
fn pack_seek(seq: u64, frames: f64) -> u64 {
    let fixed = (frames.max(0.0) * SEEK_POS_SCALE)
        .round()
        .min(SEEK_POS_MASK as f64) as u64;
    ((seq & SEEK_SEQ_MASK) << SEEK_POS_BITS) | fixed
}

/// Unpacks a seek generation and source position.
fn unpack_seek(packed: u64) -> (u64, f64) {
    let seq = (packed >> SEEK_POS_BITS) & SEEK_SEQ_MASK;
    let frames = (packed & SEEK_POS_MASK) as f64 / SEEK_POS_SCALE;
    (seq, frames)
}

impl Cursor {
    /// A cursor at the start of `samples`, which play at `rate` Hz.
    pub(crate) fn new(samples: Arc<[f32]>, rate: u32) -> Self {
        Self {
            samples,
            rate: rate.max(1),
            seek: AtomicU64::new(0),
            progress: AtomicU64::new(0.0_f64.to_bits()),
            ack_gen: AtomicU64::new(0),
            finished_gen: AtomicU64::new(u64::MAX),
            speed: AtomicU32::new(1.0_f32.to_bits()),
            paused: AtomicBool::new(false),
        }
    }

    /// Current seek command: its generation and target source position in samples.
    fn seek_state(&self) -> (u64, f64) {
        unpack_seek(self.seek.load(Ordering::Acquire))
    }

    /// Acknowledges seek `seq` with playback at `pos` source samples.
    fn ack_seek(&self, seq: u64, pos: f64) {
        self.progress.store(pos.to_bits(), Ordering::Release);
        self.ack_gen.store(seq, Ordering::Release);
    }

    /// Stores callback progress in source samples.
    fn set_progress(&self, pos: f64) {
        self.progress.store(pos.to_bits(), Ordering::Release);
    }

    /// Marks playback as finished at `seq`.
    fn mark_finished(&self, seq: u64) {
        self.finished_gen.store(seq, Ordering::Release);
    }

    /// Whether the audio callback is paused.
    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    /// Current state.
    pub(crate) fn status(&self) -> PlaybackStatus {
        let paused = self.paused.load(Ordering::Acquire);
        let len = self.samples.len() as f64;
        let (frames, finished) = loop {
            let (seq, target) = self.seek_state();
            let ack = self.ack_gen.load(Ordering::Acquire);
            let frames = if ack != seq {
                target
            } else {
                f64::from_bits(self.progress.load(Ordering::Acquire))
            };
            let finished = self.finished_gen.load(Ordering::Acquire) == seq;
            if self.seek_state().0 == seq {
                break (frames, finished);
            }
        };
        PlaybackStatus {
            position: self.time_of(frames.min(len)),
            duration: self.time_of(len),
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
        let frame = frame.clamp(0.0, self.samples.len() as f64);
        loop {
            let current = self.seek.load(Ordering::Acquire);
            let seq = ((current >> SEEK_POS_BITS).wrapping_add(1)) & SEEK_SEQ_MASK;
            let next = pack_seek(seq, frame);
            if self
                .seek
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                break;
            }
        }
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

/// The callback side of a playback: the shared atomic [`Cursor`] plus the preallocated
/// stretcher and hop buffers. Only the audio callback touches this state; all allocation
/// happens in [`PlaybackEngine::new`], so filling is real-time safe.
pub(crate) struct PlaybackEngine {
    cursor: Arc<Cursor>,
    stretcher: Stretcher,
    hop: Vec<f32>,
    hop_pos: usize,
    hop_len: usize,
    hop_source_start: f64,
    hop_speed: f32,
    hop_last: bool,
    hop_stale: bool,
    hop_switch_direct: bool,
    hop_continuation: f64,
    mode: Mode,
    direct_pos: f64,
    play_pos: f64,
    last_seek_gen: u64,
    done: bool,
    audible: bool,
    short: bool,
    crossfade_from_seek: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Direct,
    Stretch,
}

impl PlaybackEngine {
    /// Builds the callback state for `cursor`, preallocating every buffer it uses.
    pub(crate) fn new(cursor: Arc<Cursor>) -> Self {
        let stretcher = Stretcher::new(cursor.rate);
        let hop = stretcher.hop();
        let short = cursor.samples.len() <= hop * (MAX_SPEED as usize);
        let (seq, pos) = cursor.seek_state();
        let mode = if cursor.speed() == 1.0 {
            Mode::Direct
        } else {
            Mode::Stretch
        };
        let mut stretcher = stretcher;
        stretcher.reset(pos);
        cursor.ack_seek(seq, pos);
        Self {
            cursor,
            stretcher,
            hop: vec![0.0; hop],
            hop_pos: 0,
            hop_len: 0,
            hop_source_start: pos,
            hop_speed: 1.0,
            hop_last: false,
            hop_stale: false,
            hop_switch_direct: false,
            hop_continuation: pos,
            mode,
            direct_pos: pos,
            play_pos: pos,
            last_seek_gen: seq,
            done: false,
            audible: false,
            short,
            crossfade_from_seek: false,
        }
    }

    /// Fills mono output samples. Real-time safe: no lock, allocation or blocking.
    pub(crate) fn fill_mono(&mut self, out: &mut [f32]) {
        if out.is_empty() {
            return;
        }
        self.sync_seek();
        if self.cursor.is_paused() {
            self.prepare_pause();
            out.fill(0.0);
            self.audible = false;
            return;
        }
        if self.short {
            self.fill_short(out);
            return;
        }
        let mut written = 0;
        while written < out.len() {
            self.sync_seek();
            if self.cursor.is_paused() {
                self.prepare_pause();
                out[written..].fill(0.0);
                self.audible = false;
                return;
            }
            if self.done {
                out[written..].fill(0.0);
                return;
            }
            if self.hop_pos < self.hop_len {
                let take = (self.hop_len - self.hop_pos).min(out.len() - written);
                out[written..written + take]
                    .copy_from_slice(&self.hop[self.hop_pos..self.hop_pos + take]);
                self.hop_pos += take;
                if !self.hop_stale {
                    let len = self.cursor.samples.len() as f64;
                    let pos = (self.hop_source_start
                        + self.hop_pos as f64 * f64::from(self.hop_speed))
                    .min(len);
                    self.play_pos = pos;
                    self.cursor.set_progress(pos);
                    self.audible = true;
                }
                written += take;
                if self.hop_pos >= self.hop_len {
                    self.finish_hop();
                }
                continue;
            }
            if self.mode == Mode::Direct {
                let speed = self.cursor.speed();
                if speed == 1.0 {
                    self.fill_direct(&mut out[written..]);
                    written = out.len();
                    if self.done {
                        return;
                    }
                    continue;
                }
                self.mode = Mode::Stretch;
                self.stretcher.reset(self.direct_pos);
            }
            if self.mode == Mode::Stretch && !self.generate_stretch_hop() {
                out[written..].fill(0.0);
                self.mark_finished();
                return;
            }
        }
    }

    /// Fills interleaved output (`channels` copies of each mono sample).
    #[cfg(test)]
    pub(crate) fn fill(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let mut one = [0.0_f32; 1];
        for frame in out.chunks_mut(channels) {
            self.fill_mono(&mut one);
            frame.fill(one[0]);
        }
    }

    /// Detects a new seek command and applies it. The old overlap tail is kept when audio
    /// was playing, so the next hop crossfades instead of clicking.
    fn sync_seek(&mut self) {
        let (seq, target) = self.cursor.seek_state();
        if seq == self.last_seek_gen {
            return;
        }
        self.last_seek_gen = seq;
        let len = self.cursor.samples.len() as f64;
        let active = self.audible && !self.done && !self.cursor.is_paused() && target < len;
        self.done = false;
        self.play_pos = target;
        if self.short {
            self.hop_len = 0;
            self.hop_pos = 0;
            self.hop_stale = false;
            self.direct_pos = target;
            self.cursor.ack_seek(seq, target);
            self.audible = false;
            self.crossfade_from_seek = false;
            return;
        }
        if active {
            match self.mode {
                Mode::Direct => {
                    self.hop_len = 0;
                    self.hop_pos = 0;
                    self.hop_stale = false;
                    self.start_direct_crossfade(target);
                }
                Mode::Stretch => {
                    if self.hop_pos < self.hop_len {
                        self.hop_stale = true;
                    } else {
                        self.hop_len = 0;
                        self.hop_pos = 0;
                        self.hop_stale = false;
                    }
                    self.stretcher.start_at(target);
                }
            }
            self.crossfade_from_seek = true;
            self.cursor.ack_seek(seq, target);
            self.audible = false;
            return;
        }
        self.reset_clean(target);
        self.cursor.ack_seek(seq, target);
    }

    /// Drops any pending pre-seek crossfade and restarts cleanly at `pos`.
    fn reset_clean(&mut self, pos: f64) {
        self.hop_len = 0;
        self.hop_pos = 0;
        self.hop_stale = false;
        self.hop_last = false;
        self.hop_switch_direct = false;
        self.crossfade_from_seek = false;
        self.direct_pos = pos;
        self.play_pos = pos;
        if self.cursor.speed() == 1.0 {
            self.mode = Mode::Direct;
        } else {
            self.mode = Mode::Stretch;
        }
        self.stretcher.reset(pos);
        self.audible = false;
    }

    /// Before a paused callback returns, discard seek-crossfade audio that would replay
    /// pre-seek samples on resume.
    fn prepare_pause(&mut self) {
        if self.hop_stale || self.crossfade_from_seek {
            let pos = self.play_pos;
            self.reset_clean(pos);
        }
    }

    /// Builds a hop that crossfades from the old direct source to `target` over one hop.
    fn start_direct_crossfade(&mut self, target: f64) {
        let old = self.direct_pos;
        let hop = self.hop.len();
        let len = self.cursor.samples.len() as f64;
        for (j, slot) in self.hop.iter_mut().enumerate().take(hop) {
            let fade_in = hann_step(j, hop);
            let fade_out = 1.0 - fade_in;
            let old_s = sample_linear(&self.cursor.samples, old + j as f64);
            let new_s = sample_linear(&self.cursor.samples, target + j as f64);
            *slot = fade_out * old_s + fade_in * new_s;
        }
        let next = target + hop as f64;
        self.hop_pos = 0;
        self.hop_len = hop;
        self.hop_source_start = target;
        self.hop_speed = 1.0;
        self.hop_last = next >= len;
        self.hop_stale = false;
        self.hop_switch_direct = false;
        self.hop_continuation = next;
        self.direct_pos = next;
    }

    /// Streams direct (speed 1.0) source samples into the remaining output.
    fn fill_direct(&mut self, out: &mut [f32]) {
        if out.is_empty() {
            return;
        }
        let len = self.cursor.samples.len() as f64;
        let mut written = 0;
        while written < out.len() {
            if self.direct_pos >= len {
                self.cursor.set_progress(len);
                self.mark_finished();
                out[written..].fill(0.0);
                return;
            }
            out[written] = sample_linear(&self.cursor.samples, self.direct_pos);
            written += 1;
            self.direct_pos += 1.0;
            let pos = self.direct_pos.min(len);
            self.play_pos = pos;
            if self.direct_pos >= len {
                self.cursor.set_progress(len);
                self.mark_finished();
                out[written..].fill(0.0);
                return;
            }
        }
        self.cursor.set_progress(self.direct_pos.min(len));
        self.audible = true;
    }

    /// Streams a short clip (shorter than one window) by linear resampling.
    fn fill_short(&mut self, out: &mut [f32]) {
        let len = self.cursor.samples.len() as f64;
        let mut written = 0;
        while written < out.len() {
            self.sync_seek();
            if self.cursor.is_paused() {
                self.prepare_pause();
                out[written..].fill(0.0);
                self.audible = false;
                return;
            }
            if self.done {
                out[written..].fill(0.0);
                return;
            }
            let speed = f64::from(self.cursor.speed());
            let mut pos = self.direct_pos;
            while written < out.len() {
                if pos >= len {
                    self.direct_pos = len;
                    self.play_pos = len;
                    self.cursor.set_progress(len);
                    self.mark_finished();
                    out[written..].fill(0.0);
                    return;
                }
                out[written] = if speed == 1.0 && pos.fract() == 0.0 {
                    let index = pos as usize;
                    self.cursor.samples.get(index).copied().unwrap_or(0.0)
                } else {
                    sample_linear(&self.cursor.samples, pos)
                };
                written += 1;
                pos += speed;
                self.audible = true;
            }
            self.direct_pos = pos;
            self.play_pos = pos.min(len);
            self.cursor.set_progress(self.play_pos);
            if pos >= len {
                self.direct_pos = len;
                self.play_pos = len;
                self.cursor.set_progress(len);
                self.mark_finished();
                out[written..].fill(0.0);
                return;
            }
        }
    }

    /// Generates the next WSOLA hop into `self.hop`.
    fn generate_stretch_hop(&mut self) -> bool {
        let len = self.cursor.samples.len() as f64;
        if self.stretcher.nominal() >= len - 1e-9 {
            return false;
        }
        let speed = self.cursor.speed();
        let info = self.stretcher.next_hop(&self.cursor.samples, speed);
        let hop = self.hop.len();
        self.hop[..hop].copy_from_slice(self.stretcher.out());
        self.hop_pos = 0;
        self.hop_len = hop;
        self.hop_source_start = info.source_start;
        self.hop_speed = info.speed;
        self.hop_last = info.last;
        self.hop_stale = false;
        self.hop_switch_direct = speed == 1.0;
        self.hop_continuation = self.stretcher.continuation();
        true
    }

    /// Finishes a hop once its last sample has been emitted.
    fn finish_hop(&mut self) {
        let stale = self.hop_stale;
        let last = self.hop_last;
        let switch = self.hop_switch_direct;
        let continuation = self.hop_continuation;
        self.hop_len = 0;
        self.hop_pos = 0;
        self.hop_stale = false;
        self.hop_last = false;
        self.hop_switch_direct = false;
        if stale {
            return;
        }
        self.crossfade_from_seek = false;
        if last {
            let len = self.cursor.samples.len() as f64;
            self.play_pos = len;
            self.direct_pos = len;
            self.cursor.set_progress(len);
            self.mark_finished();
            return;
        }
        if switch && self.cursor.speed() == 1.0 {
            self.mode = Mode::Direct;
            self.direct_pos = continuation;
            self.stretcher.reset(continuation);
        }
    }

    /// Records that the source ran out for the current seek generation.
    fn mark_finished(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        self.audible = false;
        self.cursor.mark_finished(self.last_seek_gen);
    }
}

/// Linear interpolation of a mono source position.
fn sample_linear(samples: &[f32], position: f64) -> f32 {
    if position < 0.0 {
        return 0.0;
    }
    let index = position.floor() as usize;
    let fraction = position - index as f64;
    let Some(&a) = samples.get(index) else {
        return 0.0;
    };
    if fraction == 0.0 {
        return a;
    }
    let b = samples.get(index + 1).copied().unwrap_or(a);
    a + (b - a) * fraction as f32
}

/// First half of a periodic Hann window of length `2 * hop`.
fn hann_step(j: usize, hop: usize) -> f32 {
    if hop == 0 {
        return 0.0;
    }
    let phase = std::f64::consts::PI * j as f64 / hop as f64;
    (0.5 - 0.5 * phase.cos()) as f32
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

    struct Harness {
        cursor: Arc<Cursor>,
        engine: PlaybackEngine,
    }

    impl Harness {
        fn fill(&mut self, out: &mut [f32], channels: usize) {
            self.engine.fill(out, channels);
        }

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

        fn speed(&self) -> f32 {
            self.cursor.speed()
        }
    }

    fn cursor_of(samples: &[f32], rate: u32) -> Harness {
        let cursor = Arc::new(Cursor::new(samples.into(), rate));
        let engine = PlaybackEngine::new(Arc::clone(&cursor));
        Harness { cursor, engine }
    }

    fn assert_secs(actual: Duration, expected: f64) {
        assert!(
            (actual.as_secs_f64() - expected).abs() < 1e-6,
            "{actual:?} is not {expected} s"
        );
    }

    #[test]
    fn cursor_fills_all_channels_and_finishes() {
        let mut cursor = cursor_of(&[0.5, 0.25], 1);
        let mut out = [9.0; 6];
        cursor.fill(&mut out, 2);
        assert_eq!(out, [0.5, 0.5, 0.25, 0.25, 0.0, 0.0]);
        let status = cursor.status();
        assert!(status.finished);
        assert!(!status.playing);
    }

    #[test]
    fn cursor_silent_while_paused() {
        let mut cursor = cursor_of(&[0.5; 4], 1);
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
        let mut cursor = cursor_of(&samples, 10);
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
        let mut cursor = cursor_of(&samples, 10);
        cursor.set_speed(2.0);
        let mut out = [0.0; 4];
        cursor.fill(&mut out, 1);
        assert!(out.iter().all(|v| v.is_finite()));
        assert_secs(cursor.status().position, 0.8);

        cursor.seek(Duration::ZERO);
        cursor.set_speed(0.5);
        cursor.fill(&mut out, 1);
        assert!(out.iter().all(|v| v.is_finite()));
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
        let mut cursor = cursor_of(&[0.0, 1.0, 2.0], 3);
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

    fn sine(freq: f64, rate: u32, seconds: f64, amp: f32) -> Vec<f32> {
        let len = (f64::from(rate) * seconds).round() as usize;
        (0..len)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                amp * (std::f64::consts::TAU * freq * t).sin() as f32
            })
            .collect()
    }

    fn chirp(rate: u32, len: usize) -> Vec<f32> {
        let f0 = 180.0_f64;
        let f1 = 1_400.0_f64;
        let seconds = len as f64 / f64::from(rate);
        (0..len)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let phase = std::f64::consts::TAU * (f0 * t + 0.5 * (f1 - f0) * t * t / seconds);
                (0.6 * phase.sin()) as f32
            })
            .collect()
    }

    fn render_frames(engine: &mut PlaybackEngine, frames: usize, block: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut buf = vec![0.0_f32; block.max(1)];
        while out.len() < frames {
            let want = (frames - out.len()).min(buf.len());
            engine.fill_mono(&mut buf[..want]);
            out.extend_from_slice(&buf[..want]);
        }
        out
    }

    fn engine_of(samples: &[f32], rate: u32, speed: f32) -> (Arc<Cursor>, PlaybackEngine) {
        let cursor = Arc::new(Cursor::new(samples.to_vec().into(), rate));
        cursor.set_speed(speed);
        let engine = PlaybackEngine::new(Arc::clone(&cursor));
        (cursor, engine)
    }

    /// Renders until `finished`, or `max_frames` samples at most.
    fn render_until_done(
        cursor: &Cursor,
        engine: &mut PlaybackEngine,
        block: usize,
        max_frames: usize,
    ) -> Vec<f32> {
        let mut out = Vec::new();
        let mut buf = vec![0.0_f32; block.max(1)];
        while out.len() < max_frames && !cursor.status().finished {
            let want = (max_frames - out.len()).min(buf.len());
            engine.fill_mono(&mut buf[..want]);
            out.extend_from_slice(&buf[..want]);
        }
        out
    }

    fn frequency(crossings_samples: &[f32], rate: u32) -> f64 {
        let mut crossings = 0usize;
        let mut prev = crossings_samples[0];
        for &sample in &crossings_samples[1..] {
            if (prev < 0.0 && sample >= 0.0) || (prev > 0.0 && sample <= 0.0) {
                crossings += 1;
            }
            prev = sample;
        }
        let seconds = crossings_samples.len() as f64 / f64::from(rate);
        crossings as f64 / 2.0 / seconds
    }

    #[test]
    fn wsola_keeps_pitch_at_every_speed_and_expected_length() {
        let rate = SAMPLE_RATE;
        let samples = sine(220.0, rate, 1.0, 0.5);
        let peak = samples.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
        let hop = Stretcher::new(rate).hop();
        for &speed in &[0.5_f32, 1.5, 2.0] {
            let (cursor, mut engine) = engine_of(&samples, rate, speed);
            let out = render_until_done(&cursor, &mut engine, 1, 200_000);
            let expected = samples.len() as f64 / f64::from(speed);
            assert!(
                (out.len() as f64 - expected).abs() <= hop as f64,
                "speed {speed}: len {} not within {hop} of {expected}",
                out.len()
            );
            assert!(out.iter().all(|v| v.is_finite()), "speed {speed}");
            let out_peak = out.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
            assert!(
                out_peak <= peak + 1e-4,
                "speed {speed}: peak {out_peak} above input {peak}"
            );
            // Skip the first/last 10%: steady gain must be close to 1, and the pitch must
            // stay 220 Hz.
            let skip = out.len() / 10;
            let middle = &out[skip..out.len() - skip];
            let rms = (middle.iter().map(|v| v * v).sum::<f32>() / middle.len() as f32).sqrt();
            let expected_rms = 0.5 / std::f32::consts::SQRT_2;
            let ratio = rms / expected_rms;
            assert!(
                (0.92..=1.03).contains(&ratio),
                "speed {speed}: steady gain ratio {ratio:.3}"
            );
            let freq = frequency(middle, rate);
            let error = (freq - 220.0).abs() / 220.0;
            assert!(
                error < 0.02,
                "speed {speed}: frequency {freq:.2} Hz is {:.2}% off 220 Hz",
                error * 100.0
            );
            assert!(cursor.status().finished);
        }
    }

    #[test]
    fn wsola_speed_one_is_bit_exact() {
        let samples: Vec<f32> = (0..5_000)
            .map(|i| {
                let x = i as f32;
                (x * 0.017).sin() * 0.7 + (x * 0.113).cos() * 0.2
            })
            .collect();
        let (cursor, mut engine) = engine_of(&samples, SAMPLE_RATE, 1.0);
        let mut out = Vec::with_capacity(samples.len());
        let mut block = [0.0_f32; 173];
        while out.len() < samples.len() {
            let want = (samples.len() - out.len()).min(block.len());
            engine.fill_mono(&mut block[..want]);
            out.extend_from_slice(&block[..want]);
        }
        assert_eq!(out, samples);
        let status = cursor.status();
        assert!(status.finished);
        assert!(!status.playing);
        let mut tail = [1.0_f32; 32];
        engine.fill_mono(&mut tail);
        assert!(tail.iter().all(|v| *v == 0.0));
        assert!(cursor.status().finished);
    }

    #[test]
    fn wsola_transitions_are_smooth_bounded_and_finite() {
        let rate = SAMPLE_RATE;
        let samples = sine(220.0, rate, 2.0, 0.5);
        let peak = samples.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
        let (cursor, mut engine) = engine_of(&samples, rate, 0.5);
        let mut out = Vec::new();
        let mut block = vec![0.0_f32; 512];
        for &speed in &[0.5_f32, 2.0, 1.5, 1.0, 2.0] {
            cursor.set_speed(speed);
            for _ in 0..20 {
                engine.fill_mono(&mut block);
                out.extend_from_slice(&block);
            }
        }
        // A seek during playback must also crossfade instead of clicking.
        cursor.set_speed(1.5);
        for _ in 0..10 {
            engine.fill_mono(&mut block);
            out.extend_from_slice(&block);
        }
        let before_seek = out.len();
        cursor.seek(Duration::from_millis(1_300));
        for _ in 0..10 {
            engine.fill_mono(&mut block);
            out.extend_from_slice(&block);
        }
        assert!(before_seek > 0);
        assert!(out.iter().all(|v| v.is_finite()));
        let out_peak = out.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
        assert!(out_peak <= peak + 1e-4, "peak {out_peak} > {peak}");
        let max_step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_step < 0.1, "sample discontinuity {max_step}");
    }

    #[test]
    fn wsola_seek_during_playback_moves_and_finishes() {
        let rate = SAMPLE_RATE;
        let samples = sine(330.0, rate, 1.0, 0.4);
        let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
        let mut block = vec![0.0_f32; 480];
        for _ in 0..5 {
            engine.fill_mono(&mut block);
        }
        cursor.seek(Duration::from_millis(600));
        assert_secs(cursor.status().position, 0.6);
        let target = 0.6 * f64::from(rate);
        for _ in 0..5 {
            engine.fill_mono(&mut block);
        }
        let pos = cursor.status().position.as_secs_f64() * f64::from(rate);
        assert!(
            pos >= target && pos < samples.len() as f64,
            "position {pos} after seek to {target}"
        );
        let out = render_until_done(&cursor, &mut engine, 480, 200_000);
        assert!(cursor.status().finished);
        assert!(out.iter().all(|v| v.is_finite()));
        // Seeking after finishing clears `finished` and plays again.
        cursor.seek(Duration::ZERO);
        assert!(!cursor.status().finished);
        let mut first = [0.0_f32; 4];
        engine.fill_mono(&mut first);
        assert!(first.iter().any(|v| v.abs() > 0.0));
    }

    #[test]
    fn wsola_handles_short_and_empty_clips() {
        let rate = SAMPLE_RATE;
        // Empty clip: silence, finished immediately.
        let (cursor, mut engine) = engine_of(&[], rate, 1.5);
        let mut out = [1.0_f32; 32];
        engine.fill_mono(&mut out);
        assert!(out.iter().all(|v| *v == 0.0));
        assert!(cursor.status().finished);
        assert_eq!(cursor.status().duration, Duration::ZERO);

        // Shorter than one 30 ms window: finite, bounded, finishes and has a sane length.
        let samples = sine(220.0, rate, 0.004, 0.5);
        for &speed in &[0.5_f32, 1.5, 2.0] {
            let (cursor, mut engine) = engine_of(&samples, rate, speed);
            let out = render_until_done(&cursor, &mut engine, 1, 2_000);
            assert!(out.iter().all(|v| v.is_finite()));
            let out_peak = out.iter().fold(0.0_f32, |m, &v| m.max(v.abs()));
            assert!(out_peak <= 0.5001);
            let expected = samples.len() as f64 / f64::from(speed);
            assert!(
                (out.len() as f64 - expected).abs() <= 1.0,
                "speed {speed}: short len {} vs {expected}",
                out.len()
            );
            assert!(cursor.status().finished);
        }
    }

    #[test]
    fn wsola_output_is_independent_of_callback_block_size() {
        let rate = SAMPLE_RATE;
        let samples = sine(220.0, rate, 1.5, 0.4);
        let frames = 40_000usize;
        let mut rendered: Vec<Vec<f32>> = Vec::new();
        for &block in &[1usize, 17, 256, 1024] {
            let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
            let mut out = Vec::with_capacity(frames);
            let mut buf = vec![0.0_f32; block];
            while out.len() < frames {
                let want = (frames - out.len()).min(block);
                engine.fill_mono(&mut buf[..want]);
                out.extend_from_slice(&buf[..want]);
            }
            assert!(!cursor.status().finished);
            rendered.push(out);
        }
        for other in &rendered[1..] {
            assert_eq!(&rendered[0], other);
        }
    }

    #[test]
    fn wsola_tail_covers_end_without_click() {
        let rate = SAMPLE_RATE;
        let hop = Stretcher::new(rate).hop();
        for len in [48_000usize, 48_317, 45_123, 48_991] {
            let samples = chirp(rate, len);
            let source_end = *samples.last().unwrap();
            assert!(source_end.abs() > 0.1, "chirp must end nonzero");
            for &speed in &[0.5_f32, 1.5, 2.0] {
                let (cursor, mut engine) = engine_of(&samples, rate, speed);
                let out = render_until_done(&cursor, &mut engine, 1, 300_000);
                let expected = len as f64 / f64::from(speed);
                assert!(
                    (out.len() as f64 - expected).abs() <= hop as f64,
                    "len {len} speed {speed}: output {} vs {expected}",
                    out.len()
                );
                let last = *out.last().unwrap();
                assert!(
                    (last - source_end).abs() < 0.02,
                    "len {len} speed {speed}: last sample {last} != source end {source_end}"
                );
                // After the last sample comes silence: that step must not exceed the step
                // the source itself has at its end.
                assert!(
                    last.abs() <= source_end.abs() + 0.02,
                    "len {len} speed {speed}: end click {last} vs {source_end}"
                );
                let tail_step = out
                    .windows(2)
                    .rev()
                    .take(hop / 2)
                    .map(|w| (w[1] - w[0]).abs())
                    .fold(0.0_f32, f32::max);
                assert!(
                    tail_step < 0.25,
                    "len {len} speed {speed}: tail discontinuity {tail_step}"
                );
                assert!(out.iter().all(|v| v.is_finite()));
                assert!(cursor.status().finished);
            }
        }
    }

    #[test]
    fn wsola_short_band_clips_keep_beginning_and_end() {
        let rate = SAMPLE_RATE;
        for &(len, speed) in &[(1_920usize, 4.0_f32), (1_440, 2.0), (2_000, 3.0)] {
            let mut samples: Vec<f32> = (0..len)
                .map(|i| {
                    if i < 200 {
                        0.6
                    } else if i >= len - 200 {
                        0.4
                    } else {
                        0.0
                    }
                })
                .collect();
            // Make the middle distinct too, so a shifted start is obvious.
            for (i, sample) in samples.iter_mut().enumerate().skip(200).take(len - 400) {
                *sample = ((i as f32) * 0.05).sin() * 0.3;
            }
            let (cursor, mut engine) = engine_of(&samples, rate, speed);
            let out = render_until_done(&cursor, &mut engine, 1, 5_000);
            let expected = len as f64 / f64::from(speed);
            assert!(
                (out.len() as f64 - expected).abs() <= 1.0,
                "len {len} speed {speed}: output {} vs {expected}",
                out.len()
            );
            assert!(
                out.iter().take(10).all(|v| (*v - 0.6).abs() < 0.05),
                "len {len} speed {speed}: beginning skipped, first {:?}",
                &out[..out.len().min(10)]
            );
            assert!(
                out.iter().rev().take(10).all(|v| (*v - 0.4).abs() < 0.05),
                "len {len} speed {speed}: tail skipped, last {:?}",
                &out[out.len().saturating_sub(10)..]
            );
            assert!(out.iter().all(|v| v.is_finite()));
            assert!(cursor.status().finished);
        }
    }

    #[test]
    fn wsola_speed_change_updates_tempo_and_position() {
        let rate = SAMPLE_RATE;
        let samples = chirp(rate, 96_000);
        let hop = Stretcher::new(rate).hop();
        let (cursor, mut engine) = engine_of(&samples, rate, 1.0);
        let first = 4_800usize;
        let mut start = vec![0.0_f32; first];
        engine.fill_mono(&mut start);
        assert_eq!(cursor.status().position, Duration::from_millis(100));
        assert_eq!(start, samples[..first]);
        cursor.set_speed(2.0);
        let rest = render_until_done(&cursor, &mut engine, 1, 100_000);
        let expected = first as f64 + (samples.len() - first) as f64 / 2.0;
        assert!(
            ((first + rest.len()) as f64 - expected).abs() <= (hop * 2) as f64,
            "total {} vs {expected}",
            first + rest.len()
        );
        let status = cursor.status();
        assert!(status.finished);
        assert_eq!(status.position, status.duration);
    }

    #[test]
    fn wsola_seek_content_comes_from_target() {
        let rate = SAMPLE_RATE;
        // Distinct constants before and after the target.
        let samples: Vec<f32> = (0..48_000)
            .map(|i| if i < 24_000 { 0.5 } else { -0.5 })
            .collect();
        let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
        let _ = render_frames(&mut engine, 2_000, 257);
        cursor.seek(Duration::from_millis(600));
        let after = render_frames(&mut engine, 5_000, 257);
        // Past the seek crossfade, everything must be the target's -0.5 marker.
        let settled = &after[2 * 720..];
        assert!(
            settled.iter().all(|v| (*v + 0.5).abs() < 0.02),
            "seek output did not settle on target: first few {:?}",
            &settled[..settled.len().min(8)]
        );
        assert!(cursor.status().position >= Duration::from_millis(600));
    }

    #[test]
    fn wsola_seek_while_paused_starts_at_target() {
        let rate = SAMPLE_RATE;
        let samples = chirp(rate, 48_000);
        let target = 24_000usize;
        let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
        let _ = render_frames(&mut engine, 1_000, 128);
        cursor.pause();
        cursor.seek(Duration::from_secs_f64(target as f64 / f64::from(rate)));
        let mut zeros = [1.0_f32; 256];
        engine.fill_mono(&mut zeros);
        assert!(zeros.iter().all(|v| *v == 0.0));
        cursor.resume();
        let mut after = [0.0_f32; 64];
        engine.fill_mono(&mut after);
        for (i, got) in after.iter().enumerate() {
            assert!(
                (*got - samples[target + i]).abs() < 1e-6,
                "sample {i}: {got} != {}",
                samples[target + i]
            );
        }
    }

    #[test]
    fn wsola_pause_resume_after_seek_starts_at_target() {
        let rate = SAMPLE_RATE;
        let samples = chirp(rate, 48_000);
        let target = 24_000usize;
        let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
        // Leave a partially consumed hop pending, then seek while playing.
        let first = render_frames(&mut engine, 100, 100);
        assert!(first.iter().all(|v| v.is_finite()));
        cursor.seek(Duration::from_secs_f64(target as f64 / f64::from(rate)));
        // Process the seek and consume only part of the old hop, then pause before the
        // new (target) hop starts.
        let _ = render_frames(&mut engine, 50, 50);
        cursor.pause();
        let mut zeros = [1.0_f32; 200];
        engine.fill_mono(&mut zeros);
        assert!(zeros.iter().all(|v| *v == 0.0));
        cursor.resume();
        let mut after = [0.0_f32; 100];
        engine.fill_mono(&mut after);
        for (i, got) in after.iter().enumerate() {
            assert!(
                (*got - samples[target + i]).abs() < 1e-6,
                "after resume sample {i}: {got} != {}",
                samples[target + i]
            );
        }
    }

    #[test]
    fn wsola_block_size_independence_with_seek_and_speed_change() {
        let rate = SAMPLE_RATE;
        let samples = chirp(rate, 96_000);
        let mut rendered: Vec<Vec<f32>> = Vec::new();
        for &block in &[1usize, 17, 256, 1024] {
            let (cursor, mut engine) = engine_of(&samples, rate, 1.5);
            let mut out = Vec::new();
            out.extend(render_frames(&mut engine, 3_000, block));
            cursor.set_speed(2.0);
            out.extend(render_frames(&mut engine, 3_000, block));
            cursor.seek(Duration::from_millis(500));
            out.extend(render_frames(&mut engine, 3_000, block));
            cursor.set_speed(0.5);
            out.extend(render_frames(&mut engine, 3_000, block));
            rendered.push(out);
        }
        for other in &rendered[1..] {
            assert_eq!(&rendered[0], other);
        }
    }

    #[test]
    fn seek_state_snapshot_is_consistent() {
        use std::sync::Barrier;
        let cursor = Arc::new(Cursor::new(vec![0.0_f32].into(), 1));
        let barrier = Arc::new(Barrier::new(2));
        let done = Arc::new(AtomicBool::new(false));
        let writer_cursor = Arc::clone(&cursor);
        let writer_barrier = Arc::clone(&barrier);
        let writer_done = Arc::clone(&done);
        let writer = std::thread::spawn(move || {
            writer_barrier.wait();
            for i in 1..=200_000u64 {
                writer_cursor.seek(Duration::from_secs(i & 1));
            }
            writer_done.store(true, Ordering::Release);
        });
        barrier.wait();
        let mut bad = None;
        while !done.load(Ordering::Acquire) || bad.is_none() {
            let (seq, pos) = cursor.seek_state();
            if pos != (seq & 1) as f64 {
                bad = Some((seq, pos));
                break;
            }
            if done.load(Ordering::Acquire) {
                break;
            }
        }
        writer.join().unwrap();
        assert_eq!(bad, None, "inconsistent seek snapshot {bad:?}");
    }

    #[test]
    #[ignore]
    fn wsola_callback_cost_at_48k() {
        let rate = 48_000u32;
        let samples = sine(220.0, rate, 5.0, 0.5);
        for &speed in &[0.5_f32, 2.0] {
            let (cursor, mut engine) = engine_of(&samples, rate, speed);
            let mut out = vec![0.0_f32; 480];
            let mut produced = 0usize;
            let mut seconds = 0.0_f64;
            while !cursor.status().finished && produced < rate as usize * 20 {
                let start = std::time::Instant::now();
                engine.fill_mono(&mut out);
                seconds += start.elapsed().as_secs_f64();
                produced += out.len();
            }
            let audio_seconds = produced as f64 / f64::from(rate);
            let pct = seconds / audio_seconds * 100.0;
            let profile = if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            };
            eprintln!(
                "speed {speed}x at 48 kHz: {pct:.3}% of real time ({profile}, {produced} frames)"
            );
        }
    }
}
