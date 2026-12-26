//! Reading the picture, making the preview of an edit, and writing the picture to send.
//!
//! Colour: the pixels are edited as they are in the file, as the timeline shows them. The colour
//! profile of the original is kept with the new file, so the picture looks the same as before in
//! apps that use it. It is the only thing kept beside the pixels.

use std::fmt;
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};

use iced::widget::image::Handle;
use iced::{Point, Rectangle, Size};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder};
use image::codecs::webp::WebPDecoder;
use image::metadata::Orientation;
use image::{
    ColorType, DynamicImage, ImageDecoder, ImageEncoder, ImageError, ImageFormat, ImageReader,
    Limits,
};

use super::raster::{self, Edges, Grid};
use super::{Edit, Mark, Turn};
use crate::widgets::composer::{Attachment, MAX_ATTACHMENT_BYTES};

/// The most pixels a picture may have to be edited (40 megapixels).
pub const MAX_PIXELS: u64 = 40_000_000;
/// The longest side of a picture that is edited, in pixels.
const MAX_SIDE: u32 = 16_384;
/// The most memory a decoder may take.
const MAX_ALLOC: u64 = 256 * 1024 * 1024;
/// The longest side of a preview, in pixels.
const PREVIEW_SIDE: u32 = 2048;
/// A preview smaller than this comes from the whole picture again, if it has more detail: what a
/// deep crop shows must be as readable as what is sent.
const DETAIL_SIDE: f32 = 1400.0;
/// The JPEG quality of an edited picture.
const JPEG_QUALITY: u8 = 90;
/// The largest colour profile kept.
const MAX_PROFILE: usize = 64 * 1024;
/// The longest side of the small picture shown in the composer, in pixels.
const THUMBNAIL_SIDE: u32 = 96;
/// How many chunks of a PNG are read to find out if it moves.
const MAX_CHUNKS: usize = 4096;

/// One picture at a time is decoded whole: two large ones would not fit in a small laptop.
static HEAVY: Mutex<()> = Mutex::new(());

/// Why a picture cannot be edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// More than [`MAX_PIXELS`], or too much memory.
    #[error("the picture is too large to edit")]
    TooLarge,
    /// An animation: an edit would keep one image of it.
    #[error("the picture is animated")]
    Animated,
    /// Not a PNG, a JPEG or a WebP.
    #[error("the picture is of a kind that is not edited")]
    Unsupported,
    /// It cannot be read, or written again.
    #[error("the picture cannot be read")]
    Damaged,
}

impl From<ImageError> for Refusal {
    fn from(err: ImageError) -> Self {
        match err {
            ImageError::Limits(_) => Self::TooLarge,
            ImageError::Unsupported(_) => Self::Unsupported,
            _ => Self::Damaged,
        }
    }
}

/// Whether the editor is offered for a file: a PNG, a JPEG or a WebP that does not move. Reads the
/// start of the file only, so it can run anywhere; the size is looked at when it opens.
pub fn is_editable(bytes: &[u8]) -> bool {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Jpeg) => true,
        Ok(ImageFormat::Png) => !png_moves(bytes),
        // The animation bit of the extended header; a file without that header is a still.
        Ok(ImageFormat::WebP) => {
            bytes.get(12..16) != Some(b"VP8X") || bytes.get(20).is_some_and(|flags| flags & 2 == 0)
        }
        _ => false,
    }
}

/// Whether a PNG has an animation chunk, which comes before the pixels. A file too odd to tell
/// counts as one: the editor is not offered.
fn png_moves(bytes: &[u8]) -> bool {
    let mut at = 8usize;
    for _ in 0..MAX_CHUNKS {
        let (Some(length), Some(kind)) = (bytes.get(at..at + 4), bytes.get(at + 4..at + 8)) else {
            return true;
        };
        match kind {
            b"acTL" => return true,
            b"IDAT" => return false,
            _ => {}
        }
        let length = length
            .iter()
            .fold(0usize, |sum, byte| (sum << 8) | usize::from(*byte));
        at = at.saturating_add(length).saturating_add(12);
    }
    true
}

/// A picture read whole: upright, in 8-bit RGB, or RGBA when it can be transparent.
struct Picture {
    image: DynamicImage,
    format: ImageFormat,
    profile: Option<Vec<u8>>,
}

