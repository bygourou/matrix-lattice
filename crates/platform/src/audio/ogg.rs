//! Ogg container for Opus: a page writer (RFC 3533) with the RFC 7845 header packets, and a
//! page reader that pulls the Opus packets back out of a file. No Ogg crate is used.

use super::AudioError;

const CAPTURE: &[u8; 4] = b"OggS";
const HEADER_LEN: usize = 27;
const CRC_OFFSET: usize = 22;
const FLAG_BOS: u8 = 0x02;
const FLAG_EOS: u8 = 0x04;
/// Lacing values in one page header (the segment count is one byte).
const MAX_LACING_VALUES: usize = 255;
/// Packets per page: keeps pages short enough to seek and to stream.
const MAX_PACKETS_PER_PAGE: usize = 50;
/// Largest packet one page can carry: 254 values of 255 bytes plus one of 254 bytes.
const MAX_PACKET_LEN: usize = 65_024;
/// Most packets read from one file: 30 minutes of 2.5 ms packets.
const MAX_PACKETS: usize = 720_000;
/// Generator polynomial of the Ogg CRC (MSB first).
const CRC_POLY: u32 = 0x04C1_1DB7;

/// CRC-32 of an Ogg page: polynomial `0x04C11DB7`, initial value 0, MSB first, no final xor.
/// The check value of `b"123456789"` is `0x89A1897F`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ CRC_POLY
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Writes one logical Opus stream (mono) as an Ogg file, in memory.
///
/// The OpusHead and OpusTags pages are written by `new`. Audio packets are buffered and
/// flushed as a page when the next packet would not fit (255 lacing values) or when the page
/// holds 50 packets. The last page gets the end-of-stream flag in `finish`.
pub struct OggOpusWriter {
    serial: u32,
    sequence: u32,
    pre_skip: u16,
    /// Total samples (48 kHz) of the audio packets pushed so far.
    samples: u64,
    /// Number of audio packets pushed so far.
    audio_packets: u64,
    out: Vec<u8>,
    /// Lacing values of the buffered packets.
    lacing: Vec<u8>,
    /// Bytes of the buffered packets.
    body: Vec<u8>,
    /// Number of buffered packets.
    packets: usize,
}

impl OggOpusWriter {
    /// Starts a stream: writes the OpusHead page (BOS) and the OpusTags page.
    /// `input_rate` is the rate of the original audio, kept for information only.
    pub fn new(serial: u32, input_rate: u32, pre_skip: u16) -> Result<Self, AudioError> {
        let mut writer = Self {
            serial,
            sequence: 0,
            pre_skip,
            samples: 0,
            audio_packets: 0,
            out: Vec::new(),
            lacing: Vec::new(),
            body: Vec::new(),
            packets: 0,
        };
        let head = head_packet(input_rate, pre_skip);
        let mut lacing = Vec::new();
        lace(&mut lacing, head.len());
        writer.write_page(FLAG_BOS, 0, &lacing, &head)?;
        let tags = tags_packet();
        lacing.clear();
        lace(&mut lacing, tags.len());
        writer.write_page(0, 0, &lacing, &tags)?;
        Ok(writer)
    }

    /// Adds one Opus packet that decodes to `samples` samples at 48 kHz.
    /// A packet longer than 65 024 bytes does not fit in a page: it is refused, not dropped.
    pub fn push(&mut self, packet: &[u8], samples: u64) -> Result<(), AudioError> {
        if packet.len() > MAX_PACKET_LEN {
            return Err(AudioError::Codec(format!(
                "Opus packet of {} bytes does not fit in an Ogg page",
                packet.len()
            )));
        }
        let values = packet.len() / 255 + 1;
        if self.packets == MAX_PACKETS_PER_PAGE || self.lacing.len() + values > MAX_LACING_VALUES {
            self.flush(0)?;
        }
        lace(&mut self.lacing, packet.len());
        self.body.extend_from_slice(packet);
        self.packets += 1;
        self.samples += samples;
        self.audio_packets += 1;
        Ok(())
    }

