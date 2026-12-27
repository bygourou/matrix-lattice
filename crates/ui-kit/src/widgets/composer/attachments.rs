//! Attachments of the composer (W5.6b): the files and pasted images that go with the next
//! message.
//!
//! An [`Attachment`] is plain data: the name, the MIME type and the bytes. The app or the
//! platform layer reads the file or the clipboard and hands it over; the composer never touches
//! the OS. An image gets a small thumbnail, decoded off the UI thread: adding it returns a
//! [`Task`] that decodes on the blocking pool and answers with [`Message::ThumbnailReady`].
//! Until then the chip shows a generic image icon. An image above [`THUMBNAIL_MAX_SOURCE_BYTES`],
//! or one that does not decode, keeps the icon and never gets a thumbnail.

use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

use iced::Task;
use iced::widget::image::Handle;
use image::{ImageReader, Limits};

use super::Message;
use super::edits::Edited;
use crate::image_edit::codec;
use crate::t;

/// Attachments per message.
pub const MAX_ATTACHMENTS: usize = 10;

/// Largest attachment, in bytes (100 MiB).
pub const MAX_ATTACHMENT_BYTES: usize = 100 * 1024 * 1024;

/// Largest total of the attachments of a message, in bytes (200 MiB).
pub const MAX_TOTAL_BYTES: usize = 200 * 1024 * 1024;

/// Largest image that gets a thumbnail, in bytes (20 MiB). Bigger images keep the icon.
pub const THUMBNAIL_MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;

/// Largest image decoded for a thumbnail, in pixels (40 megapixels). Read from the header, so
/// a bomb is refused before any pixel is decoded.
pub const THUMBNAIL_MAX_PIXELS: u64 = 40_000_000;

/// Memory the decoder may allocate for a thumbnail (64 MiB). The decoded RGBA of an image is
/// its width times its height times four bytes, so this, not [`THUMBNAIL_MAX_PIXELS`], is what
/// bounds the decoded size in practice.
pub const THUMBNAIL_MAX_ALLOC: u64 = 64 * 1024 * 1024;

/// Longest side of a thumbnail, in pixels.
pub const THUMBNAIL_PX: u32 = 96;

/// Longest name shown in a chip, in characters. Longer names keep their extension and get a
/// middle ellipsis.
pub const NAME_MAX_CHARS: usize = 24;

/// Longest extension kept by [`display_name`], in characters.
const EXTENSION_MAX_CHARS: usize = 8;

/// A file or an image to send with the message.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The file name, as shown and as sent.
    pub name: String,
    /// The MIME type, for example `image/png`. It decides the kind, not the bytes.
    pub mime: String,
    /// The bytes. Shared, so the composer and the app can hold them without copies.
    pub data: Arc<Vec<u8>>,
    /// Set while the edited picture is being made (see `edits.rs`): there are no bytes yet, and
    /// never those of the original. The bytes come in [`super::Out::EditDone`].
    pub waiting: Option<EditTicket>,
}

/// Names one application of an edit to a picture, across all the composers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditTicket(pub(super) u64);

impl Attachment {
    /// An attachment of `data` named `name`, of type `mime`.
    pub fn new(name: impl Into<String>, mime: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            mime: mime.into(),
            data: Arc::new(data),
            waiting: None,
        }
    }

    /// The kind, from the MIME type.
    pub fn kind(&self) -> AttachmentKind {
        AttachmentKind::from_mime(&self.mime)
    }

    /// The size of the bytes, in bytes.
    pub fn size(&self) -> usize {
        self.data.len()
    }
}

// The name and the bytes are private, and are not printed: only the length of the bytes is.
impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachment")
            .field("mime", &self.mime)
            .field("size", &self.size())
            .field("waiting", &self.waiting)
            .finish()
    }
}

/// What an attachment is, from its MIME type. Decides the icon and whether it gets a thumbnail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    /// Anything else.
    File,
}

impl AttachmentKind {
    /// The kind of `mime`: the part before the slash, so `image/png; x=1` is an image.
    pub fn from_mime(mime: &str) -> Self {
        let major = mime.split_once('/').map_or(mime, |(major, _)| major).trim();
        if major.eq_ignore_ascii_case("image") {
            Self::Image
        } else if major.eq_ignore_ascii_case("video") {
            Self::Video
        } else if major.eq_ignore_ascii_case("audio") {
            Self::Audio
        } else {
            Self::File
        }
    }
}