/// Reads a picture whole. The size is checked before any pixel is.
fn decode(bytes: &[u8]) -> Result<Picture, Refusal> {
    let format = image::guess_format(bytes).map_err(|_| Refusal::Unsupported)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    let moves = match format {
        ImageFormat::Jpeg => false,
        ImageFormat::Png => {
            PngDecoder::with_limits(Cursor::new(bytes), limits.clone())?.is_apng()?
        }
        ImageFormat::WebP => WebPDecoder::new(Cursor::new(bytes))?.has_animation(),
        _ => return Err(Refusal::Unsupported),
    };
    if moves {
        return Err(Refusal::Animated);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS || width.max(height) > MAX_SIDE {
        return Err(Refusal::TooLarge);
    }
    if pixels == 0 {
        return Err(Refusal::Damaged);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile().ok().flatten().filter(|profile| {
        // The pixels are written as RGB: a profile for grey or for ink does not fit them any more.
        profile.len() <= MAX_PROFILE && profile.get(16..20) == Some(b"RGB ")
    });
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image = match image.color() {
        ColorType::Rgb8 | ColorType::Rgba8 => image,
        color if color.has_alpha() => image.into_rgba8().into(),
        _ => image.into_rgb8().into(),
    };
    image.apply_orientation(orientation);
    Ok(Picture {
        image,
        format,
        profile,
    })
}

/// `image` turned.
fn turned(image: DynamicImage, turn: Turn) -> DynamicImage {
    let image = if turn.mirrored { image.fliph() } else { image };
    match turn.quarters % 4 {
        1 => image.rotate90(),
        2 => image.rotate180(),
        3 => image.rotate270(),
        _ => image,
    }
}

/// `image` with its longest side at most `side`.
fn shrunk(image: DynamicImage, side: u32) -> DynamicImage {
    if image.width().max(image.height()) <= side {
        image
    } else {
        image.thumbnail(side, side)
    }
}

/// The scale from a picture of `size` to `image`, an exact number of pixels on both sides.
fn scale_of(image: &DynamicImage, size: Size<u32>) -> (f32, f32) {
    (
        image.width() as f32 / size.width as f32,
        image.height() as f32 / size.height as f32,
    )
}

/// A picture open in the editor: its size, and a copy small enough to work on.
#[derive(Clone)]
pub struct Opened {
    /// The size of the upright picture, in pixels.
    pub size: Size<u32>,
    base: Arc<DynamicImage>,
}

// The pixels are private.
impl fmt::Debug for Opened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opened").field("size", &self.size).finish()
    }
}

/// Opens a picture to edit it.
///
/// Errors: see [`Refusal`].
pub fn open(bytes: &[u8]) -> Result<Opened, Refusal> {
    let _one = HEAVY.lock().unwrap_or_else(PoisonError::into_inner);
    let image = decode(bytes)?.image;
    Ok(Opened {
        size: Size::new(image.width(), image.height()),
        base: Arc::new(shrunk(image, PREVIEW_SIDE)),
    })
}

impl Opened {
    /// The whole picture.
    pub fn bounds(&self) -> Rectangle {
        Rectangle::with_size(Size::new(self.size.width as f32, self.size.height as f32))
    }

    /// `area` cut to the picture and moved out to whole pixels of the preview: what a box hides on
    /// screen is then what it hides in the file.
    pub fn snapped_out(&self, area: Rectangle) -> Rectangle {
        self.snapped(area, f32::floor, f32::ceil)
    }

    /// `area` cut to the picture and moved in to whole pixels of the preview: what a crop leaves
    /// out on screen is left out of the file.
    pub fn snapped_in(&self, area: Rectangle) -> Rectangle {
        self.snapped(area, f32::ceil, f32::floor)
    }

    /// The size of a pixel of the preview, in pixels of the picture.
    pub fn pixel(&self) -> Size {
        let scale = scale_of(&self.base, self.size);
        Size::new(1.0 / scale.0, 1.0 / scale.1)
    }

    fn snapped(&self, area: Rectangle, start: fn(f32) -> f32, end: fn(f32) -> f32) -> Rectangle {
        /// The scales are not exact: a place on an edge stays there.
        const NEAR: f32 = 0.01;
        let scale = scale_of(&self.base, self.size);
        let axis = |from: f32, length: f32, scale: f32, limit: u32| {
            let limit = limit as f32;
            let nudge = |value: f32, to: fn(f32) -> f32| {
                let near = value.round();
                if (value - near).abs() < NEAR {
                    near
                } else {
                    to(value)
                }
            };
            let first = nudge(from * scale, start).clamp(0.0, limit - 1.0);
            let last = nudge((from + length) * scale, end).clamp(first + 1.0, limit);
            (first / scale, (last - first) / scale)
        };
        let (x, width) = axis(area.x, area.width, scale.0, self.base.width());
        let (y, height) = axis(area.y, area.height, scale.1, self.base.height());
        Rectangle {
            x,
            y,
            width,
            height,
        }
    }
}

