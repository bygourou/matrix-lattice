//! Recording to Ogg Opus: downmix to mono, resample to 48 kHz, encode 20 ms Opus frames.
//! Live state (duration, per-frame levels) is kept while recording, so the UI can poll it.

use std::time::Duration;

use super::ogg::OggOpusWriter;
use super::waveform::{bars_from_levels, rms};
use super::{AudioError, FRAME, MAX_SECONDS, SAMPLE_RATE, VoiceClip, WAVEFORM_LEN};

/// Opus bitrate of voice messages, in bits per second.
const BITRATE: i32 = 24_000;
/// Largest encoded packet kept, in bytes (Opus frames are far smaller at 24 kbit/s).
const MAX_PACKET: usize = 4_000;
/// Pre-skip used when libopus does not report its lookahead.
const DEFAULT_PRE_SKIP: u16 = 312;

/// Records mono or multichannel PCM as an Ogg Opus voice message.
///
/// Call `push` with interleaved samples as they arrive, then `finish`. Resampling is linear
/// and keeps its position across calls, so the chunk sizes do not matter, not even chunks
/// that split a frame. Recording stops at `MAX_SECONDS` (see `is_full`).
pub struct VoiceEncoder {
    encoder: opus::Encoder,
    writer: OggOpusWriter,
    channels: usize,
    input_rate: u64,
    /// Number of 48 kHz samples at which the recording stops.
    max_samples: u64,
    /// Interleaved samples of a frame split across two `push` calls.
    carry: Vec<f32>,
    /// Mono input samples not yet used up by the resampler, from input index `base` on.
    input: Vec<f32>,
    /// Input index of `input[0]`.
    base: u64,
    /// Number of 48 kHz samples produced so far.
    next_out: u64,
    /// 48 kHz samples waiting for a full frame.
    pcm: Vec<f32>,
    /// RMS of each encoded frame, for the live meter and the waveform.
    levels: Vec<f32>,
    /// First codec error seen; reported by `finish`.
    error: Option<AudioError>,
}

impl VoiceEncoder {
    /// Starts a recording of `channels` channels at `input_rate` Hz.
    pub fn new(input_rate: u32, channels: u16) -> Result<Self, AudioError> {
        Self::with_limit(input_rate, channels, MAX_SECONDS * u64::from(SAMPLE_RATE))
    }

