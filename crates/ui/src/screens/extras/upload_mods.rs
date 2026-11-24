//! The Anonymise uploads mod (W10 6.5): the files sent from the composer get a random name and,
//! for JPEG and PNG images, lose their metadata. The stripping drops whole JPEG segments or PNG
//! chunks and copies the others as they are: no pixel is decoded or encoded again. The one
//! exception is the Orientation of a JPEG, which is written back in a minimal Exif segment so that
//! the photo keeps its rotation. Pure byte work, no I/O.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest extension kept on a random name, in characters.
const EXTENSION_MAX: usize = 8;

/// The PNG signature.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The PNG chunks kept: the critical ones, the colour and display ones, and the animation ones
/// (APNG). Other ancillary chunks are dropped; unknown critical chunks are kept.
const PNG_KEPT: &[&[u8; 4]] = &[
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT",
    b"pHYs", b"bKGD", b"acTL", b"fcTL", b"fdAT", b"cICP", b"mDCv", b"cLLi",
];

/// The EXIF tag of the image orientation, and the orientations that rotate or mirror the photo.
const TAG_ORIENTATION: u16 = 0x0112;
const ORIENTATIONS: std::ops::RangeInclusive<u16> = 2..=8;

/// Bumped by every random name, so two names made in the same nanosecond still differ.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// The file to send for `name` (of MIME type `mime`) and its `bytes`: the name is random, and the
/// bytes lose their metadata when they are a JPEG or a PNG image. Any other file keeps its bytes.
pub fn anonymise(name: &str, mime: &str, bytes: Vec<u8>) -> (String, Vec<u8>) {
    let bytes = match kind(&bytes, mime) {
        Some(Kind::Jpeg) => strip_jpeg(bytes),
        Some(Kind::Png) => strip_png(bytes),
        None => bytes,
    };
    (random_name(name), bytes)
}

/// The image formats whose metadata is stripped.
enum Kind {
    Jpeg,
    Png,
}

/// The format of `bytes`, by its magic bytes first; the MIME type only decides when they match
/// neither format (the stripper then leaves the bytes as they are unless they are well formed).
fn kind(bytes: &[u8], mime: &str) -> Option<Kind> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        Some(Kind::Jpeg)
    } else if bytes.starts_with(&PNG_SIGNATURE) {
        Some(Kind::Png)
    } else if mime.eq_ignore_ascii_case("image/jpeg") {
        Some(Kind::Jpeg)
    } else if mime.eq_ignore_ascii_case("image/png") {
        Some(Kind::Png)
    } else {
        None
    }
}

/// `name` with a random stem, and its extension when it has a short alphanumeric one (lowercase).
fn random_name(name: &str) -> String {
    match extension_of(name) {
        Some(extension) => format!("{}.{extension}", random_stem()),
        None => random_stem(),
    }
}

/// The extension of `name`, lowercase, when it is 1 to 8 ASCII alphanumerics after a non-empty
/// stem.
fn extension_of(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    let valid = !stem.is_empty()
        && (1..=EXTENSION_MAX).contains(&extension.len())
        && extension.chars().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| extension.to_ascii_lowercase())
}

/// Sixteen lowercase hex characters: a hash of the call counter and of the time, under a random
/// key.
fn random_stem() -> String {
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| u64::try_from(elapsed.as_nanos()).unwrap_or(0));
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(count);
    hasher.write_u64(nanos);
    format!("{:016x}", hasher.finish())
}

/// `bytes` without its metadata segments, or `bytes` unchanged when the structure is not a valid
/// JPEG up to its scan.
fn strip_jpeg(bytes: Vec<u8>) -> Vec<u8> {
    jpeg_rebuild(&bytes).unwrap_or(bytes)
}

/// One marker segment of the JPEG header: its marker, and its bytes (marker, length, payload).
struct Segment<'a> {
    marker: u8,
    bytes: &'a [u8],
}

impl Segment<'_> {
    /// The payload: the bytes after the marker and the length.
    fn payload(&self) -> &[u8] {
        &self.bytes[4..]
    }
}