/// An edit as it will look: what the editor shows.
#[derive(Clone, Debug)]
pub struct Preview {
    /// The pixels.
    pub handle: Handle,
    /// The part of the picture it shows, in pixels of the upright picture.
    pub region: Rectangle,
    /// How it is turned.
    pub turn: Turn,
}

/// Makes the preview of `edit`. `whole` leaves the crop out: the crop tool shows what is around it.
/// `bytes` is the file `opened` was read from: a deep crop is read from it again.
///
/// Errors: only while the file is read again.
pub fn preview(
    opened: &Opened,
    bytes: &[u8],
    edit: &Edit,
    whole: bool,
) -> Result<Preview, Refusal> {
    let region = edit
        .crop
        .filter(|_| !whole)
        .unwrap_or_else(|| opened.bounds());
    let base = &opened.base;
    let size = (opened.size.width, opened.size.height);
    let scale = scale_of(base, opened.size);
    let longest = (region.width * scale.0).max(region.height * scale.1);
    let marks = edit.marks.iter().map(AsRef::as_ref);
    let mut image = if longest < DETAIL_SIDE && base.width() < size.0 {
        let _one = HEAVY.lock().unwrap_or_else(PoisonError::into_inner);
        let whole = decode(bytes)?.image;
        let (x, y, width, height) = raster::kept(region, (1.0, 1.0), size);
        let part = whole.crop_imm(x, y, width, height);
        drop(whole);
        let mut part = shrunk(part, PREVIEW_SIDE);
        let (across, down) = scale_of(&part, Size::new(width, height));
        // `part` starts at (x, y): the marks are moved there first, then scaled.
        let grid = Grid {
            scale: (across, down),
            origin: (0, 0),
        };
        let moved: Vec<Mark> = marks
            .map(|mark| moved(mark, -(x as f32), -(y as f32)))
            .collect();
        raster::paint(&mut part, grid, moved.iter(), Edges::Shown);
        part
    } else {
        let (x, y, width, height) = raster::kept(region, scale, (base.width(), base.height()));
        let mut part = base.crop_imm(x, y, width, height);
        let grid = Grid {
            scale,
            origin: (x, y),
        };
        raster::paint(&mut part, grid, marks, Edges::Shown);
        part
    };
    image = turned(image, edit.turn);
    let pixels = image.into_rgba8();
    Ok(Preview {
        handle: Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw()),
        region,
        turn: edit.turn,
    })
}

/// `mark` at another place.
fn moved(mark: &Mark, dx: f32, dy: f32) -> Mark {
    let by = iced::Vector::new(dx, dy);
    let mut mark = mark.clone();
    match &mut mark {
        Mark::Cover { area, .. } | Mark::Pixelate { area, .. } | Mark::Outline { area, .. } => {
            *area = *area + by;
        }
        Mark::Pen { points, .. } => {
            for point in points {
                *point = *point + by;
            }
        }
        Mark::Arrow { from, to, .. } => {
            *from = *from + by;
            *to = *to + by;
        }
    }
    mark
}

/// An edited picture, ready to be sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    /// The file.
    pub attachment: Attachment,
    /// A small copy of it.
    pub thumbnail: Handle,
}

