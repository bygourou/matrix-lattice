//! Playback side: any common audio file becomes mono PCM. Ogg Opus goes through libopus
//! (symphonia has no Opus decoder); every other format goes through symphonia.

use std::io::Cursor;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use super::ogg::{OggStream, first_packet_prefix, read_stream};
use super::{AudioError, MAX_SECONDS, Pcm, SAMPLE_RATE};

/// Largest input accepted, in bytes.
const MAX_INPUT: usize = 50 * 1024 * 1024;
/// Fastest sample rate accepted, in Hz. Above it the length cap would be a guess.
const MAX_RATE: u32 = 192_000;
/// Largest Opus frame per channel: 120 ms at 48 kHz.
const MAX_OPUS_FRAME: usize = 5_760;
/// Length of the OpusHead packet of mapping family 0.
const OPUS_HEAD_LEN: usize = 19;

/// Decodes an audio file to mono samples. Ogg Opus is decoded with libopus, and its output is
/// at 48 kHz. Other formats (WAV, FLAC, MP3, AAC, Ogg Vorbis, ...) are decoded with symphonia,
/// and keep their own sample rate. Input over 50 MiB or longer than 30 minutes is refused.
/// `Empty` when the file holds no audio.
///
/// Error policy: a file whose first Ogg packet is OpusHead is always decoded as Opus, and a
/// corrupt packet fails the whole decode. Any other file goes to symphonia, which skips
/// corrupt packets as players do.
pub fn decode(bytes: &[u8]) -> Result<Pcm, AudioError> {
    if bytes.len() > MAX_INPUT {
        return Err(AudioError::Format("file larger than 50 MiB".to_owned()));
    }
    // Only the first page is read to decide: no fallback once the file declares Opus.
    let is_opus = bytes.starts_with(b"OggS")
        && first_packet_prefix(bytes).is_ok_and(|prefix| prefix.starts_with(b"OpusHead"));
    if is_opus {
        return decode_opus(read_stream(bytes)?);
    }
    decode_symphonia(bytes)
}

/// Decodes the packets of an Ogg Opus stream (RFC 7845): skips the pre-skip samples at the
/// start, and drops the padding after the last granule position.
fn decode_opus(stream: OggStream) -> Result<Pcm, AudioError> {
    let OggStream {
        packets,
        last_granule,
    } = stream;
    let mut packets = packets.iter();
    let head = packets
        .next()
        .ok_or_else(|| AudioError::Format("missing OpusHead".to_owned()))?;
    let (channels, count, pre_skip) = parse_head(head)?;
    let tags = packets
        .next()
        .ok_or_else(|| AudioError::Format("missing OpusTags".to_owned()))?;
    if !tags.starts_with(b"OpusTags") {
        return Err(AudioError::Format("missing OpusTags".to_owned()));
    }

    let mut decoder = opus::Decoder::new(SAMPLE_RATE, channels).map_err(codec_error)?;
    let mut buffer = vec![0.0_f32; MAX_OPUS_FRAME * count];
    let mut mono = Vec::new();
    for packet in packets {
        let frames = decoder
            .decode_float(packet, &mut buffer, false)
            .map_err(codec_error)?;
        downmix_into(&buffer[..frames * count], count, &mut mono);
        check_length(mono.len(), SAMPLE_RATE)?;
    }

    let skip = usize::from(pre_skip).min(mono.len());
    mono.drain(..skip);
    if let Some(granule) = last_granule {
        let end = granule.saturating_sub(u64::from(pre_skip));
        mono.truncate(usize::try_from(end).unwrap_or(usize::MAX));
    }
    if mono.is_empty() {
        return Err(AudioError::Empty);
    }
    Ok(Pcm {
        samples: mono,
        sample_rate: SAMPLE_RATE,
    })
}

/// Reads the OpusHead packet (RFC 7845 section 5.1): channel count, pre-skip. Only mono and
/// stereo with channel mapping family 0 are supported.
fn parse_head(packet: &[u8]) -> Result<(opus::Channels, usize, u16), AudioError> {
    if packet.len() < OPUS_HEAD_LEN || !packet.starts_with(b"OpusHead") {
        return Err(AudioError::Format("missing OpusHead".to_owned()));
    }
    if packet[8] & 0xF0 != 0 {
        return Err(AudioError::Format("unsupported Opus version".to_owned()));
    }
    let (channels, count) = match packet[9] {
        1 => (opus::Channels::Mono, 1),
        2 => (opus::Channels::Stereo, 2),
        _ => return Err(AudioError::Format("unsupported channel count".to_owned())),
    };
    if packet[18] != 0 {
        return Err(AudioError::Format("unsupported channel mapping".to_owned()));
    }
    let pre_skip = u16::from_le_bytes([packet[10], packet[11]]);
    Ok((channels, count, pre_skip))
}

