//! Themes from an image (W10.14): the colours of the image become a theme, and the image becomes
//! its background. The palette follows elements-modding (`theme/image-theme.js`): the opaque
//! pixels of a 160 px copy are median-cut into up to 12 colours, spread over the 14 grey tokens
//! and the accent. The background is the image downscaled to 1600 px, laid over the theme's
//! background colour (so transparent areas take it), encoded as JPEG, and blurred once here when
//! asked, since iced has no backdrop blur.
//!
//! Downscaling works on premultiplied colours, so the transparent pixels of a picture do not darken
//! its edges. A theme made with a background is glass: its panels are translucent over it.
//!
//! Reading and decoding take time: the app runs [`prepare_file`] on the blocking pool.

use std::borrow::Cow;
use std::fmt;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, ImageEncoder, ImageReader, Limits, RgbImage, Rgba, RgbaImage};
use lattice_core::api::extras::{THEME_IMAGE_MAX_BYTES, ThemeImage, ThemeImageFormat};

use super::{CustomTheme, TokenOverride};

/// The side of the copy the palette is taken from, in pixels.
const PALETTE_SIDE: u32 = 160;
/// The most colours the median cut keeps.
const PALETTE_BOXES: usize = 12;
/// Pixels with a lower alpha are not part of the palette.
const ALPHA_MIN: u8 = 128;
/// The longest side of the background, in pixels: a larger image is downscaled.
const BACKGROUND_SIDE: u32 = 1600;
/// The JPEG quality of the background.
const BACKGROUND_QUALITY: u8 = 82;
/// The JPEG quality of the background when the first encoding is over the core's size limit.
const BACKGROUND_QUALITY_RETRY: u8 = 70;
/// The blur of the background, in pixels of the 1600 px copy (the reference blurs 28 px).
const BLUR_SIGMA: f32 = 28.0;
/// The largest width and height of a picture the decoder accepts, in pixels.
const DECODE_MAX_SIDE: u32 = 16384;
/// The most memory the decoder may allocate for a picture.
const DECODE_MAX_ALLOC: u64 = 256 * 1024 * 1024;
/// The alpha of the mention highlight on a light theme (the reference's highlight background).
const MENTION_ALPHA_LIGHT: f64 = 0.16;
/// The alpha of the mention highlight on a dark theme.
const MENTION_ALPHA_DARK: f64 = 0.3;
/// The largest image file that is read.
pub const IMAGE_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// A colour as channels from 0 to 255.
type Rgb = [f64; 3];

const BLACK: Rgb = [0.0, 0.0, 0.0];
const WHITE: Rgb = [255.0, 255.0, 255.0];
/// The palette of an image with no opaque pixel (the reference's default).
const FALLBACK: Rgb = [36.0, 36.0, 46.0];

/// A theme made from an image: its theme (the palette, named after the file) and its background
/// file. Its `Debug` prints the counts and the format only.
#[derive(Clone)]
pub struct Prepared {
    /// The palette theme, ready to be stored as its JSON.
    pub theme: CustomTheme,
    /// The background image, as the core stores it.
    pub background: ThemeImage,
}

impl fmt::Debug for Prepared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prepared")
            .field("overrides", &self.theme.overrides.len())
            .field("background", &self.background)
            .finish()
    }
}

/// Why an image could not become a theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    /// The file could not be read.
    #[error("the image file could not be read")]
    Read,
    /// The file is larger than [`IMAGE_MAX_BYTES`].
    #[error("the image file is too large")]
    TooLarge,
    /// The bytes are not an image this app decodes.
    #[error("the image could not be decoded")]
    Decode,
    /// The background could not be encoded, or is larger than the core takes.
    #[error("the background could not be written")]
    Encode,
}