    /// `new` with a length limit in 48 kHz samples.
    fn with_limit(input_rate: u32, channels: u16, max_samples: u64) -> Result<Self, AudioError> {
        if input_rate == 0 || channels == 0 {
            return Err(AudioError::Format(
                "input rate and channel count must not be zero".to_owned(),
            ));
        }
        let mut encoder =
            opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)
                .map_err(codec_error)?;
        encoder
            .set_bitrate(opus::Bitrate::Bits(BITRATE))
            .map_err(codec_error)?;
        let pre_skip = encoder
            .get_lookahead()
            .ok()
            .and_then(|lookahead| u16::try_from(lookahead).ok())
            .unwrap_or(DEFAULT_PRE_SKIP);
        let writer = OggOpusWriter::new(random_serial()?, input_rate, pre_skip)?;
        Ok(Self {
            encoder,
            writer,
            channels: usize::from(channels),
            input_rate: u64::from(input_rate),
            max_samples,
            carry: Vec::new(),
            input: Vec::new(),
            base: 0,
            next_out: 0,
            pcm: Vec::new(),
            levels: Vec::new(),
            error: None,
        })
    }

    /// Adds interleaved samples (`channels` per frame). A frame split between two calls is kept
    /// until the rest arrives. Once `is_full`, the samples are ignored.
    pub fn push(&mut self, interleaved: &[f32]) {
        if self.error.is_some() || self.is_full() {
            return;
        }
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(interleaved);
        let whole = data.len() - data.len() % self.channels;
        self.carry = data.split_off(whole);
        let channels = self.channels as f32;
        let mono: Vec<f32> = data
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().sum::<f32>() / channels)
            .collect();
        self.resample(&mono, false);
        self.encode_full_frames();
    }

    /// True once the recording has reached `MAX_SECONDS`: `push` ignores what comes after,
    /// and the recorder can stop. `finish` still works.
    pub fn is_full(&self) -> bool {
        self.next_out >= self.max_samples
    }

    /// Recorded length so far, for the recording timer.
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.next_out as f64 / f64::from(SAMPLE_RATE))
    }

    /// RMS of each frame recorded so far, for the live meter.
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// Ends the recording: pads the last frame with silence, writes the Ogg file and the
    /// waveform. `Empty` when no sample was recorded. A trailing partial frame of input (fewer
    /// samples than `channels`) is dropped.
    pub fn finish(mut self) -> Result<VoiceClip, AudioError> {
        if let Some(err) = self.error.take() {
            return Err(err);
        }
        if self.next_out == 0 {
            return Err(AudioError::Empty);
        }
        self.resample(&[], true);
        self.encode_full_frames();
        if !self.pcm.is_empty() {
            let partial = std::mem::take(&mut self.pcm);
            let real = partial.len() as u64;
            self.levels.push(rms(&partial));
            let mut frame = partial;
            frame.resize(FRAME, 0.0);
            self.encode_frame(&frame, real);
        }
        // One silent frame flushes the encoder delay: the decoder needs it to output the tail,
        // and the granule position trims it off again (it counts no sample).
        self.encode_frame(&[0.0; FRAME], 0);
        if let Some(err) = self.error.take() {
            return Err(err);
        }
        let duration = self.duration();
        let waveform = bars_from_levels(&self.levels, WAVEFORM_LEN);
        let ogg = self.writer.finish()?;
        Ok(VoiceClip {
            ogg,
            duration,
            waveform,
        })
    }

    /// Linear resampling from the input rate to 48 kHz. Output sample `k` sits at input
    /// position `k * input_rate / 48000`; input that is no longer needed is dropped.
    /// Interpolation needs the next input sample, so the last one waits for more input, unless
    /// `hold_last` is set (end of recording): then it is held constant.
    fn resample(&mut self, mono: &[f32], hold_last: bool) {
        self.input.extend_from_slice(mono);
        let rate = u64::from(SAMPLE_RATE);
        loop {
            if self.next_out >= self.max_samples {
                break;
            }
            let position = self.next_out * self.input_rate;
            let index = (position / rate - self.base) as usize;
            let Some(&a) = self.input.get(index) else {
                break;
            };
            let b = match self.input.get(index + 1) {
                Some(&b) => b,
                None if hold_last => a,
                None => break,
            };
            let fraction = (position % rate) as f32 / SAMPLE_RATE as f32;
            self.pcm.push(a + (b - a) * fraction);
            self.next_out += 1;
        }
        // Drop the input that no output sample needs any more. When the next output sample
        // is past the input received so far (high input rates), only the received input goes;
        // the samples still to come are skipped by the index arithmetic above.
        let keep = self.next_out * self.input_rate / rate;
        let consumed = usize::try_from(keep - self.base)
            .unwrap_or(usize::MAX)
            .min(self.input.len());
        self.input.drain(..consumed);
        self.base += consumed as u64;
    }

    /// Encodes every full frame waiting in `pcm`.
    fn encode_full_frames(&mut self) {
        while self.pcm.len() >= FRAME {
            let frame: Vec<f32> = self.pcm.drain(..FRAME).collect();
            self.levels.push(rms(&frame));
            self.encode_frame(&frame, FRAME as u64);
        }
    }

    fn encode_frame(&mut self, frame: &[f32], samples: u64) {
        let result = self
            .encoder
            .encode_vec_float(frame, MAX_PACKET)
            .map_err(codec_error)
            .and_then(|packet| self.writer.push(&packet, samples));
        if self.error.is_none() {
            self.error = result.err();
        }
    }
}

fn codec_error(err: opus::Error) -> AudioError {
    AudioError::Codec(err.to_string())
}