/// Why an attachment was refused. The text of the error is logged: it does not name the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AttachError {
    /// The composer is disabled and takes no attachments.
    #[error("the composer is disabled")]
    Disabled,
    /// The attachment has no bytes.
    #[error("the file is empty")]
    Empty { name: String },
    /// The attachment is larger than [`MAX_ATTACHMENT_BYTES`].
    #[error("the file is {size} bytes, more than the {max} allowed")]
    TooLarge {
        name: String,
        size: usize,
        max: usize,
    },
    /// The message has [`MAX_ATTACHMENTS`] attachments already.
    #[error("a message takes at most {max} attachments")]
    TooMany { max: usize },
    /// The attachments of the message would total more than [`MAX_TOTAL_BYTES`].
    #[error("the attachments would total more than {max} bytes")]
    TotalTooLarge { max: usize },
    /// The edit of a picture failed: the message waits until it is edited again or removed.
    #[error("the edit of a picture failed")]
    EditFailed,
    /// The edited picture is larger than [`MAX_ATTACHMENT_BYTES`].
    #[error("the edited picture {name} is larger than the {max} bytes allowed")]
    EditTooLarge { name: String, max: usize },
    /// The edited picture makes the attachments total more than [`MAX_TOTAL_BYTES`].
    #[error("the edited picture would make the attachments total more than {max} bytes")]
    EditTotalTooLarge { max: usize },
}

impl AttachError {
    /// The reason, as the user reads it.
    pub fn user_message(&self) -> String {
        match self {
            Self::Disabled => t!("w5-composer-attach-disabled"),
            Self::Empty { name } => t!("w5-composer-attach-empty", name = name.as_str()),
            Self::TooLarge { name, max, .. } => t!(
                "w5-composer-attach-too-large",
                name = name.as_str(),
                max = size_label(*max)
            ),
            Self::TooMany { max } => t!("w5-composer-attach-too-many", max = *max),
            Self::TotalTooLarge { max } => {
                t!("w5-composer-attach-total-too-large", max = size_label(*max))
            }
            Self::EditFailed => t!("mod-image-editor-failed-send"),
            Self::EditTooLarge { name, max } => t!(
                "mod-image-editor-too-large-send",
                name = name.as_str(),
                max = size_label(*max)
            ),
            Self::EditTotalTooLarge { max } => t!(
                "mod-image-editor-total-too-large-send",
                max = size_label(*max)
            ),
        }
    }
}

/// Checks the attachment on its own: not empty, not above [`MAX_ATTACHMENT_BYTES`].
pub(super) fn validate(attachment: &Attachment) -> Result<(), AttachError> {
    if attachment.size() == 0 {
        return Err(AttachError::Empty {
            name: attachment.name.clone(),
        });
    }
    if attachment.size() > MAX_ATTACHMENT_BYTES {
        return Err(AttachError::TooLarge {
            name: attachment.name.clone(),
            size: attachment.size(),
            max: MAX_ATTACHMENT_BYTES,
        });
    }
    Ok(())
}

/// An attachment as the composer holds it: the data, its thumbnail when it has one, and the
/// labels the view shows, made once here so that no frame allocates them.
#[derive(Clone)]
pub(super) struct Chip {
    /// The id the thumbnail answer is matched with. Never reused by the composer.
    pub(super) id: u64,
    pub(super) attachment: Attachment,
    /// `None` until the thumbnail is decoded, and for a file or an image with no thumbnail.
    pub(super) thumbnail: Option<Handle>,
    /// Counts the changes of the file: a thumbnail answer made from another file is dropped.
    pub(super) thumbnail_generation: u64,
    /// The name, shortened by [`display_name`].
    pub(super) name_label: String,
    /// The size, as [`size_label`] writes it.
    pub(super) size_label: String,
    /// Whether the image editor can open it.
    pub(super) editable: bool,
    /// What the image editor did to it.
    pub(super) edited: Edited,
}