/// Reads the image file at `path` and prepares it (see [`prepare`]). The theme is named after the
/// file name, without its extension.
pub fn prepare_file(path: &Path, blurred: bool) -> Result<Prepared, PrepareError> {
    let meta = std::fs::metadata(path).map_err(|_| PrepareError::Read)?;
    if !meta.is_file() {
        return Err(PrepareError::Read);
    }
    if meta.len() > IMAGE_MAX_BYTES {
        return Err(PrepareError::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| PrepareError::Read)?;
    let name = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    prepare(&bytes, &name, blurred)
}

/// Decodes an image and prepares its palette theme, named `name`, and its background. The
/// theme is glass (its panels are translucent over the background). The background is blurred
/// when `blurred` is set.
pub fn prepare(bytes: &[u8], name: &str, blurred: bool) -> Result<Prepared, PrepareError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| PrepareError::Decode)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(DECODE_MAX_SIDE);
    limits.max_image_height = Some(DECODE_MAX_SIDE);
    limits.max_alloc = Some(DECODE_MAX_ALLOC);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| PrepareError::Decode)?;
    let rgba = decoded.to_rgba8();
    let palette = Palette::of(&sample(&rgba));
    Ok(Prepared {
        theme: CustomTheme {
            glass: true,
            blurred_background: blurred,
            ..named(&palette, name)
        },
        background: background(&rgba, palette.greys[0], blurred)?,
    })
}

/// The palette theme of an image: the greys, the accent and the tokens that follow them. It has
/// no background and is not glass: the background is the image itself (see [`prepare`]).
pub fn palette_theme(rgba: &RgbaImage, name: &str) -> CustomTheme {
    named(&Palette::of(&sample(rgba)), name)
}

/// The theme of a palette, named `name`, with its tokens and no background.
fn named(palette: &Palette, name: &str) -> CustomTheme {
    CustomTheme {
        id: String::new(),
        name: name.to_owned(),
        author: String::new(),
        description: String::new(),
        overrides: palette.overrides(),
        background: None,
        glass: false,
        blurred_background: false,
    }
}

/// The colours the theme is built from.
struct Palette {
    /// The 14 greys, from `gray-100` to `gray-1400`, already reversed for a light image.
    greys: [Rgb; 14],
    /// The colour the accent tokens are built from.
    accent: Rgb,
    /// Whether the image is light: the surfaces are light and the text dark.
    light: bool,
}

impl Palette {
    fn of(pixels: &[[u8; 3]]) -> Self {
        let mut reps = median_cut(pixels, PALETTE_BOXES);
        if reps.is_empty() {
            reps.push(FALLBACK);
        }
        let light = luminance(mean(pixels).unwrap_or(FALLBACK)) > 125.0;

        let mut sorted = reps.clone();
        sorted.sort_by(|a, b| luminance(*a).total_cmp(&luminance(*b)));
        let mut greys = [BLACK; 14];
        for (i, grey) in greys.iter_mut().enumerate() {
            let t = i as f64 / 13.0;
            let mut colour = spread(&sorted, t);
            colour = mix(colour, BLACK, (1.0 - t).powf(1.3) * 0.35);
            colour = mix(colour, WHITE, t.powf(1.3) * 0.35);
            *grey = colour;
        }
        // The ends keep a hint of the image's colour, so large flat areas are not pure black or
        // white.
        greys[1] = mix(greys[1], BLACK, 0.15);
        greys[12] = mix(greys[12], WHITE, 0.15);
        greys[0] = mix(greys[1], BLACK, 0.5);
        greys[13] = mix(greys[12], WHITE, 0.4);
        if light {
            greys.reverse();
        }

        Self {
            greys,
            accent: most_vivid(&reps),
            light,
        }
    }

