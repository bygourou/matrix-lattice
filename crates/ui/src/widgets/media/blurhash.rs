//! Blurhash placeholder (W5.10): a small blur of a picture, drawn until the picture is decoded.
//!
//! The hash comes from the event as text. The blurhash crate checks it (its length, its
//! characters) before it writes a pixel, so a bad hash gives `None` and never a panic.

use iced::widget::image::Handle;

/// Side of the placeholder in pixels. Small on purpose: it is stretched over the frame, and a
/// blur has no detail to lose.
pub const SIDE: u32 = 32;

/// Longest hash the format allows: 9 by 9 components, 4 + 2 * 81 characters.
const MAX_HASH_LEN: usize = 166;

/// The placeholder of `hash`: a [`SIDE`] by [`SIDE`] RGBA image. `None` when `hash` is not a
/// blurhash.
pub fn placeholder(hash: &str) -> Option<Handle> {
    if hash.len() > MAX_HASH_LEN {
        return None;
    }
    let pixels = ::blurhash::decode(hash, SIDE, SIDE, 1.0).ok()?;
    Some(Handle::from_rgba(SIDE, SIDE, pixels))
}

/// The placeholder of `hash` at `width` by `height` pixels (each at least 1, at most
/// [`MAX_SIDE`]). Drawn one pixel per logical pixel of its frame: the software renderer of iced
/// (tiny-skia) places a stretched image at `(x / scale) as i32 * scale`, which for a 32 px image
/// in a 360 px frame is up to 11 px left of the frame. With a scale of 1 the error is under a
/// pixel. `None` when `hash` is not a blurhash.
pub fn placeholder_sized(hash: &str, width: f32, height: f32) -> Option<Handle> {
    if hash.len() > MAX_HASH_LEN {
        return None;
    }
    let side = |v: f32| (v.round() as u32).clamp(1, MAX_SIDE);
    let (width, height) = (side(width), side(height));
    let pixels = ::blurhash::decode(hash, width, height, 1.0).ok()?;
    Some(Handle::from_rgba(width, height, pixels))
}

/// Largest side of a sized placeholder, in pixels: the largest frame of the timeline (`MAX_FRAME`
/// of the room tiles, 360 px, under the 384 px cap). No frame is bigger, so nothing larger is
/// decoded.
const MAX_SIDE: u32 = 360;

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample hash of the blurhash format, 4 by 3 components.
    const SAMPLE: &str = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";

    #[test]
    fn a_valid_hash_gives_a_placeholder_of_the_side() {
        match placeholder(SAMPLE) {
            Some(Handle::Rgba { width, height, .. }) => {
                assert_eq!((width, height), (SIDE, SIDE));
            }
            other => panic!("no placeholder: {}", other.is_some()),
        }
    }

    #[test]
    fn a_sized_placeholder_has_the_size_of_the_frame() {
        let handle = placeholder_sized(SAMPLE, 360.4, 174.0).expect("valid hash");
        let Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = handle
        else {
            panic!("not rgba");
        };
        assert_eq!((width, height), (360, 174));
        assert_eq!(pixels.len(), 360 * 174 * 4);
        assert!(placeholder_sized("bad", 10.0, 10.0).is_none());
    }

    #[test]
    fn a_bad_hash_gives_none() {
        assert!(placeholder("").is_none());
        assert!(placeholder("LEH").is_none(), "too short");
        assert!(placeholder(&SAMPLE[..27]).is_none(), "one character short");
        assert!(
            placeholder("LEHV6nWB2yk8pyo0adR*.7kCMdn ").is_none(),
            "a space"
        );
        assert!(
            placeholder("LEHV6nWB2yk8pyo0adR*.7kCMdnéj").is_none(),
            "not ascii"
        );
        assert!(
            placeholder(&"L".repeat(MAX_HASH_LEN + 1)).is_none(),
            "too long"
        );
    }
}