impl Chip {
    /// The chip of `attachment` with id `id`, and no thumbnail yet.
    pub(super) fn new(id: u64, attachment: Attachment) -> Self {
        let name_label = display_name(&attachment.name, NAME_MAX_CHARS);
        let size_label = size_label(attachment.size());
        let editable = attachment.kind() == AttachmentKind::Image
            && codec::is_editable(attachment.data.as_slice());
        Self {
            id,
            attachment,
            thumbnail: None,
            thumbnail_generation: 0,
            name_label,
            size_label,
            editable,
            edited: Edited::No,
        }
    }
}

/// Whether `attachment` gets a thumbnail at all: an image no bigger than
/// [`THUMBNAIL_MAX_SOURCE_BYTES`].
pub(super) fn wants_thumbnail(attachment: &Attachment) -> bool {
    attachment.kind() == AttachmentKind::Image && attachment.size() <= THUMBNAIL_MAX_SOURCE_BYTES
}

/// The task that decodes the thumbnail of the file `generation` of attachment `id` on the
/// blocking pool, and answers with [`Message::ThumbnailReady`]. A task with nothing to decode is
/// [`Task::none`].
pub(super) fn thumbnail_task(id: u64, generation: u64, attachment: &Attachment) -> Task<Message> {
    if !wants_thumbnail(attachment) {
        return Task::none();
    }
    let data = Arc::clone(&attachment.data);
    Task::perform(decode(data), move |thumbnail| Message::ThumbnailReady {
        id,
        generation,
        thumbnail,
    })
}

/// Decodes the thumbnail on the blocking pool. A failed or cancelled decode gives `None`.
async fn decode(data: Arc<Vec<u8>>) -> Option<Handle> {
    tokio::task::spawn_blocking(move || thumbnail(data.as_slice()))
        .await
        .ok()
        .flatten()
}

/// The thumbnail of the image in `bytes`, or `None` when it does not decode or is over
/// [`THUMBNAIL_MAX_PIXELS`] (checked from the header, before any pixel is decoded). The pixels
/// are RGBA, at most [`THUMBNAIL_PX`] on each side, aspect ratio kept.
pub(super) fn thumbnail(bytes: &[u8]) -> Option<Handle> {
    let (width, height) = limited_reader(bytes)?.into_dimensions().ok()?;
    if u64::from(width) * u64::from(height) > THUMBNAIL_MAX_PIXELS {
        return None;
    }
    let image = limited_reader(bytes)?.decode().ok()?;
    let rgba = image.thumbnail(THUMBNAIL_PX, THUMBNAIL_PX).into_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Handle::from_rgba(width, height, rgba.into_raw()))
}

/// A reader of `bytes` with the format guessed from the content and the allocation capped at
/// [`THUMBNAIL_MAX_ALLOC`].
fn limited_reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(THUMBNAIL_MAX_ALLOC);
    reader.limits(limits);
    Some(reader)
}

/// The size of an attachment as shown: bytes, kilobytes or megabytes, rounded up.
pub(super) fn size_label(bytes: usize) -> String {
    const KB: usize = 1024;
    const MB: usize = 1024 * KB;
    if bytes < KB {
        t!("w5-composer-size-bytes", count = bytes)
    } else if bytes < MB {
        t!("w5-composer-size-kb", count = bytes.div_ceil(KB))
    } else {
        t!("w5-composer-size-mb", count = bytes.div_ceil(MB))
    }
}

/// `name` in at most `max_chars` characters. A longer name keeps its extension (at most
/// [`EXTENSION_MAX_CHARS`] characters, dot included) and gets a middle ellipsis in its stem:
/// `holiday-photos-from-the-mountains.jpeg` becomes `holiday-ph…tains.jpeg`. A name with no
/// usable extension gets the middle ellipsis over its whole length, and a name too short to
/// show anything around the ellipsis is cut at the start and ends with it.
pub(super) fn display_name(name: &str, max_chars: usize) -> String {
    const ELLIPSIS: char = '…';
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars {
        return name.to_owned();
    }
    let dot = chars
        .iter()
        .rposition(|&c| c == '.')
        .filter(|&i| i > 0 && chars.len() - i <= EXTENSION_MAX_CHARS);
    let stem_end = dot.unwrap_or(chars.len());
    let extension = dot.map_or(0, |i| chars.len() - i);
    let budget = max_chars.saturating_sub(extension + 1);
    if budget < 2 {
        let mut out: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        out.push(ELLIPSIS);
        return out;
    }
    let head = budget.div_ceil(2);
    let tail = budget - head;
    let mut out: String = chars[..head].iter().collect();
    out.push(ELLIPSIS);
    out.extend(&chars[stem_end - tail..]);
    out
}

