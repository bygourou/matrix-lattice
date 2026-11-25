//! Fixtures (plain data) of the lightbox page (W11, task F52): one picture, its header, and a
//! generated gradient standing for the decoded full file (the gallery has no image encoder). No
//! network.

use iced::widget::image::Handle;
use lattice_core::api::MxcUri;
use lattice_core::api::media::MediaRef;
use ui::widgets::media::lightbox::{Decoded, Picture, still};

use super::media::BLURHASH;

/// Size of the full picture, in pixels. Larger than the picture area of the page, so a zoomed
/// picture overflows it and can be panned.
pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 400;

/// The picture of the page: the full file of a message sent by "Ada", blurhash placeholder
/// included.
pub fn picture() -> Picture {
    Picture {
        source: MediaRef {
            uri: MxcUri::from("mxc://example.org/sunset"),
            source_json: "{}".to_owned(),
        },
        name: "sunset.png".to_owned(),
        sender: "Ada".to_owned(),
        timestamp_ms: 1_700_000_000_000,
        declared: Some((WIDTH, HEIGHT)),
        blurhash: Some(BLURHASH.to_owned()),
        preview: None,
        forward: None,
    }
}

/// The decoded full file: a gradient from red (left) to green (top), blue at a half.
pub fn decoded() -> Option<Decoded> {
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let red = (x * 255 / (WIDTH - 1)) as u8;
            let green = (y * 255 / (HEIGHT - 1)) as u8;
            pixels.extend_from_slice(&[red, green, 128, 255]);
        }
    }
    still(Handle::from_rgba(WIDTH, HEIGHT, pixels), (WIDTH, HEIGHT))
}
