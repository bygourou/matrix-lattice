//! The drive harness (W15, feature `drive`): what the app's `--drive` mode and the gallery share
//! with the UI. The widget-tree dump ([`dump`]) and the headless emulator ([`emulator`]) that
//! runs [`crate::app::application`]. [`iced_test`] is re-exported for the key and event types.

pub mod dump;
pub mod emulator;

pub use iced_test;

use iced::advanced::graphics::text::font_system;

use crate::theme::fonts;

/// Loads the bundled fonts into the global font system, as the windowed app does at start, so
/// the headless renderer measures and draws the same text. Call it before the emulator starts.
pub fn load_fonts() {
    if let Ok(mut system) = font_system().write() {
        for bytes in fonts::bundled() {
            system.load_font(bytes);
        }
    }
}

/// Encodes RGBA8 pixels as a PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, image::ImageError> {
    use image::ImageEncoder as _;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgba,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(png)
}
