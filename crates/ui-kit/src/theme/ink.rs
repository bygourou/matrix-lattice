//! The colours of the image editor's tools: drawn into a picture that is sent, so they are fixed
//! and do not follow the theme.

use iced::Color;

use crate::image_edit::Ink;

/// The colours offered, with the end of their translation key (`mod-image-editor-ink-…`). The first
/// is the one of a box that hides; [`PEN`] the one a pen starts with.
pub const INKS: [(&str, Ink); 7] = [
    ("black", Ink([0, 0, 0])),
    ("white", Ink([255, 255, 255])),
    ("red", Ink([224, 36, 36])),
    ("orange", Ink([245, 140, 20])),
    ("yellow", Ink([250, 210, 30])),
    ("green", Ink([24, 150, 80])),
    ("blue", Ink([30, 105, 225])),
];

/// The place in [`INKS`] of the colour the pen, the rectangle and the arrow start with.
pub const PEN: usize = 2;

/// An opaque colour from its channels.
pub fn opaque(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
}