/// Decodes any other format with symphonia, keeping the first audio track.
fn decode_symphonia(bytes: &[u8]) -> Result<Pcm, AudioError> {
    let source = MediaSourceStream::new(
        Box::new(Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(format_error)?;
    let (track_id, params) = audio_track(format.as_ref())?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(format_error)?;

    let mut mono = Vec::new();
    // Sample rate of the first decoded buffer; a later change of rate is not handled.
    let mut rate = None;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(format_error(err)),
        };
        if packet.track_id != track_id {
            continue;
        }
        let (buffer_rate, count, interleaved) = match decoder.decode(&packet) {
            Ok(buffer) => {
                let mut interleaved = Vec::new();
                buffer.copy_to_vec_interleaved(&mut interleaved);
                let spec = buffer.spec();
                (spec.rate(), spec.channels().count(), interleaved)
            }
            // A corrupt packet is skipped, as players do.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(format_error(err)),
        };
        if count == 0 {
            continue;
        }
        if buffer_rate == 0 || buffer_rate > MAX_RATE {
            return Err(AudioError::Format(format!(
                "unsupported sample rate {buffer_rate} Hz"
            )));
        }
        let sample_rate = *rate.get_or_insert(buffer_rate);
        downmix_into(&interleaved, count, &mut mono);
        check_length(mono.len(), sample_rate)?;
    }

    let sample_rate = rate.ok_or(AudioError::Empty)?;
    if mono.is_empty() {
        return Err(AudioError::Empty);
    }
    Ok(Pcm {
        samples: mono,
        sample_rate,
    })
}

/// Id and codec parameters of the default audio track.
fn audio_track(format: &dyn FormatReader) -> Result<(u32, AudioCodecParameters), AudioError> {
    let no_track = || AudioError::Format("no audio track".to_owned());
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(no_track)?;
    match &track.codec_params {
        Some(CodecParameters::Audio(params)) => Ok((track.id, params.clone())),
        _ => Err(no_track()),
    }
}

/// Appends the mean of the channels of each frame of `interleaved` to `out`.
fn downmix_into(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    let scale = channels as f32;
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() / scale),
    );
}

fn check_length(samples: usize, rate: u32) -> Result<(), AudioError> {
    if samples as u64 > MAX_SECONDS * u64::from(rate) {
        return Err(AudioError::Format("longer than 30 minutes".to_owned()));
    }
    Ok(())
}

fn format_error(err: SymphoniaError) -> AudioError {
    AudioError::Format(err.to_string())
}

fn codec_error(err: opus::Error) -> AudioError {
    AudioError::Codec(err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::encode::VoiceEncoder;
    use crate::audio::ogg::OggOpusWriter;

    /// A 16-bit PCM WAV file.
    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let block = u32::from(channels) * 2;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * block).to_le_bytes());
        out.extend_from_slice(&(block as u16).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(matches!(decode(&[]), Err(AudioError::Format(_))));
        assert!(matches!(
            decode(b"this is not an audio file at all"),
            Err(AudioError::Format(_))
        ));
        assert!(matches!(
            decode(b"OggS not really an Ogg page"),
            Err(AudioError::Format(_))
        ));
    }

    #[test]
    fn decode_wav_via_symphonia() -> Result<(), AudioError> {
        // Stereo, both channels at 0.5: the mono downmix is 0.5 too.
        let mut samples = Vec::new();
        for _ in 0..1000 {
            samples.push(16_384_i16);
            samples.push(16_384_i16);
        }
        let pcm = decode(&wav(22_050, 2, &samples))?;
        assert_eq!(pcm.sample_rate, 22_050);
        assert_eq!(pcm.samples.len(), 1000);
        assert!(pcm.samples.iter().all(|s| (s - 0.5).abs() < 1e-3));
        Ok(())
    }

    #[test]
    fn decode_opus_matches_recording_length() -> Result<(), AudioError> {
        let mut encoder = VoiceEncoder::new(SAMPLE_RATE, 1)?;
        let tone: Vec<f32> = (0..24_000).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        encoder.push(&tone);
        let clip = encoder.finish()?;
        let pcm = decode(&clip.ogg)?;
        assert_eq!(pcm.sample_rate, SAMPLE_RATE);
        assert_eq!(pcm.samples.len(), 24_000);
        Ok(())
    }

    #[test]
    fn decode_refuses_rate_above_192_khz() {
        let header_only = wav(655_350, 1, &[0; 64]);
        assert!(matches!(decode(&header_only), Err(AudioError::Format(_))));
    }

    #[test]
    fn decode_corrupt_opus_reports_opus_error() -> Result<(), AudioError> {
        // A one-byte packet with code 3 has no frame count: libopus rejects it. The file starts
        // with OpusHead, so it must fail as Opus (Codec), not fall back to symphonia.
        let mut writer = OggOpusWriter::new(5, SAMPLE_RATE, 312)?;
        writer.push(&[0x03], 960)?;
        let bytes = writer.finish()?;
        assert!(matches!(decode(&bytes), Err(AudioError::Codec(_))));
        Ok(())
    }
}
