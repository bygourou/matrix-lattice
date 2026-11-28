//! The incoming call toast and its ringtone (W8, task 8.4c). A ring or a notification of a call
//! shows a sticky toast with Join and Decline; a direct message ring also plays [`ringtone_wav`].
//! The app keeps the toast and the playback, this module only builds them.

use std::f64::consts::TAU;
use std::sync::OnceLock;

use lattice_core::api::calls::CallIntent;
use lattice_core::api::{EventId, RoomId};

use crate::t;
use crate::widgets::toast::{Kind, Toast};

/// A call this device is told about: a ring (`ring`, a direct message of two) or a notification of
/// a room's call.
#[derive(Debug, Clone)]
pub struct IncomingCall {
    /// The room of the call.
    pub room: RoomId,
    /// The name of the room, as the toast shows it.
    pub room_name: String,
    /// The notification event that started the ring.
    pub notification: EventId,
    /// The media the call starts with.
    pub intent: CallIntent,
    /// Whether the notification rings, not just notifies the room.
    pub ring: bool,
}

/// The toast of `call`, with the actions `join` and `decline`. It stays until one of them is
/// pressed or its close button is.
pub fn toast<M: Clone>(id: u64, call: &IncomingCall, join: M, decline: M) -> Toast<M> {
    let room = call.room_name.as_str();
    let text = match (call.ring, &call.intent) {
        (true, CallIntent::Video) => t!("w8-call-incoming-video", room = room),
        (true, CallIntent::Audio) => t!("w8-call-incoming-voice", room = room),
        (false, CallIntent::Video) => t!("w8-call-started-video", room = room),
        (false, CallIntent::Audio) => t!("w8-call-started-voice", room = room),
    };
    Toast::new(id, Kind::Info, text)
        .action(t!("w8-call-join"), join)
        .action(t!("w8-call-decline"), decline)
        .duration(None)
}

/// The toast of a 1:1 call that rings in the room named `room_name`: Answer (with the media the caller
/// offers; the camera can be turned off in the call view) and Reject. A toast takes two actions at
/// most. It stays until one of them is pressed or its close button is.
pub fn legacy_toast<M: Clone>(
    id: u64,
    room_name: &str,
    video: bool,
    answer: M,
    reject: M,
) -> Toast<M> {
    let text = if video {
        t!("w16-voip-incoming-video", room = room_name)
    } else {
        t!("w16-voip-incoming-voice", room = room_name)
    };
    Toast::new(id, Kind::Info, text)
        .action(t!("w16-voip-answer"), answer)
        .action(t!("w16-voip-reject"), reject)
        .duration(None)
}

/// Sample rate of the ringtone (Hz), mono 16-bit.
const RATE: u32 = 8_000;
/// Length of the ringtone (s): the tone repeats until it is stopped.
const SECONDS: u32 = 90;
/// Length of one tone (s), then silence.
const TONE_SECONDS: u32 = 1;
/// Length of the silence after each tone (s).
const SILENCE_SECONDS: u32 = 2;
/// Frequencies of the two tones summed in the ringtone (Hz).
const FREQUENCIES: [f64; 2] = [440.0, 480.0];
/// Fade in and out of each tone (samples): 10 ms.
const FADE_SAMPLES: f64 = (RATE / 100) as f64;
/// Peak amplitude of the ringtone, as a fraction of the 16-bit maximum.
const PEAK: f64 = 0.2;

/// The ringtone as a WAV file (RIFF, PCM 16-bit mono at [`RATE`]), [`SECONDS`] long. It is built
/// once and cloned for each call.
pub fn ringtone_wav() -> Vec<u8> {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(build_wav).clone()
}

/// Builds the WAV file of [`ringtone_wav`].
fn build_wav() -> Vec<u8> {
    let samples = RATE * SECONDS;
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    out.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..samples {
        out.extend_from_slice(&sample(n).to_le_bytes());
    }
    out
}

/// The sample `n` of the ringtone: the tones of one cycle, then the silence of the cycle.
fn sample(n: u32) -> i16 {
    let cycle = (TONE_SECONDS + SILENCE_SECONDS) * RATE;
    let at = n % cycle;
    if at >= TONE_SECONDS * RATE {
        return 0;
    }
    let t = f64::from(at) / f64::from(RATE);
    let at = f64::from(at);
    let fade = (at / FADE_SAMPLES)
        .min((f64::from(TONE_SECONDS * RATE) - at) / FADE_SAMPLES)
        .min(1.0);
    let mix: f64 = FREQUENCIES
        .iter()
        .map(|frequency| (TAU * frequency * t).sin())
        .sum::<f64>()
        / FREQUENCIES.len() as f64;
    let value = mix * fade * PEAK * f64::from(i16::MAX);
    value.round() as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    fn le_u16(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    #[test]
    fn ringtone_wav_has_valid_header_and_length() {
        let wav = ringtone_wav();
        let data_len = 90 * 8000 * 2;
        assert_eq!(wav.len(), 44 + data_len);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(le_u32(&wav, 4), 36 + data_len as u32);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(le_u32(&wav, 16), 16, "PCM fmt chunk size");
        assert_eq!(le_u16(&wav, 20), 1, "PCM");
        assert_eq!(le_u16(&wav, 22), 1, "mono");
        assert_eq!(le_u32(&wav, 24), 8000, "sample rate");
        assert_eq!(le_u32(&wav, 28), 16000, "bytes per second");
        assert_eq!(le_u16(&wav, 32), 2, "bytes per frame");
        assert_eq!(le_u16(&wav, 34), 16, "bits per sample");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(le_u32(&wav, 40), data_len as u32);
    }

    #[test]
    fn ringtone_tones_then_silence_within_peak() {
        let wav = ringtone_wav();
        let samples: Vec<i16> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect();
        let peak = f64::from(i16::MAX) * PEAK;
        assert!(
            samples
                .iter()
                .all(|s| f64::from(s.unsigned_abs()) <= peak + 1.0)
        );
        // The first second is the tone, the next two are silent.
        assert!(samples[..8000].iter().any(|s| *s != 0));
        assert!(samples[8000..24000].iter().all(|s| *s == 0));
        // The tone fades in from silence.
        assert_eq!(samples[0], 0);
    }
}