    /// Writes the buffered packets as the last page (end-of-stream) and returns the file.
    /// With no audio packet, the file ends with an empty end-of-stream page.
    pub fn finish(mut self) -> Result<Vec<u8>, AudioError> {
        self.flush(FLAG_EOS)?;
        Ok(self.out)
    }

    /// Writes the buffered packets as one page. The granule position is `pre_skip` plus the
    /// samples of every packet written so far, which all end on this page.
    fn flush(&mut self, flags: u8) -> Result<(), AudioError> {
        let lacing = std::mem::take(&mut self.lacing);
        let body = std::mem::take(&mut self.body);
        let granule = if self.audio_packets == 0 {
            0
        } else {
            i64::try_from(u64::from(self.pre_skip) + self.samples).unwrap_or(i64::MAX)
        };
        self.write_page(flags, granule, &lacing, &body)?;
        self.packets = 0;
        Ok(())
    }

    fn write_page(
        &mut self,
        flags: u8,
        granule: i64,
        lacing: &[u8],
        body: &[u8],
    ) -> Result<(), AudioError> {
        let count = u8::try_from(lacing.len())
            .map_err(|_| AudioError::Codec("too many lacing values for one page".to_owned()))?;
        let mut page = Vec::with_capacity(HEADER_LEN + lacing.len() + body.len());
        page.extend_from_slice(CAPTURE);
        page.push(0); // stream structure version
        page.push(flags);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&self.serial.to_le_bytes());
        page.extend_from_slice(&self.sequence.to_le_bytes());
        page.extend_from_slice(&[0; 4]); // CRC, filled in below
        page.push(count);
        page.extend_from_slice(lacing);
        page.extend_from_slice(body);
        let crc = crc32(&page);
        page[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        self.out.extend_from_slice(&page);
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }
}

/// Appends the lacing values of a packet of `len` bytes: `len / 255` values of 255, then one
/// value `len % 255`. A length that is a multiple of 255 therefore ends with a 0.
fn lace(lacing: &mut Vec<u8>, len: usize) {
    for _ in 0..len / 255 {
        lacing.push(255);
    }
    lacing.push((len % 255) as u8);
}

/// The OpusHead packet (RFC 7845 section 5.1), mono, channel mapping family 0.
fn head_packet(input_rate: u32, pre_skip: u16) -> Vec<u8> {
    let mut packet = Vec::with_capacity(19);
    packet.extend_from_slice(b"OpusHead");
    packet.push(1); // version
    packet.push(1); // channel count
    packet.extend_from_slice(&pre_skip.to_le_bytes());
    packet.extend_from_slice(&input_rate.to_le_bytes());
    packet.extend_from_slice(&0i16.to_le_bytes()); // output gain
    packet.push(0); // channel mapping family
    packet
}

/// The OpusTags packet (RFC 7845 section 5.2): the vendor string, no user comments.
fn tags_packet() -> Vec<u8> {
    let vendor = brand::APP_NAME.as_bytes();
    let mut packet = Vec::new();
    packet.extend_from_slice(b"OpusTags");
    packet.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    packet.extend_from_slice(vendor);
    packet.extend_from_slice(&0u32.to_le_bytes());
    packet
}

/// Packets of the first logical stream of an Ogg file.
pub(crate) struct OggStream {
    /// Packets in order, reassembled across pages.
    pub(crate) packets: Vec<Vec<u8>>,
    /// Granule position of the last page that has one.
    pub(crate) last_granule: Option<u64>,
}

/// Reads an Ogg file: checks every page (capture pattern, CRC), keeps the first logical stream.
/// Any malformed page is a `Format` error, and so is a zero-length packet (libopus would decode
/// it as 120 ms of packet loss) or a stream with more than `MAX_PACKETS` packets.
pub(crate) fn read_stream(bytes: &[u8]) -> Result<OggStream, AudioError> {
    let mut serial = None;
    let mut stream = OggStream {
        packets: Vec::new(),
        last_granule: None,
    };
    let mut partial = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let page = page_at(bytes, pos)?;
        let owner = *serial.get_or_insert(page.serial);
        if page.serial == owner {
            let mut offset = 0usize;
            for &value in page.lacing {
                let end = offset + usize::from(value);
                partial.extend_from_slice(page.body.get(offset..end).ok_or_else(invalid)?);
                offset = end;
                if value < 255 {
                    if partial.is_empty() {
                        return Err(AudioError::Format("empty Ogg packet".to_owned()));
                    }
                    if stream.packets.len() == MAX_PACKETS {
                        return Err(AudioError::Format("too many Ogg packets".to_owned()));
                    }
                    stream.packets.push(std::mem::take(&mut partial));
                }
            }
            if let Ok(granule) = u64::try_from(page.granule) {
                stream.last_granule = Some(granule);
            }
        }
        pos = page.end;
    }
    if serial.is_none() {
        return Err(invalid());
    }
    Ok(stream)
}