/// Random Ogg stream serial, so that concatenated streams stay distinguishable.
fn random_serial() -> Result<u32, AudioError> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes)
        .map_err(|err| AudioError::Codec(format!("random source: {err}")))?;
    Ok(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::decode;

    #[test]
    fn encoder_roundtrip_one_second_sine() -> Result<(), AudioError> {
        let rate = 44_100u32;
        let mut encoder = VoiceEncoder::new(rate, 2)?;
        let mut interleaved = Vec::with_capacity(rate as usize * 2);
        for i in 0..rate {
            let sample = 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin();
            interleaved.push(sample);
            interleaved.push(sample);
        }
        for chunk in interleaved.chunks(2 * 1000) {
            encoder.push(chunk);
        }
        // 47 998 samples at 48 kHz: 49 full frames, the rest waits for `finish`.
        assert_eq!(encoder.levels().len(), 49);
        let clip = encoder.finish()?;

        assert!(
            (clip.duration.as_secs_f64() - 1.0).abs() < 0.04,
            "duration {:?}",
            clip.duration
        );
        assert_eq!(clip.waveform.len(), WAVEFORM_LEN);
        let max = clip.waveform.iter().copied().fold(0.0_f32, f32::max);
        assert!((max - 1.0).abs() < 1e-6);

        let pcm = decode(&clip.ogg)?;
        assert_eq!(pcm.sample_rate, SAMPLE_RATE);
        assert!(
            pcm.samples.len().abs_diff(48_000) <= 960,
            "decoded {}",
            pcm.samples.len()
        );
        assert!(rms(&pcm.samples) > 0.1);
        Ok(())
    }

    #[test]
    fn encoder_empty_is_error() -> Result<(), AudioError> {
        let encoder = VoiceEncoder::new(48_000, 1)?;
        assert!(matches!(encoder.finish(), Err(AudioError::Empty)));
        assert!(matches!(
            VoiceEncoder::new(0, 1),
            Err(AudioError::Format(_))
        ));
        Ok(())
    }

    #[test]
    fn encoder_handles_192khz() -> Result<(), AudioError> {
        // Input faster than 96 kHz: several input samples per output sample.
        let mut encoder = VoiceEncoder::new(192_000, 1)?;
        encoder.push(&[0.1, 0.2]);
        encoder.push(&vec![0.1; 1002]);
        let clip = encoder.finish()?;
        assert!(clip.duration > Duration::ZERO);
        Ok(())
    }

    #[test]
    fn encoder_keeps_odd_stereo_chunks() -> Result<(), AudioError> {
        // Stereo at 48 kHz, left and right different, so a shifted channel changes the downmix.
        let mut interleaved = Vec::new();
        for i in 0..48_000 {
            let sample = 0.5 * (i as f32 * 0.03).sin();
            interleaved.push(sample);
            interleaved.push(0.5 * sample);
        }

        let mut whole = VoiceEncoder::new(48_000, 2)?;
        whole.push(&interleaved);
        let whole_levels = whole.levels().to_vec();
        let whole = whole.finish()?;

        // Chunks of 1001 values: an odd count, so most pushes end in the middle of a frame.
        let mut odd = VoiceEncoder::new(48_000, 2)?;
        for chunk in interleaved.chunks(1001) {
            odd.push(chunk);
        }
        assert_eq!(odd.levels(), whole_levels.as_slice());
        let odd = odd.finish()?;

        assert_eq!(odd.duration, whole.duration);
        assert_eq!(odd.ogg.len(), whole.ogg.len());
        Ok(())
    }

    #[test]
    fn encoder_stops_at_max() -> Result<(), AudioError> {
        // A limit of 0.1 s (4800 samples at 48 kHz), so the test stays fast.
        let mut encoder = VoiceEncoder::with_limit(48_000, 1, 4_800)?;
        assert!(!encoder.is_full());
        encoder.push(&vec![0.3; 48_000]);
        assert!(encoder.is_full());
        assert_eq!(encoder.levels().len(), 5);
        // Audio pushed after the limit is ignored.
        encoder.push(&vec![0.3; 48_000]);
        assert_eq!(encoder.levels().len(), 5);

        let clip = encoder.finish()?;
        assert!(
            (clip.duration.as_secs_f64() - 0.1).abs() < 1e-6,
            "duration {:?}",
            clip.duration
        );
        Ok(())
    }
}