    /// The token overrides of the palette: one per Compound token the theme sets.
    fn overrides(&self) -> Vec<TokenOverride> {
        let light = self.light;
        let accent = self.accent;
        let darken_or_lighten = |colour: Rgb, dark: f64, bright: f64| {
            if light {
                mix(colour, BLACK, dark)
            } else {
                mix(colour, WHITE, bright)
            }
        };
        let accent_hovered = darken_or_lighten(accent, 0.12, 0.15);
        let accent_pressed = if light {
            mix(accent, WHITE, 0.12)
        } else {
            mix(accent, BLACK, 0.15)
        };
        let accent_light = darken_or_lighten(accent, 0.2, 0.3);
        let accent_lighter = darken_or_lighten(accent, 0.35, 0.45);
        let react_selected = darken_or_lighten(accent, 0.22, 0.25);
        let react_selected_hovered = darken_or_lighten(accent, 0.18, 0.3);
        let react_selected_pressed = darken_or_lighten(accent, 0.28, 0.2);
        let on_accent = if luminance(accent) > 127.5 {
            [10.0, 10.0, 12.0]
        } else {
            [250.0, 250.0, 252.0]
        };

        let mut overrides = Vec::new();
        let mut set = |token: &str, value: String| {
            overrides.push(TokenOverride {
                token: format!("cpd-color-{token}"),
                value,
            });
        };
        for (i, grey) in self.greys.iter().enumerate() {
            set(&format!("gray-{}", 100 + i * 100), hex(*grey));
        }
        set("theme-bg", hex(self.greys[0]));

        set("bg-accent-rest", hex(accent));
        set("bg-accent-hovered", hex(accent_hovered));
        set("bg-accent-pressed", hex(accent_pressed));
        set("bg-accent-selected", rgba(accent, 0.3));
        set("text-action-accent", hex(accent_light));
        set("icon-accent-primary", hex(accent_light));
        set("border-accent-primary", hex(accent));

        // The selected reaction pills: Element styles them from the green scale.
        set("green-100", rgba(accent, 0.35));
        set("green-200", rgba(accent, 0.55));
        set("green-300", hex(react_selected));
        set("green-400", hex(react_selected_hovered));
        set("green-500", hex(accent));
        set("green-600", hex(accent));
        set("green-700", hex(react_selected_pressed));
        set("green-800", hex(accent));
        set("green-900", hex(react_selected_pressed));

        set("blue-900", hex(accent));
        set("blue-1100", hex(accent_lighter));

        // The mention highlight is the accent, faintly.
        let mention_alpha = if light {
            MENTION_ALPHA_LIGHT
        } else {
            MENTION_ALPHA_DARK
        };
        set("yellow-200", rgba(accent, mention_alpha));

        set("bg-action-primary-rest", hex(accent));
        set("bg-action-primary-hovered", hex(accent_hovered));
        set("bg-action-primary-pressed", hex(accent_pressed));
        let on_accent = hex(on_accent);
        set("text-action-primary", on_accent.clone());
        set("text-on-solid-primary", on_accent.clone());
        set("icon-on-solid-primary", on_accent);
        overrides
    }
}

/// The opaque pixels of a copy of the image, at most [`PALETTE_SIDE`] pixels on its longest side.
fn sample(rgba: &RgbaImage) -> Vec<[u8; 3]> {
    fit(rgba, PALETTE_SIDE)
        .pixels()
        .filter(|pixel| pixel[3] >= ALPHA_MIN)
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

/// The image, downscaled so its longest side is at most `side` pixels (never upscaled). The
/// colours are averaged premultiplied by their alpha, so a transparent pixel adds no colour, then
/// unpremultiplied.
fn fit(rgba: &RgbaImage, side: u32) -> Cow<'_, RgbaImage> {
    let (width, height) = rgba.dimensions();
    if width.max(height) <= side {
        return Cow::Borrowed(rgba);
    }
    let scale = f64::from(side) / f64::from(width.max(height));
    let scaled = |value: u32| (f64::from(value) * scale).round().max(1.0) as u32;
    let (new_width, new_height) = (scaled(width), scaled(height));
    let premultiplied = RgbaImage::from_fn(width, height, |x, y| {
        let pixel = rgba.get_pixel(x, y);
        let alpha = u32::from(pixel[3]);
        Rgba([
            premultiply(pixel[0], alpha),
            premultiply(pixel[1], alpha),
            premultiply(pixel[2], alpha),
            pixel[3],
        ])
    });
    let resized = imageops::resize(&premultiplied, new_width, new_height, FilterType::Triangle);
    Cow::Owned(RgbaImage::from_fn(new_width, new_height, |x, y| {
        let pixel = resized.get_pixel(x, y);
        let alpha = u32::from(pixel[3]);
        Rgba([
            unpremultiply(pixel[0], alpha),
            unpremultiply(pixel[1], alpha),
            unpremultiply(pixel[2], alpha),
            pixel[3],
        ])
    }))
}