/// A PNG of `width` by `height` pixels, all of one colour. Tests only.
#[cfg(test)]
pub(super) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    use image::{ImageFormat, Rgba, RgbaImage};

    let image = RgbaImage::from_pixel(width, height, Rgba([200, 60, 20, 255]));
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, ImageFormat::Png)
        .expect("a PNG of a generated image");
    buffer.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumbnail_size(handle: &Option<Handle>) -> Option<(u32, u32)> {
        match handle {
            Some(Handle::Rgba { width, height, .. }) => Some((*width, *height)),
            _ => None,
        }
    }

    /// CRC-32 as PNG chunks need it. Tests only.
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// One PNG chunk: length, kind, data and the CRC of kind and data. Tests only.
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let mut covered = kind.to_vec();
        covered.extend(data);
        out.extend(crc32(&covered).to_be_bytes());
        out
    }

    /// A PNG that declares `width` by `height` pixels and carries an empty image: the header
    /// reads, the pixels are never there. Tests only.
    fn png_declaring(width: u32, height: u32) -> Vec<u8> {
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        // 8-bit RGBA, deflate, no filter, no interlace.
        ihdr.extend([8, 6, 0, 0, 0]);
        // An empty zlib stream.
        let idat = [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        out.extend(chunk(b"IHDR", &ihdr));
        out.extend(chunk(b"IDAT", &idat));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn kind_comes_from_the_major_type() {
        assert_eq!(
            AttachmentKind::from_mime("image/png"),
            AttachmentKind::Image
        );
        assert_eq!(
            AttachmentKind::from_mime("IMAGE/JPEG; q=1"),
            AttachmentKind::Image
        );
        assert_eq!(
            AttachmentKind::from_mime("video/mp4"),
            AttachmentKind::Video
        );
        assert_eq!(
            AttachmentKind::from_mime("audio/ogg"),
            AttachmentKind::Audio
        );
        assert_eq!(
            AttachmentKind::from_mime("application/pdf"),
            AttachmentKind::File
        );
        assert_eq!(AttachmentKind::from_mime(""), AttachmentKind::File);
    }

    #[test]
    fn debug_does_not_print_the_bytes() {
        let attachment = Attachment::new("a.bin", "application/octet-stream", vec![7; 1000]);
        let text = format!("{attachment:?}");
        assert!(text.contains("size: 1000"), "{text}");
        assert!(!text.contains("7, 7"), "{text}");
    }

    #[test]
    fn empty_and_too_large_are_refused() {
        let empty = Attachment::new("e", "text/plain", Vec::new());
        assert!(matches!(validate(&empty), Err(AttachError::Empty { .. })));
        let big = Attachment::new("b", "text/plain", vec![0; MAX_ATTACHMENT_BYTES + 1]);
        assert!(matches!(
            validate(&big),
            Err(AttachError::TooLarge { size, .. }) if size == MAX_ATTACHMENT_BYTES + 1
        ));
    }

    #[test]
    fn exactly_the_maximum_is_accepted() {
        let data = Arc::new(vec![0; MAX_ATTACHMENT_BYTES]);
        let at_max = Attachment {
            name: "max.bin".to_owned(),
            mime: "application/octet-stream".to_owned(),
            data,
            waiting: None,
        };
        assert!(validate(&at_max).is_ok());
        let one_byte = Attachment::new("one", "text/plain", vec![0; 1]);
        assert!(validate(&one_byte).is_ok());
    }

    #[test]
    fn a_valid_png_gets_a_small_rgba_thumbnail() {
        let bytes = png_bytes(300, 150);
        assert_eq!(
            thumbnail_size(&thumbnail(&bytes)),
            Some((THUMBNAIL_PX, THUMBNAIL_PX / 2))
        );
    }

    #[test]
    fn a_thumbnail_is_not_decoded_on_add() {
        // The task decodes off the thread that adds; the chip starts with none.
        let attachment = Attachment::new("wide.png", "image/png", png_bytes(300, 150));
        assert!(wants_thumbnail(&attachment));
        assert!(Chip::new(1, attachment).thumbnail.is_none());
    }

    #[test]
    fn a_corrupt_image_gets_no_thumbnail() {
        let attachment = Attachment::new("broken.png", "image/png", b"not a png".to_vec());
        assert_eq!(attachment.kind(), AttachmentKind::Image);
        assert!(thumbnail(attachment.data.as_slice()).is_none());
    }

    #[test]
    fn a_file_is_not_a_thumbnail_candidate() {
        let attachment = Attachment::new("notes.pdf", "application/pdf", png_bytes(8, 8));
        assert!(!wants_thumbnail(&attachment));
    }

    #[test]
    fn a_header_declaring_too_many_pixels_is_refused_before_decoding() {
        // 50 000 by 50 000 is 2.5 gigapixels: the header reads, the pixels are refused.
        let bytes = png_declaring(50_000, 50_000);
        let header = ImageReader::new(Cursor::new(bytes.as_slice()))
            .with_guessed_format()
            .ok()
            .and_then(|reader| reader.into_dimensions().ok());
        assert_eq!(header, Some((50_000, 50_000)));
        assert!(thumbnail(&bytes).is_none());
    }

    #[test]
    fn an_image_over_the_source_limit_gets_no_thumbnail_though_it_decodes() {
        // A valid PNG, padded past the limit with bytes after IEND: the decoder ignores them,
        // so only the size rule can refuse it.
        let mut data = png_bytes(4, 4);
        assert!(thumbnail(&data).is_some());
        data.resize(THUMBNAIL_MAX_SOURCE_BYTES + 1, 0);
        let attachment = Attachment::new("huge.png", "image/png", data);
        assert!(!wants_thumbnail(&attachment));
        assert!(thumbnail(attachment.data.as_slice()).is_some());
    }

    #[test]
    fn display_name_keeps_short_names() {
        assert_eq!(display_name("short.png", NAME_MAX_CHARS), "short.png");
    }

    #[test]
    fn display_name_keeps_the_extension_and_the_length() {
        let name = "holiday-photos-from-the-mountains.jpeg";
        let short = display_name(name, NAME_MAX_CHARS);
        assert_eq!(short.chars().count(), NAME_MAX_CHARS, "{short}");
        assert!(short.ends_with(".jpeg"), "{short}");
        assert!(short.starts_with("holiday-"), "{short}");
        assert!(short.contains('…'), "{short}");
    }

    #[test]
    fn display_name_cuts_a_name_without_extension() {
        let short = display_name(&"x".repeat(40), NAME_MAX_CHARS);
        assert_eq!(short.chars().count(), NAME_MAX_CHARS);
        assert!(short.starts_with('x') && short.ends_with('x'), "{short}");
        assert!(short.contains('…'), "{short}");
    }

    #[test]
    fn display_name_counts_characters_not_bytes() {
        let name = format!("{}.png", "日本語".repeat(10));
        let short = display_name(&name, NAME_MAX_CHARS);
        assert_eq!(short.chars().count(), NAME_MAX_CHARS, "{short}");
        assert!(short.ends_with(".png"), "{short}");
    }

    #[test]
    fn display_name_drops_an_extension_that_is_too_long() {
        // The "extension" is 23 characters: it is not kept, the whole name takes the ellipsis.
        let name = "report.thisextensionistoolong";
        let short = display_name(name, 12);
        assert_eq!(short.chars().count(), 12, "{short}");
        assert!(short.contains('…'), "{short}");
        assert!(!short.contains("thisext"), "{short}");
    }

    #[test]
    fn size_labels_are_bytes_kilobytes_or_megabytes() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(1023), "1023 B");
        assert_eq!(size_label(1025), "2 KB");
        assert_eq!(size_label(MAX_ATTACHMENT_BYTES), "100 MB");
    }

    #[test]
    fn user_messages_name_the_limit() {
        let too_many = AttachError::TooMany {
            max: MAX_ATTACHMENTS,
        };
        assert!(too_many.user_message().contains("10"), "{too_many:?}");
        let empty = AttachError::Empty {
            name: "a.txt".to_owned(),
        };
        assert!(empty.user_message().contains("a.txt"));
    }
}
