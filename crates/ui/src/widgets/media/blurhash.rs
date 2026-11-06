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