/// A channel multiplied by its alpha (both from 0 to 255), rounded.
fn premultiply(value: u8, alpha: u32) -> u8 {
    ((u32::from(value) * alpha + 127) / 255) as u8
}

/// A premultiplied channel divided back by its alpha; 0 where the alpha is 0.
fn unpremultiply(value: u8, alpha: u32) -> u8 {
    if alpha == 0 {
        return 0;
    }
    ((u32::from(value) * 255 + alpha / 2) / alpha).min(255) as u8
}

/// The background of the image: at most [`BACKGROUND_SIDE`] pixels on its longest side, laid over
/// `backdrop` (the theme's background colour, so transparent areas take it), blurred when asked,
/// and encoded as JPEG.
fn background(rgba: &RgbaImage, backdrop: Rgb, blurred: bool) -> Result<ThemeImage, PrepareError> {
    let small = fit(rgba, BACKGROUND_SIDE);
    let flat = RgbImage::from_fn(small.width(), small.height(), |x, y| {
        let pixel = small.get_pixel(x, y);
        let alpha = f64::from(pixel[3]) / 255.0;
        let over = |index: usize| {
            channel(f64::from(pixel[index]) * alpha + backdrop[index] * (1.0 - alpha))
        };
        image::Rgb([over(0), over(1), over(2)])
    });
    let picture = if blurred {
        imageops::blur(&flat, BLUR_SIGMA)
    } else {
        flat
    };
    let bytes = encode_within(&picture, THEME_IMAGE_MAX_BYTES)?;
    Ok(ThemeImage {
        bytes: Arc::new(bytes),
        format: ThemeImageFormat::Jpeg,
    })
}

/// Encodes the picture as JPEG at [`BACKGROUND_QUALITY`]; if that is over `limit` bytes, at
/// [`BACKGROUND_QUALITY_RETRY`] once. Fails when even the retry is over the limit.
fn encode_within(picture: &RgbImage, limit: usize) -> Result<Vec<u8>, PrepareError> {
    let first = encode(picture, BACKGROUND_QUALITY)?;
    if first.len() <= limit {
        return Ok(first);
    }
    let retry = encode(picture, BACKGROUND_QUALITY_RETRY)?;
    if retry.len() <= limit {
        return Ok(retry);
    }
    Err(PrepareError::Encode)
}

/// The picture as JPEG at `quality`.
fn encode(picture: &RgbImage, quality: u8) -> Result<Vec<u8>, PrepareError> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality)
        .write_image(
            picture.as_raw(),
            picture.width(),
            picture.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|_| PrepareError::Encode)?;
    Ok(bytes)
}

/// Splits the pixels into up to `max` boxes, each averaged: the box with the widest channel is
/// cut at its median, until `max` boxes exist or no box has a range left.
fn median_cut(pixels: &[[u8; 3]], max: usize) -> Vec<Rgb> {
    if pixels.is_empty() {
        return Vec::new();
    }
    let mut boxes: Vec<Vec<[u8; 3]>> = vec![pixels.to_vec()];
    while boxes.len() < max {
        // The first box with the widest range.
        let mut split: Option<(usize, usize, u8)> = None;
        for (index, bx) in boxes.iter().enumerate() {
            let (range, channel) = channel_range(bx);
            if range > 0 && split.is_none_or(|(_, _, best)| range > best) {
                split = Some((index, channel, range));
            }
        }
        let Some((index, channel, _)) = split else {
            break;
        };
        let mut bx = std::mem::take(&mut boxes[index]);
        bx.sort_by_key(|pixel| pixel[channel]);
        let upper = bx.split_off(bx.len() >> 1);
        boxes[index] = bx;
        boxes.insert(index + 1, upper);
    }
    boxes.iter().filter_map(|bx| mean(bx)).collect()
}

