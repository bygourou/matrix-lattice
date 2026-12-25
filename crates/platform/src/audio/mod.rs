//! Voice messages. The codec (no device I/O): a recording (PCM) becomes an Ogg Opus file with
//! its duration and waveform; any common audio file becomes mono PCM for playback. The device
//! side: `stream` holds the recorder and player traits, `cpal_io` their cpal implementation.
//!
//! Compiled only with the `audio` feature (libopus, symphonia, cpal).

use std::fmt;
use std::time::Duration;

pub mod cpal_io;
pub mod decode;
pub mod encode;
pub mod ogg;
pub mod stream;
pub mod stretch;
pub mod waveform;

pub use cpal_io::{CpalPlayer, CpalRecorder};
pub use decode::decode;
pub use encode::VoiceEncoder;
pub use ogg::{OggOpusWriter, crc32};
pub use stream::{
    MemoryPlayer, MemoryRecorder, Playback, PlaybackStatus, Player, Recorder, Recording,
    RecordingStatus,
};
pub use waveform::waveform;

/// Sample rate of the Opus stream, in Hz. Opus always decodes at 48 kHz.
pub const SAMPLE_RATE: u32 = 48_000;

/// Samples per channel in one Opus frame: 20 ms at 48 kHz.
pub const FRAME: usize = 960;

/// Number of bars in the waveform of a voice message.
pub const WAVEFORM_LEN: usize = 100;

/// Longest recording and longest decoded audio, in seconds. A recorder stops there (see
/// `VoiceEncoder::is_full`).
pub const MAX_SECONDS: u64 = 1800;

/// Errors of the audio codec.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// A codec library (libopus, symphonia internals, the random source) failed.
    #[error("audio codec error: {0}")]
    Codec(String),
    /// The input is not a valid or supported audio file, or it is over the limits.
    #[error("unsupported audio: {0}")]
    Format(String),
    /// No audio was recorded or decoded.
    #[error("no audio")]
    Empty,
    /// No microphone or speaker could be used: none is installed, or the stream would not
    /// start (busy, permission, unsupported format). Never names the device.
    #[error("audio device: {0}")]
    Device(String),
}

/// A finished voice recording, ready to upload.
pub struct VoiceClip {
    /// The Ogg Opus file.
    pub ogg: Vec<u8>,
    /// Length of the recorded audio (without the padding of the last frame).
    pub duration: Duration,
    /// `WAVEFORM_LEN` bars, each in `0..=1`, the loudest one at `1`.
    pub waveform: Vec<f32>,
}

impl fmt::Debug for VoiceClip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceClip")
            .field("ogg_len", &self.ogg.len())
            .field("duration", &self.duration)
            .field("waveform_len", &self.waveform.len())
            .finish()
    }
}

/// Decoded audio: mono samples in `-1.0..=1.0`.
pub struct Pcm {
    /// The samples, mono.
    pub samples: Vec<f32>,
    /// Sample rate of `samples`, in Hz.
    pub sample_rate: u32,
}

impl fmt::Debug for Pcm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pcm")
            .field("samples_len", &self.samples.len())
            .field("sample_rate", &self.sample_rate)
            .finish()
    }
}