/// Applies `edit` to a whole picture and writes it again, without any metadata. `original` is not
/// changed.
///
/// A PNG stays a PNG and a JPEG a JPEG. A WebP becomes a JPEG when it was a photo (compressed with
/// loss, opaque), a PNG otherwise.
///
/// Errors: see [`Refusal`]. There is then no file at all, never the original.
pub fn render(original: &Attachment, edit: &Edit) -> Result<Rendered, Refusal> {
    let _one = HEAVY.lock().unwrap_or_else(PoisonError::into_inner);
    let bytes = original.data.as_slice();
    let Picture {
        mut image,
        format,
        profile,
    } = decode(bytes)?;
    let mut origin = (0, 0);
    if let Some(crop) = edit.crop {
        let size = (image.width(), image.height());
        let (x, y, width, height) = raster::kept(crop, (1.0, 1.0), size);
        image = image.crop_imm(x, y, width, height);
        origin = (x, y);
    }
    let grid = Grid {
        scale: (1.0, 1.0),
        origin,
    };
    raster::paint(
        &mut image,
        grid,
        edit.marks.iter().map(AsRef::as_ref),
        Edges::Hidden,
    );
    image = turned(image, edit.turn);
    let photo = match format {
        ImageFormat::Jpeg => true,
        ImageFormat::WebP => !image.color().has_alpha() && !webp_is_exact(bytes),
        _ => false,
    };
    let data = if photo {
        encode_jpeg(&image, profile)?
    } else {
        encode_png(&mut image, profile)?
    };
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(Refusal::TooLarge);
    }
    let small = shrunk(image, THUMBNAIL_SIDE).into_rgba8();
    let mime = if photo { "image/jpeg" } else { "image/png" };
    Ok(Rendered {
        attachment: Attachment::new(name_for(&original.name, photo), mime, data),
        thumbnail: Handle::from_rgba(small.width(), small.height(), small.into_raw()),
    })
}

fn encode_jpeg(image: &DynamicImage, profile: Option<Vec<u8>>) -> Result<Vec<u8>, Refusal> {
    let mut data = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY);
    if let Some(profile) = profile {
        // Only refused by a format that has no profiles.
        let _ = encoder.set_icc_profile(profile);
    }
    encoder.write_image(
        image.as_bytes(),
        image.width(),
        image.height(),
        image.color().into(),
    )?;
    Ok(data)
}

fn encode_png(image: &mut DynamicImage, profile: Option<Vec<u8>>) -> Result<Vec<u8>, Refusal> {
    // A fully transparent pixel can keep the colour of something that was erased.
    if let DynamicImage::ImageRgba8(pixels) = image {
        for pixel in pixels.pixels_mut().filter(|pixel| pixel.0[3] == 0) {
            pixel.0 = [0; 4];
        }
    }
    let mut data = Vec::new();
    let mut encoder =
        PngEncoder::new_with_quality(&mut data, CompressionType::Default, FilterType::Adaptive);
    if let Some(profile) = profile {
        let _ = encoder.set_icc_profile(profile);
    }
    encoder.write_image(
        image.as_bytes(),
        image.width(),
        image.height(),
        image.color().into(),
    )?;
    Ok(data)
}

/// Whether a WebP was compressed without loss, as a screenshot is.
fn webp_is_exact(bytes: &[u8]) -> bool {
    let mut at = 12usize;
    for _ in 0..MAX_CHUNKS {
        let (Some(kind), Some(length)) = (bytes.get(at..at + 4), bytes.get(at + 4..at + 8)) else {
            return false;
        };
        match kind {
            b"VP8L" => return true,
            b"VP8 " => return false,
            _ => {}
        }
        let length = length
            .iter()
            .rev()
            .fold(0usize, |sum, byte| (sum << 8) | usize::from(*byte));
        // Chunks have an even length.
        at = at
            .saturating_add(length)
            .saturating_add(length % 2)
            .saturating_add(8);
    }
    false
}

/// `name` with an extension that fits the file: the one it has, if it does.
fn name_for(name: &str, jpeg: bool) -> String {
    let (fits, extension): (&[&str], &str) = if jpeg {
        (&["jpg", "jpeg", "jpe", "jfif"], "jpg")
    } else {
        (&["png"], "png")
    };
    match name.rsplit_once('.') {
        Some((_, old)) if fits.iter().any(|fit| old.eq_ignore_ascii_case(fit)) => name.to_owned(),
        Some((stem, old))
            if !stem.is_empty()
                && ["png", "jpg", "jpeg", "jpe", "jfif", "webp"]
                    .iter()
                    .any(|known| old.eq_ignore_ascii_case(known)) =>
        {
            format!("{stem}.{extension}")
        }
        _ => format!("{name}.{extension}"),
    }
}

/// The side of the squares that pixelate an area of a picture of `size`: coarse, so that a line of
/// text is one square high or little more.
pub fn block_for(area: Rectangle, size: Size<u32>) -> f32 {
    let longest = size.width.max(size.height) as f32;
    (area.width.min(area.height) / 6.0)
        .max(longest / 48.0)
        .max(12.0)
}

/// The distance under which two places of a stroke are the same, for [`Mark::Pen`].
pub fn far_enough(a: Point, b: Point, least: f32) -> bool {
    (a.x - b.x).hypot(a.y - b.y) >= least
}