/// The widest channel of a box: its range, and its index (red, green or blue).
fn channel_range(bx: &[[u8; 3]]) -> (u8, usize) {
    let mut low = [u8::MAX; 3];
    let mut high = [u8::MIN; 3];
    for pixel in bx {
        for (channel, value) in pixel.iter().enumerate() {
            low[channel] = low[channel].min(*value);
            high[channel] = high[channel].max(*value);
        }
    }
    let ranges = [
        high[0].saturating_sub(low[0]),
        high[1].saturating_sub(low[1]),
        high[2].saturating_sub(low[2]),
    ];
    let mut widest = 0;
    for channel in 1..3 {
        if ranges[channel] > ranges[widest] {
            widest = channel;
        }
    }
    (ranges[widest], widest)
}

/// The mean colour of the pixels, `None` for none.
fn mean(pixels: &[[u8; 3]]) -> Option<Rgb> {
    if pixels.is_empty() {
        return None;
    }
    let mut sum = [0.0; 3];
    for pixel in pixels {
        for (total, value) in sum.iter_mut().zip(pixel) {
            *total += f64::from(*value);
        }
    }
    let count = pixels.len() as f64;
    Some(sum.map(|total| total / count))
}

/// The colour at `t` (0 to 1) along the sorted colours: an even interpolation between the two
/// nearest of them.
fn spread(sorted: &[Rgb], t: f64) -> Rgb {
    let pos = t * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    mix(sorted[lo], sorted[hi], pos - lo as f64)
}

/// The colour with the highest vividness among `reps`; the first of them wins a tie.
fn most_vivid(reps: &[Rgb]) -> Rgb {
    let mut best: Option<(f64, Rgb)> = None;
    for &colour in reps {
        let score = vivid(colour);
        if best.is_none_or(|(top, _)| score > top) {
            best = Some((score, colour));
        }
    }
    best.map_or(FALLBACK, |(_, colour)| colour)
}

/// How vivid a colour is: its saturation, weighted toward the middle of the luminance.
fn vivid(colour: Rgb) -> f64 {
    let max = colour[0].max(colour[1]).max(colour[2]);
    let min = colour[0].min(colour[1]).min(colour[2]);
    if max == min {
        return 0.0;
    }
    let saturation = (max - min) / (255.0 - (max + min - 255.0).abs());
    let lum = (max + min) / 510.0;
    let lum_score = 1.0 - (lum - 0.5).abs() * 2.0;
    saturation * (0.55 + 0.45 * lum_score)
}

/// The luminance of a colour, from 0 to 255.
fn luminance(colour: Rgb) -> f64 {
    0.299 * colour[0] + 0.587 * colour[1] + 0.114 * colour[2]
}

