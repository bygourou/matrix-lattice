//! `--shot`: the page laid out at 800 px wide and drawn by the tiny-skia renderer, written
//! as a PNG. The PNG encoder is hand-written (stored deflate blocks, no compression): iced
//! does not re-export the `image` crate, and the gallery only needs a readable file.

use std::path::Path;

use anyhow::{Context as _, ensure};
use iced::advanced::renderer::{self, Headless};
use iced::{Size, Theme, mouse};

use super::{Session, dump};
use crate::registry::PageView;

/// Width of every screenshot, in pixels (scale factor 1).
const WIDTH: u32 = 800;

/// Height used for the first layout pass, before the content height is known.
const FIRST_PASS_HEIGHT: f32 = 600.0;

/// Tallest screenshot, in pixels: longer pages are cut here, so the PNG stays bounded.
const MAX_HEIGHT: u32 = 2400;

/// Lays out `page` at 800 px wide, draws it, and writes it to `path` as a PNG.
pub fn shot(page: &dyn PageView, path: &Path, dark: bool) -> anyhow::Result<()> {
    let (width, height, rgba) = pixels(page, dark)?;
    let png = encode_png(width, height, &rgba);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, png).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Lays out `page` at 800 px wide and draws it: the width and height in pixels, then the
/// RGBA pixels (8 bits per channel, row-major).
pub(crate) fn pixels(page: &dyn PageView, dark: bool) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    let palette = theme.palette();
    let mut session = Session::new(Size::new(WIDTH as f32, FIRST_PASS_HEIGHT))?;

    // First pass: the page's content height, from its laid-out widgets.
    let height = {
        let mut ui = session.build(page.view());
        let nodes = dump::collect(&mut ui, &session.renderer);
        session.keep(ui);
        content_height(&nodes)
    };

    // Second pass: lay out and draw at the content height.
    session.size = Size::new(WIDTH as f32, height as f32);
    let mut ui = session.build(page.view());
    let style = renderer::Style {
        text_color: palette.text,
    };
    ui.draw(
        &mut session.renderer,
        &theme,
        &style,
        mouse::Cursor::Unavailable,
    );
    let rgba = session
        .renderer
        .screenshot(Size::new(WIDTH, height), 1.0, palette.background);
    ensure!(
        rgba.len() == WIDTH as usize * height as usize * 4,
        "screenshot is {} bytes, expected {WIDTH}x{height} RGBA",
        rgba.len()
    );
    Ok((WIDTH, height, rgba))
}

/// The bottom of the lowest laid-out widget, in whole pixels (at least 1). The root is
/// skipped: a `Fill` root always reports the viewport height.
fn content_height(nodes: &[dump::Node]) -> u32 {
    let bottom = nodes
        .iter()
        .filter(|node| node.depth > 0)
        .map(|node| node.bounds.y + node.bounds.height)
        .fold(0.0_f32, f32::max);
    (bottom.ceil() as u32).clamp(1, MAX_HEIGHT)
}

/// A PNG of `rgba` (8 bits per channel, row-major, `width * height * 4` bytes).
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_len = width as usize * 4;
    // Each scanline starts with its filter type (0 = none).
    let mut raw = Vec::with_capacity((row_len + 1) * height as usize);
    for row in rgba.chunks(row_len).take(height as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // Bit depth 8, colour type 6 (RGBA), compression 0, filter 0, no interlace.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);

    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    chunk(&mut png, b"IEND", &[]);
    png
}

/// Appends one PNG chunk: length, type, data, CRC of type and data.
fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32(&png[start..]);
    png.extend_from_slice(&crc.to_be_bytes());
}

/// A zlib stream made of stored (uncompressed) deflate blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 65_535;
    let blocks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(MAX_BLOCK).collect()
    };
    let mut out = vec![0x78, 0x01];
    let last = blocks.len() - 1;
    for (index, block) in blocks.iter().enumerate() {
        let len = block.len() as u16;
        out.push(u8::from(index == last));
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// CRC-32 (IEEE, as used by PNG chunks).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Adler-32, the zlib checksum.
fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::super::fake::Fake;
    use super::{adler32, crc32, shot};

    #[test]
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn shot_writes_png_with_800px_width() {
        let path = std::env::temp_dir().join(format!("gallery-shot-{}.png", std::process::id()));
        shot(&Fake { rows: 2 }, &path, false).expect("shot");
        let bytes = std::fs::read(&path).expect("png written");
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&bytes[12..16], b"IHDR");
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        assert_eq!(width, 800);
    }
}