/// The leading bytes of the first packet of an Ogg file, read from its first page only. This
/// is enough to tell the codec apart (OpusHead, \x01vorbis, \x7fFLAC) without reading the file.
pub(crate) fn first_packet_prefix(bytes: &[u8]) -> Result<Vec<u8>, AudioError> {
    let page = page_at(bytes, 0)?;
    let mut prefix = Vec::new();
    let mut offset = 0usize;
    for &value in page.lacing {
        let end = offset + usize::from(value);
        prefix.extend_from_slice(page.body.get(offset..end).ok_or_else(invalid)?);
        if value < 255 {
            break;
        }
        offset = end;
    }
    Ok(prefix)
}

/// One page of an Ogg file, after the capture pattern, version and CRC checks.
struct Page<'a> {
    serial: u32,
    granule: i64,
    lacing: &'a [u8],
    body: &'a [u8],
    /// Offset of the byte after the page.
    end: usize,
}

fn page_at(bytes: &[u8], pos: usize) -> Result<Page<'_>, AudioError> {
    let header = bytes.get(pos..pos + HEADER_LEN).ok_or_else(invalid)?;
    if !header.starts_with(CAPTURE) || header[4] != 0 {
        return Err(invalid());
    }
    let granule = i64::from_le_bytes(array(&header[6..14]).ok_or_else(invalid)?);
    let serial = u32::from_le_bytes(array(&header[14..18]).ok_or_else(invalid)?);
    let count = usize::from(header[26]);
    let body_start = pos + HEADER_LEN + count;
    let lacing = bytes
        .get(pos + HEADER_LEN..body_start)
        .ok_or_else(invalid)?;
    let body_len: usize = lacing.iter().map(|&value| usize::from(value)).sum();
    let end = body_start + body_len;
    let page = bytes.get(pos..end).ok_or_else(invalid)?;

    let mut checked = page.to_vec();
    checked[CRC_OFFSET..CRC_OFFSET + 4].fill(0);
    let stored = u32::from_le_bytes(array(&page[CRC_OFFSET..CRC_OFFSET + 4]).ok_or_else(invalid)?);
    if crc32(&checked) != stored {
        return Err(invalid());
    }
    let body = bytes.get(body_start..end).ok_or_else(invalid)?;
    Ok(Page {
        serial,
        granule,
        lacing,
        body,
        end,
    })
}

fn invalid() -> AudioError {
    AudioError::Format("invalid Ogg data".to_owned())
}