/// The colour `t` (0 to 1) of the way from `a` to `b`.
fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The colour as `#rrggbb`.
fn hex(colour: Rgb) -> String {
    let [r, g, b] = colour.map(channel);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The colour as `rgba(r, g, b, alpha)`.
fn rgba(colour: Rgb, alpha: f64) -> String {
    let [r, g, b] = colour.map(channel);
    format!("rgba({r}, {g}, {b}, {alpha})")
}

/// A channel rounded and clamped to a byte.
fn channel(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{DynamicImage, ImageFormat, Rgba};

    use super::*;
    use crate::theme::custom::{parse_color, unknown_tokens};

    fn solid(width: u32, height: u32, pixel: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba(pixel))
    }

    fn png(image: &RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgba8(image.clone())
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("png");
        bytes
    }

    fn value(theme: &CustomTheme, token: &str) -> String {
        theme
            .overrides
            .iter()
            .find(|part| part.token == token)
            .map_or_else(|| panic!("{token} is not set"), |part| part.value.clone())
    }

    fn luma(theme: &CustomTheme, token: &str) -> f32 {
        let colour = parse_color(&value(theme, token)).expect("a colour");
        0.299 * colour.r + 0.587 * colour.g + 0.114 * colour.b
    }

    #[test]
    fn the_palette_sets_every_token_of_the_set() {
        let theme = palette_theme(&solid(8, 8, [200, 30, 30, 255]), "Red");
        // 14 greys, the theme background, 7 accent, 9 green, 2 blue, the mention highlight, 6
        // primary button tokens.
        assert_eq!(theme.overrides.len(), 40);
        assert!(
            unknown_tokens(&theme).is_empty(),
            "{:?}",
            unknown_tokens(&theme)
        );
        assert_eq!(theme.name, "Red");
        assert!(theme.background.is_none());
        assert!(!theme.glass && !theme.blurred_background);
    }

    #[test]
    fn a_dark_image_has_a_dark_surface_and_light_text() {
        let theme = palette_theme(&solid(8, 8, [200, 30, 30, 255]), "Red");
        assert_eq!(value(&theme, "cpd-color-bg-accent-rest"), "#c81e1e");
        // Luminance 81 is below the threshold: the text on the accent is light.
        assert_eq!(value(&theme, "cpd-color-text-action-primary"), "#fafafc");
        assert!(luma(&theme, "cpd-color-gray-100") < luma(&theme, "cpd-color-gray-1400"));
    }

    #[test]
    fn a_light_image_has_a_light_surface_and_dark_text() {
        let theme = palette_theme(&solid(8, 8, [250, 250, 240, 255]), "Paper");
        assert_eq!(value(&theme, "cpd-color-text-action-primary"), "#0a0a0c");
        // The greys are reversed: the first is the lightest.
        assert!(luma(&theme, "cpd-color-gray-100") > luma(&theme, "cpd-color-gray-1400"));
        assert_eq!(
            value(&theme, "cpd-color-theme-bg"),
            value(&theme, "cpd-color-gray-100")
        );
    }

    #[test]
    fn the_accent_is_the_most_vivid_colour() {
        // Half grey, half blue: the grey has no saturation, so the blue is the accent.
        let mut image = solid(8, 8, [128, 128, 128, 255]);
        for x in 4..8 {
            for y in 0..8 {
                image.put_pixel(x, y, Rgba([30, 60, 220, 255]));
            }
        }
        let theme = palette_theme(&image, "Split");
        assert_eq!(value(&theme, "cpd-color-bg-accent-rest"), "#1e3cdc");
        assert_eq!(value(&theme, "cpd-color-border-accent-primary"), "#1e3cdc");
        assert_eq!(value(&theme, "cpd-color-blue-900"), "#1e3cdc");
    }

    #[test]
    fn transparent_pixels_are_not_part_of_the_palette() {
        // The left half is almost transparent red: it must not show in the palette.
        let mut image = solid(8, 8, [255, 0, 0, 0]);
        for x in 4..8 {
            for y in 0..8 {
                image.put_pixel(x, y, Rgba([30, 60, 220, 255]));
            }
        }
        let theme = palette_theme(&image, "Blue");
        assert_eq!(value(&theme, "cpd-color-bg-accent-rest"), "#1e3cdc");
        assert!(
            theme
                .overrides
                .iter()
                .all(|part| !part.value.contains("#ff0000") && !part.value.contains("255, 0, 0")),
            "a transparent pixel reached the palette"
        );
    }

    #[test]
    fn an_image_with_no_opaque_pixel_uses_the_fallback_palette() {
        let theme = palette_theme(&solid(4, 4, [255, 0, 0, 0]), "Clear");
        assert_eq!(value(&theme, "cpd-color-bg-accent-rest"), "#24242e");
        assert_eq!(theme.overrides.len(), 40);
    }

    #[test]
    fn the_background_is_downscaled_and_encoded_as_jpeg() {
        let prepared =
            prepare(&png(&solid(3200, 800, [10, 90, 160, 255])), "Wide", false).expect("prepared");
        assert_eq!(prepared.background.format, ThemeImageFormat::Jpeg);
        assert_eq!(&prepared.background.bytes[..3], &[0xff, 0xd8, 0xff]);
        let decoded = image::load_from_memory(&prepared.background.bytes).expect("jpeg");
        assert_eq!((decoded.width(), decoded.height()), (1600, 400));
        assert_eq!(prepared.theme.name, "Wide");
    }

    #[test]
    fn a_blurred_background_is_smoother_than_the_sharp_one() {
        // Black and white squares of 8 pixels: the blur evens them out.
        let mut image = solid(400, 400, [0, 0, 0, 255]);
        for x in 0..400 {
            for y in 0..400 {
                if (x / 8 + y / 8) % 2 == 0 {
                    image.put_pixel(x, y, Rgba([255, 255, 255, 255]));
                }
            }
        }
        let spread = |blurred: bool| {
            let prepared = prepare(&png(&image), "Checks", blurred).expect("prepared");
            let decoded = image::load_from_memory(&prepared.background.bytes)
                .expect("jpeg")
                .to_luma8();
            let values = decoded.pixels().map(|pixel| pixel[0]);
            let high = values.clone().max().unwrap_or(0);
            let low = values.min().unwrap_or(0);
            i32::from(high) - i32::from(low)
        };
        assert!(spread(false) > 200, "the sharp squares keep their contrast");
        assert!(
            spread(true) < 100,
            "the blurred squares lose their contrast"
        );
    }

    #[test]
    fn bytes_that_are_not_an_image_are_refused() {
        let error = prepare(b"not an image at all", "Text", false).expect_err("refused");
        assert_eq!(error, PrepareError::Decode);
    }

    /// The CRC-32 of PNG chunks, bit by bit (no table: the test needs only one chunk).
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn a_png_declaring_a_huge_size_is_refused_before_decoding() {
        // A signature and an IHDR chunk declaring 50000 x 50000 RGBA pixels, and nothing else.
        let mut header = Vec::new();
        header.extend_from_slice(&50_000u32.to_be_bytes());
        header.extend_from_slice(&50_000u32.to_be_bytes());
        header.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut chunk = b"IHDR".to_vec();
        chunk.extend_from_slice(&header);
        let mut bytes = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
        bytes.extend_from_slice(&(header.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&chunk);
        bytes.extend_from_slice(&crc32(&chunk).to_be_bytes());

        let started = std::time::Instant::now();
        let error = prepare(&bytes, "Huge", false).expect_err("refused");
        assert_eq!(error, PrepareError::Decode);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "the refusal must not decode the picture"
        );
    }

    #[test]
    fn a_one_pixel_image_makes_a_theme() {
        let prepared = prepare(&png(&solid(1, 1, [200, 30, 30, 255])), "Dot", true).expect("ok");
        let decoded = image::load_from_memory(&prepared.background.bytes).expect("jpeg");
        assert_eq!((decoded.width(), decoded.height()), (1, 1));
        assert_eq!(
            value(&prepared.theme, "cpd-color-bg-accent-rest"),
            "#c81e1e"
        );
    }

    #[test]
    fn a_single_colour_image_takes_that_colour_as_its_accent() {
        let theme = palette_theme(&solid(64, 64, [30, 60, 220, 255]), "Flat");
        assert_eq!(value(&theme, "cpd-color-bg-accent-rest"), "#1e3cdc");
        assert_eq!(theme.overrides.len(), 40);
    }

    #[test]
    fn the_same_bytes_make_the_same_theme() {
        let bytes = png(&solid(300, 200, [90, 140, 60, 255]));
        let first = prepare(&bytes, "Same", true).expect("first");
        let second = prepare(&bytes, "Same", true).expect("second");
        assert_eq!(
            crate::theme::custom::to_json(&first.theme).expect("json"),
            crate::theme::custom::to_json(&second.theme).expect("json")
        );
        assert_eq!(first.background.bytes, second.background.bytes);
    }

    #[test]
    fn a_small_image_is_not_upscaled() {
        let prepared =
            prepare(&png(&solid(100, 50, [10, 10, 10, 255])), "Small", false).expect("prepared");
        let decoded = image::load_from_memory(&prepared.background.bytes).expect("jpeg");
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
    }

    #[test]
    fn a_prepared_theme_is_glass_and_a_palette_theme_is_not() {
        let prepared =
            prepare(&png(&solid(8, 8, [30, 60, 220, 255])), "Glass", false).expect("prepared");
        assert!(prepared.theme.glass);
        assert!(prepared.theme.background.is_none());
        let palette = palette_theme(&solid(8, 8, [30, 60, 220, 255]), "Palette");
        assert!(!palette.glass);
    }

    #[test]
    fn an_opaque_disc_on_transparent_black_keeps_its_colour() {
        // The edge of the disc is half transparent: averaged unpremultiplied it would darken.
        let disc = [200u8, 120, 60, 255];
        let mut image = solid(400, 400, [0, 0, 0, 0]);
        for x in 0..400i64 {
            for y in 0..400i64 {
                let (dx, dy) = (x - 200, y - 200);
                if dx * dx + dy * dy <= 120 * 120 {
                    image.put_pixel(x as u32, y as u32, Rgba(disc));
                }
            }
        }
        let sampled = sample(&image);
        assert!(!sampled.is_empty());
        for pixel in sampled {
            for (value, expected) in pixel.iter().zip(disc) {
                assert!(
                    i32::from(*value).abs_diff(i32::from(expected)) <= 6,
                    "a dark fringe reached the palette: {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn a_transparent_background_takes_the_theme_background_colour() {
        let prepared =
            prepare(&png(&solid(200, 200, [0, 0, 0, 0])), "Clear", false).expect("prepared");
        let decoded = image::load_from_memory(&prepared.background.bytes)
            .expect("jpeg")
            .to_rgb8();
        let expected = parse_color(&value(&prepared.theme, "cpd-color-theme-bg")).expect("colour");
        let pixel = decoded.get_pixel(100, 100);
        // The colour is read as channels from 0 to 1.
        for (channel, want) in [expected.r, expected.g, expected.b].into_iter().enumerate() {
            let want = want * 255.0;
            assert!(
                (f32::from(pixel[channel]) - want).abs() <= 3.0,
                "channel {channel}: {} against {want}",
                pixel[channel]
            );
        }
    }

    #[test]
    fn a_file_that_is_a_directory_is_not_read() {
        let directory = std::env::temp_dir();
        let error = prepare_file(&directory, false).expect_err("refused");
        assert_eq!(error, PrepareError::Read);
    }

    #[test]
    fn a_file_over_the_size_limit_is_refused_before_reading() {
        let path = std::env::temp_dir().join(format!(
            "lattice-image-too-large-{}.png",
            std::process::id()
        ));
        let file = std::fs::File::create(&path).expect("file");
        file.set_len(IMAGE_MAX_BYTES + 1).expect("sparse size");
        drop(file);
        let result = prepare_file(&path, false);
        let _ = std::fs::remove_file(&path);
        assert_eq!(result.expect_err("refused"), PrepareError::TooLarge);
    }

    #[test]
    fn the_encoder_retries_at_a_lower_quality_once() {
        // Pseudo-random noise: it is large as a JPEG, and a lower quality is strictly smaller.
        let mut state = 0x2545_f491u32;
        let picture = RgbImage::from_fn(256, 256, |_, _| {
            let mut channel = || {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            };
            image::Rgb([channel(), channel(), channel()])
        });
        let first = encode(&picture, BACKGROUND_QUALITY).expect("first");
        let retry = encode(&picture, BACKGROUND_QUALITY_RETRY).expect("retry");
        assert!(retry.len() < first.len(), "the retry must be smaller");
        let limit = (first.len() + retry.len()) / 2;
        assert_eq!(encode_within(&picture, limit).expect("retried"), retry);
        assert_eq!(
            encode_within(&picture, retry.len() - 1),
            Err(PrepareError::Encode)
        );
    }
}