/// The JPEG rebuilt without its metadata, `None` when the header is malformed.
fn jpeg_rebuild(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut segments = Vec::new();
    let mut pos = 2;
    let scan = loop {
        if *bytes.get(pos)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(pos + 1)?;
        match marker {
            0xFF => {
                pos += 1;
                continue;
            }
            0xDA => break pos,
            0x01 | 0xD8 | 0xD9 | 0xD0..=0xD7 => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([
            *bytes.get(pos + 2)?,
            *bytes.get(pos + 3)?,
        ]));
        if length < 2 {
            return None;
        }
        let end = pos.checked_add(2 + length)?;
        segments.push(Segment {
            marker,
            bytes: bytes.get(pos..end)?,
        });
        pos = end;
    };

    let orientation = segments
        .iter()
        .filter(|segment| segment.marker == 0xE1)
        .find_map(|segment| exif_orientation(segment.payload()))
        .filter(|orientation| ORIENTATIONS.contains(orientation));

    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..2]);
    let mut wrote_orientation = false;
    for segment in segments
        .iter()
        .filter(|segment| keep_jpeg_segment(segment.marker, segment.payload()))
    {
        // The orientation goes right after SOI and APP0, before the first other segment kept.
        if !wrote_orientation && segment.marker != 0xE0 {
            out.extend(orientation.map(orientation_app1).unwrap_or_default());
            wrote_orientation = true;
        }
        out.extend_from_slice(segment.bytes);
    }
    if !wrote_orientation {
        out.extend(orientation.map(orientation_app1).unwrap_or_default());
    }
    out.extend_from_slice(&bytes[scan..]);
    Some(out)
}

/// Whether a header segment is kept: APP2 only as an ICC profile, APP14 (Adobe colour flags) and
/// every other segment; Exif and XMP (APP1), other APP segments, and comments are dropped.
fn keep_jpeg_segment(marker: u8, payload: &[u8]) -> bool {
    match marker {
        0xE1 => false,
        0xE2 => payload.starts_with(b"ICC_PROFILE\0"),
        0xE3..=0xEF => marker == 0xEE,
        0xFE => false,
        _ => true,
    }
}

/// The Orientation tag of an Exif payload (`Exif\0\0` then a TIFF part, in either byte order), when
/// it is a single SHORT value. `None` for anything else, malformed input included.
fn exif_orientation(payload: &[u8]) -> Option<u16> {
    let tiff = payload.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let pair: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let quad: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(quad)
        } else {
            u32::from_le_bytes(quad)
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    let count = usize::from(u16_at(ifd)?);
    for index in 0..count {
        let entry = ifd.checked_add(2 + 12 * index)?;
        if u16_at(entry)? == TAG_ORIENTATION {
            let is_short = u16_at(entry.checked_add(2)?)? == 3;
            let single = u32_at(entry.checked_add(4)?)? == 1;
            return (is_short && single)
                .then(|| u16_at(entry.checked_add(8)?))
                .flatten();
        }
    }
    None
}

/// A minimal APP1 segment holding only the Orientation tag, little-endian, with IFD0 of one entry.
fn orientation_app1(orientation: u16) -> Vec<u8> {
    let mut payload = b"Exif\0\0II*\0".to_vec();
    payload.extend_from_slice(&8u32.to_le_bytes()); // IFD0 right after the TIFF header
    payload.extend_from_slice(&1u16.to_le_bytes()); // one entry
    payload.extend_from_slice(&TAG_ORIENTATION.to_le_bytes());
    payload.extend_from_slice(&3u16.to_le_bytes()); // SHORT
    payload.extend_from_slice(&1u32.to_le_bytes()); // one value
    payload.extend_from_slice(&orientation.to_le_bytes());
    payload.extend_from_slice(&[0, 0]); // the value is padded to four bytes
    payload.extend_from_slice(&0u32.to_le_bytes()); // no next IFD
    let length = u16::try_from(payload.len() + 2).unwrap_or(0);
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&length.to_be_bytes());
    segment.extend(payload);
    segment
}

/// `bytes` without its metadata chunks, or `bytes` unchanged when a chunk is truncated.
fn strip_png(bytes: Vec<u8>) -> Vec<u8> {
    png_rebuild(&bytes).unwrap_or(bytes)
}

/// The PNG rebuilt with the kept chunks, `None` when a chunk is truncated.
fn png_rebuild(bytes: &[u8]) -> Option<Vec<u8>> {
    let body = bytes.strip_prefix(&PNG_SIGNATURE)?;
    let mut out = PNG_SIGNATURE.to_vec();
    let mut pos = 0;
    while pos < body.len() {
        let length = usize::try_from(u32::from_be_bytes(
            body.get(pos..pos.checked_add(4)?)?.try_into().ok()?,
        ))
        .ok()?;
        let kind: [u8; 4] = body.get(pos + 4..pos + 8)?.try_into().ok()?;
        let end = pos.checked_add(12)?.checked_add(length)?;
        let chunk = body.get(pos..end)?;
        if keep_png_chunk(&kind) {
            out.extend_from_slice(chunk);
        }
        pos = end;
        // What follows IEND is not part of the image: dropped, so it cannot carry anything.
        if &kind == b"IEND" {
            break;
        }
    }
    Some(out)
}