fn array<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    bytes.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One page as seen by the test parser.
    struct Page {
        flags: u8,
        granule: i64,
        sequence: u32,
        lacing: Vec<u8>,
        crc_ok: bool,
    }

    /// Splits an Ogg file into pages, independently of the reader under test.
    fn pages(bytes: &[u8]) -> Vec<Page> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < bytes.len() {
            assert_eq!(&bytes[pos..pos + 4], b"OggS");
            let count = usize::from(bytes[pos + 26]);
            let lacing = bytes[pos + 27..pos + 27 + count].to_vec();
            let body_len: usize = lacing.iter().map(|&v| usize::from(v)).sum();
            let end = pos + 27 + count + body_len;
            let mut page = bytes[pos..end].to_vec();
            let stored = u32::from_le_bytes([page[22], page[23], page[24], page[25]]);
            page[22..26].fill(0);
            out.push(Page {
                flags: bytes[pos + 5],
                granule: i64::from_le_bytes(bytes[pos + 6..pos + 14].try_into().unwrap_or([0; 8])),
                sequence: u32::from_le_bytes(
                    bytes[pos + 18..pos + 22].try_into().unwrap_or([0; 4]),
                ),
                lacing,
                crc_ok: crc32(&page) == stored,
            });
            pos = end;
        }
        out
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0x89A1_897F);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn ogg_lacing_multiple_of_255_ends_with_zero() -> Result<(), AudioError> {
        let mut writer = OggOpusWriter::new(7, 48_000, 312)?;
        writer.push(&[1u8; 255], 960)?;
        writer.push(&[2u8; 510], 960)?;
        let bytes = writer.finish()?;
        let pages = pages(&bytes);
        let audio = pages.get(2).ok_or_else(invalid)?;
        assert_eq!(audio.lacing, vec![255, 0, 255, 255, 0]);
        let stream = read_stream(&bytes)?;
        assert_eq!(stream.packets.len(), 4);
        assert_eq!(stream.packets.get(2).map(Vec::len), Some(255));
        assert_eq!(stream.packets.get(3).map(Vec::len), Some(510));
        Ok(())
    }

    #[test]
    fn ogg_pages_have_valid_crc_and_flags() -> Result<(), AudioError> {
        let mut writer = OggOpusWriter::new(42, 44_100, 312)?;
        for _ in 0..120 {
            writer.push(&[0xAB; 100], 960)?;
        }
        let bytes = writer.finish()?;
        let pages = pages(&bytes);
        // OpusHead, OpusTags, then 120 packets at 50 per page.
        assert_eq!(pages.len(), 2 + 3);
        assert_eq!(pages.first().map(|p| p.flags & FLAG_BOS), Some(FLAG_BOS));
        assert_eq!(pages.last().map(|p| p.flags & FLAG_EOS), Some(FLAG_EOS));
        assert!(pages.iter().all(|p| p.crc_ok));
        for (index, page) in pages.iter().enumerate() {
            assert_eq!(page.sequence as usize, index);
        }
        assert_eq!(pages.first().map(|p| p.granule), Some(0));
        assert_eq!(pages.last().map(|p| p.granule), Some(312 + 120 * 960));
        Ok(())
    }

    #[test]
    fn ogg_empty_stream_has_empty_eos_page() -> Result<(), AudioError> {
        let bytes = OggOpusWriter::new(1, 48_000, 312)?.finish()?;
        let pages = pages(&bytes);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages.last().map(|p| p.flags & FLAG_EOS), Some(FLAG_EOS));
        assert!(
            pages
                .last()
                .is_some_and(|p| p.lacing.is_empty() && p.granule == 0)
        );
        assert!(read_stream(&bytes)?.packets.len() == 2);
        Ok(())
    }

    #[test]
    fn ogg_rejects_bad_crc() -> Result<(), AudioError> {
        let mut writer = OggOpusWriter::new(9, 48_000, 312)?;
        writer.push(&[7u8; 100], 960)?;
        let mut bytes = writer.finish()?;
        assert!(read_stream(&bytes).is_ok());
        // Flip the last byte: it belongs to the audio packet of the last page, which the CRC covers.
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert!(matches!(read_stream(&bytes), Err(AudioError::Format(_))));
        Ok(())
    }

    #[test]
    fn read_stream_rejects_empty_packets() -> Result<(), AudioError> {
        let mut writer = OggOpusWriter::new(3, 48_000, 312)?;
        writer.push(&[1u8; 10], 960)?;
        writer.push(&[], 960)?;
        let bytes = writer.finish()?;
        assert!(matches!(read_stream(&bytes), Err(AudioError::Format(_))));
        Ok(())
    }

    #[test]
    fn push_refuses_packet_that_does_not_fit_a_page() -> Result<(), AudioError> {
        let mut writer = OggOpusWriter::new(4, 48_000, 312)?;
        assert!(writer.push(&vec![0u8; MAX_PACKET_LEN], 960).is_ok());
        assert!(matches!(
            writer.push(&vec![0u8; MAX_PACKET_LEN + 1], 960),
            Err(AudioError::Codec(_))
        ));
        Ok(())
    }
}