/// Whether a PNG chunk is kept: the listed ones, and the unknown critical ones (an ancillary chunk
/// has a lowercase first letter, bit 5 set).
fn keep_png_chunk(kind: &[u8; 4]) -> bool {
    PNG_KEPT.contains(&kind) || (kind[0] & 0x20) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CRC-32 of a PNG chunk.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    /// A PNG chunk: length, type, data and the CRC of type and data.
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[4..]);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    }

    /// The PNG made of the chunks.
    fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut out = PNG_SIGNATURE.to_vec();
        for part in chunks {
            out.extend_from_slice(part);
        }
        out
    }

    /// The types of the chunks of a PNG, in order.
    fn png_kinds(bytes: &[u8]) -> Vec<String> {
        let mut kinds = Vec::new();
        let mut pos = 8;
        while pos < bytes.len() {
            let length = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            kinds.push(String::from_utf8_lossy(&bytes[pos + 4..pos + 8]).into_owned());
            pos += 12 + length;
        }
        kinds
    }

    /// The marker of each segment of a JPEG header, the scan's SOS included.
    fn jpeg_markers(bytes: &[u8]) -> Vec<u8> {
        let mut markers = Vec::new();
        let mut pos = 2;
        loop {
            let marker = bytes[pos + 1];
            markers.push(marker);
            if marker == 0xDA {
                return markers;
            }
            let length = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            pos += 2 + length;
        }
    }

    /// A JPEG segment: marker, length and payload.
    fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, marker];
        out.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    /// Scan data holding bytes that look like markers: a stripper must not read them.
    const SCAN: &[u8] = &[0x12, 0x34, 0xFF, 0x00, 0xFF, 0xE1, 0x56, 0xFF, 0xFE, 0x78];

    /// A JPEG: SOI, the `header` segments, a SOS segment, the scan and EOI.
    fn jpeg_file(header: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        for part in header {
            out.extend_from_slice(part);
        }
        out.extend(segment(0xDA, &[1, 1, 0, 0, 0x3F, 0]));
        out.extend_from_slice(SCAN);
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    fn jfif() -> Vec<u8> {
        segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")
    }

    /// An Exif payload in the byte order `big`, with IFD0 holding Orientation and, when `extra`,
    /// a camera model and a GPS-like tag.
    fn exif(big: bool, orientation: u16, extra: bool) -> Vec<u8> {
        fn put16(out: &mut Vec<u8>, big: bool, value: u16) {
            out.extend_from_slice(&if big {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            });
        }
        fn put32(out: &mut Vec<u8>, big: bool, value: u32) {
            out.extend_from_slice(&if big {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            });
        }
        let mut tiff = if big {
            b"MM\0*".to_vec()
        } else {
            b"II*\0".to_vec()
        };
        put32(&mut tiff, big, 8);
        let entries: u16 = if extra { 3 } else { 1 };
        put16(&mut tiff, big, entries);
        // The model string sits after IFD0: header 8, count 2, entries, next IFD 4.
        let text_at = 8 + 2 + 12 * u32::from(entries) + 4;
        if extra {
            put16(&mut tiff, big, 0x0110);
            put16(&mut tiff, big, 2);
            put32(&mut tiff, big, 12);
            put32(&mut tiff, big, text_at);
        }
        put16(&mut tiff, big, TAG_ORIENTATION);
        put16(&mut tiff, big, 3);
        put32(&mut tiff, big, 1);
        put16(&mut tiff, big, orientation);
        put16(&mut tiff, big, 0);
        if extra {
            put16(&mut tiff, big, 0x8825);
            put16(&mut tiff, big, 4);
            put32(&mut tiff, big, 1);
            put32(&mut tiff, big, 0x1122_3344);
        }
        put32(&mut tiff, big, 0);
        if extra {
            tiff.extend_from_slice(b"CAMERA-X900\0");
        }
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend(tiff);
        payload
    }

    fn has(bytes: &[u8], needle: &[u8]) -> bool {
        bytes.windows(needle.len()).any(|window| window == needle)
    }

    #[test]
    fn random_name_keeps_extension() {
        let name = random_name("Photo.JPG");
        assert!(name.ends_with(".jpg"), "{name}");
        let stem = name.strip_suffix(".jpg").unwrap();
        assert_eq!(stem.len(), 16);
        assert!(
            stem.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase())
        );
        assert_eq!(
            anonymise("a.Tar.gz", "application/gzip", vec![1])
                .0
                .matches('.')
                .count(),
            1
        );
    }

    #[test]
    fn names_differ_between_calls() {
        let names: std::collections::HashSet<String> =
            (0..200).map(|_| random_name("same.txt")).collect();
        assert_eq!(names.len(), 200);
    }

    #[test]
    fn name_without_extension_stays_without() {
        for name in ["README", ".bashrc", "archive.averyveryverylong"] {
            let out = random_name(name);
            assert_eq!(out.len(), 16, "{name} -> {out}");
            assert!(!out.contains('.'), "{name} -> {out}");
        }
    }

    #[test]
    fn jpeg_exif_and_comment_removed() {
        let input = jpeg_file(&[
            jfif(),
            segment(0xE1, &exif(false, 1, true)),
            segment(0xE2, b"NotICC\0data"),
            segment(0xE2, b"ICC_PROFILE\0\x01\x01profile"),
            segment(0xED, b"Photoshop 3.0\0"),
            segment(0xEE, b"Adobe\0\x64\0\0\0\0\x01"),
            segment(0xFE, b"taken by a camera"),
            segment(0xDB, &[0; 65]),
        ]);
        let (name, out) = anonymise("p.jpeg", "image/jpeg", input.clone());
        assert!(name.ends_with(".jpeg"));
        assert_eq!(jpeg_markers(&out), [0xE0, 0xE2, 0xEE, 0xDB, 0xDA]);
        assert!(!has(&out, b"CAMERA-X900"));
        assert!(!has(&out, b"taken by"));
        assert!(has(&out, b"ICC_PROFILE\0"));
        let sos = input
            .windows(2)
            .position(|window| window == [0xFF, 0xDA])
            .unwrap();
        assert!(out.ends_with(&input[sos..]));
    }

    #[test]
    fn jpeg_scan_data_untouched() {
        let input = jpeg_file(&[jfif(), segment(0xE1, &exif(true, 1, true))]);
        let (_, out) = anonymise("p.jpg", "image/jpeg", input.clone());
        let sos = input
            .windows(2)
            .position(|window| window == [0xFF, 0xDA])
            .unwrap();
        assert!(out.ends_with(&input[sos..]));
    }

    #[test]
    fn oriented_jpeg_keeps_only_orientation() {
        let input = jpeg_file(&[
            jfif(),
            segment(0xE1, &exif(true, 6, true)),
            segment(0xFE, b"comment"),
        ]);
        let (_, out) = anonymise("p.jpg", "image/jpeg", input);
        let expected_app1 = [
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 0x2A, 0x00, 0x08,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        assert_eq!(jpeg_markers(&out), [0xE0, 0xE1, 0xDA]);
        assert!(has(&out, &expected_app1), "{out:?}");
        assert!(!has(&out, b"CAMERA"));
        assert!(!has(&out, &[0x11, 0x22, 0x33, 0x44]));
        assert!(!has(&out, b"comment"));
    }

    #[test]
    fn orientation_one_drops_exif_entirely() {
        let input = jpeg_file(&[jfif(), segment(0xE1, &exif(false, 1, true))]);
        let (_, out) = anonymise("p.jpg", "image/jpeg", input);
        assert_eq!(jpeg_markers(&out), [0xE0, 0xDA]);
        assert!(!has(&out, b"Exif"));
    }

    #[test]
    fn big_endian_and_little_endian_exif_both_read() {
        assert_eq!(exif_orientation(&exif(true, 6, false)), Some(6));
        assert_eq!(exif_orientation(&exif(false, 8, true)), Some(8));
        assert_eq!(exif_orientation(&exif(true, 3, true)), Some(3));
        // Out of the rotations and mirrors: nothing is kept.
        let input = jpeg_file(&[jfif(), segment(0xE1, &exif(false, 9, false))]);
        let (_, out) = anonymise("p.jpg", "image/jpeg", input);
        assert_eq!(jpeg_markers(&out), [0xE0, 0xDA]);
    }

    #[test]
    fn malformed_exif_drops_exif() {
        // The IFD offset points past the end of the segment.
        let mut payload = b"Exif\0\0II*\0".to_vec();
        payload.extend_from_slice(&1000u32.to_le_bytes());
        assert_eq!(exif_orientation(&payload), None);
        let input = jpeg_file(&[jfif(), segment(0xE1, &payload)]);
        let (_, out) = anonymise("p.jpg", "image/jpeg", input);
        assert_eq!(jpeg_markers(&out), [0xE0, 0xDA]);
    }

    #[test]
    fn truncated_jpeg_is_returned_unchanged() {
        let full = jpeg_file(&[jfif(), segment(0xE1, &exif(false, 6, true))]);
        let at = full.windows(2).position(|w| w == [0xFF, 0xE1]).unwrap();
        let cut = full[..at + 9].to_vec();
        let (_, out) = anonymise("p.jpg", "image/jpeg", cut.clone());
        assert_eq!(out, cut);
    }

    #[test]
    fn png_text_and_exif_chunks_removed() {
        let input = png(&[
            chunk(b"IHDR", &[0; 13]),
            chunk(b"tEXt", b"Comment\0secret place"),
            chunk(b"eXIf", &exif(false, 1, true)),
            chunk(b"IDAT", &[9, 8, 7]),
            chunk(b"iTXt", b"XML:com.adobe.xmp\0\0\0\0\0<x/>"),
            chunk(b"tIME", &[7, 0xE8, 11, 24, 12, 0, 0]),
            chunk(b"zTXt", b"Author\0\0x"),
            chunk(b"prVt", b"private"),
            chunk(b"IEND", &[]),
        ]);
        let (_, out) = anonymise("p.png", "image/png", input);
        let expected = png(&[
            chunk(b"IHDR", &[0; 13]),
            chunk(b"IDAT", &[9, 8, 7]),
            chunk(b"IEND", &[]),
        ]);
        assert_eq!(out, expected);
    }

    #[test]
    fn png_keeps_critical_chunks_and_icc() {
        let parts = [
            chunk(b"IHDR", &[0; 13]),
            chunk(b"iCCP", b"icc\0\0x"),
            chunk(b"PLTE", &[1, 2, 3]),
            chunk(b"gAMA", &[0, 0, 0xB1, 0x8F]),
            chunk(b"cHRM", &[0; 32]),
            chunk(b"sRGB", &[0]),
            chunk(b"sBIT", &[8, 8, 8]),
            chunk(b"pHYs", &[0; 9]),
            chunk(b"bKGD", &[0, 0]),
            chunk(b"tRNS", &[0, 0]),
            chunk(b"acTL", &[0; 8]),
            chunk(b"fcTL", &[0; 26]),
            chunk(b"IDAT", &[5; 4]),
            chunk(b"fdAT", &[6; 8]),
            chunk(b"IEND", &[]),
        ];
        let input = png(&parts);
        let (_, out) = anonymise("p.png", "image/png", input.clone());
        assert_eq!(out, input);
        assert_eq!(png_kinds(&out).len(), 15);
    }

    #[test]
    fn truncated_png_is_returned_unchanged() {
        let input = png(&[chunk(b"IHDR", &[0; 13]), chunk(b"IEND", &[])]);
        let cut = input[..input.len() - 5].to_vec();
        let (_, out) = anonymise("p.png", "image/png", cut.clone());
        assert_eq!(out, cut);
    }

    #[test]
    fn png_data_after_iend_is_dropped_with_the_metadata() {
        let mut input = png(&[
            chunk(b"IHDR", &[0; 13]),
            chunk(b"tEXt", b"Author\0me"),
            chunk(b"IEND", &[]),
        ]);
        input.push(0);
        let (_, out) = anonymise("p.png", "image/png", input);
        assert!(!out.windows(6).any(|w| w == b"Author"));
        assert!(out.ends_with(&chunk(b"IEND", &[])));
    }

    #[test]
    fn jpeg_mime_without_soi_is_returned_unchanged() {
        let input = vec![0, 0, 0xFF, 0xE1, 0, 4, 0, 0, 0xFF, 0xDA, 0, 2];
        let (_, out) = anonymise("p.jpg", "image/jpeg", input.clone());
        assert_eq!(out, input);
    }

    #[test]
    fn unknown_type_only_renamed() {
        let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00".to_vec();
        let (name, out) = anonymise("Animation.GIF", "image/gif", gif.clone());
        assert!(name.ends_with(".gif"), "{name}");
        assert_eq!(out, gif);
        let text = b"exif is only text here".to_vec();
        let (_, out) = anonymise("notes.txt", "text/plain", text.clone());
        assert_eq!(out, text);
    }
}
