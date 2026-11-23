//! `--shot`: the page laid out at 800 px wide and drawn by the tiny-skia renderer, written
//! as a PNG (RGBA, 8 bits per channel, default compression) with the `png` crate.

use std::path::Path;

use anyhow::{Context as _, ensure};
use iced::advanced::renderer::{self, Headless};
use iced::{Size, mouse};
use ui::theme::{active, active_iced_theme};

use super::{Session, dump};
use crate::registry::PageView;

/// Width of every screenshot, in pixels (scale factor 1).
const WIDTH: u32 = 800;

/// Height used for the first layout pass, before the content height is known.
const FIRST_PASS_HEIGHT: f32 = 600.0;

/// Tallest screenshot, in pixels: longer pages are cut here, so the PNG stays bounded.
const MAX_HEIGHT: u32 = 2400;

/// Lays out `page` at 800 px wide, draws it, and writes it to `path` as a PNG.
pub fn shot(page: &dyn PageView, path: &Path) -> anyhow::Result<()> {
    let mut session = Session::new(Size::new(WIDTH as f32, FIRST_PASS_HEIGHT))?;
    write_shot(&mut session, page, path)
}

/// Like [`shot`], on `session`: the widget state the session holds (a selection made by a
/// script, a scroll offset) is drawn as it is.
pub(super) fn write_shot(
    session: &mut Session,
    page: &dyn PageView,
    path: &Path,
) -> anyhow::Result<()> {
    let (width, height, rgba) = pixels_in(session, page)?;
    let png = encode_png(width, height, &rgba)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, png).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Lays out `page` at 800 px wide and draws it with the active tokens: the width and height
/// in pixels, then the RGBA pixels (8 bits per channel, row-major). The canvas is cleared
/// with the active `bg_canvas_default`.
#[cfg(test)]
pub(crate) fn pixels(page: &dyn PageView) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let mut session = Session::new(Size::new(WIDTH as f32, FIRST_PASS_HEIGHT))?;
    pixels_in(&mut session, page)
}

/// [`pixels`] on `session`, whose widget state is kept.
fn pixels_in(session: &mut Session, page: &dyn PageView) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let theme = active_iced_theme();
    let palette = theme.palette();
    let canvas = active().colors.bg_canvas_default;
    let (width, height) = match super::window() {
        // `--size`: the exact window, like the real app's.
        Some(size) => (size.width.round() as u32, size.height.round() as u32),
        None => {
            session.size = Size::new(WIDTH as f32, FIRST_PASS_HEIGHT);
            // First pass: the page's content height, from its laid-out widgets.
            let mut ui = session.build(page.view());
            let nodes = dump::collect(&mut ui, &session.renderer);
            session.keep(ui);
            (WIDTH, content_height(&nodes))
        }
    };

    // Second pass: lay out and draw at the content height.
    session.size = Size::new(width as f32, height as f32);
    let mut ui = session.build(page.view());
    session.settle(&mut ui);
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
        .screenshot(Size::new(width, height), 1.0, canvas);
    ensure!(
        rgba.len() == width as usize * height as usize * 4,
        "screenshot is {} bytes, expected {width}x{height} RGBA",
        rgba.len()
    );
    Ok((width, height, rgba))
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
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().context("writing the PNG header")?;
    writer
        .write_image_data(rgba)
        .context("encoding the PNG pixels")?;
    writer.finish().context("finishing the PNG")?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use ui::theme::{Tokens, set_active};

    use crate::registry::PageView;

    use super::super::{ACTIVE_TOKENS, fake::Fake};
    use super::{encode_png, pixels, shot};
    use std::sync::PoisonError;

    #[test]
    fn shot_writes_png_with_800px_width() {
        let path = std::env::temp_dir().join(format!("gallery-shot-{}.png", std::process::id()));
        shot(&Fake { rows: 2 }, &path).expect("shot");
        let bytes = std::fs::read(&path).expect("png written");
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&bytes[12..16], b"IHDR");
        let reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .expect("png header decodes");
        assert_eq!(reader.info().width, 800);
        assert_eq!(reader.info().color_type, png::ColorType::Rgba);
        assert_eq!(reader.info().bit_depth, png::BitDepth::Eight);
    }

    /// A page with nothing on it: its corner pixel is the bare canvas.
    struct Blank;

    impl PageView for Blank {
        fn view(&self) -> iced::Element<'_, crate::registry::PageMsg> {
            iced::widget::column(Vec::new()).into()
        }
    }

    /// The top-left pixel of an empty page, drawn with the active tokens.
    fn corner_pixel() -> [u8; 4] {
        let (_, _, rgba) = pixels(&Blank).expect("blank page renders");
        [rgba[0], rgba[1], rgba[2], rgba[3]]
    }

    #[test]
    fn shot_background_follows_active_tokens() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        for tokens in [Tokens::default(), Tokens::dark()] {
            let expected = tokens.colors.bg_canvas_default.into_rgba8();
            set_active(tokens);
            let pixel = corner_pixel();
            for (got, want) in pixel.iter().zip(expected.iter()) {
                assert!(
                    got.abs_diff(*want) <= 1,
                    "corner {pixel:?} is not the canvas {expected:?}"
                );
            }
        }
        set_active(Tokens::default());
    }

    #[test]
    fn encode_png_round_trips_pixels() {
        let rgba = [
            255, 0, 0, 255, 0, 255, 0, 128, //
            0, 0, 255, 0, 10, 20, 30, 40,
        ];
        let bytes = encode_png(2, 2, &rgba).expect("encoded");
        let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
            .read_info()
            .expect("png header decodes");
        let mut buf = vec![0; reader.output_buffer_size().expect("frame size")];
        let info = reader.next_frame(&mut buf).expect("frame decodes");
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(&buf[..info.buffer_size()], &rgba);
    }
}
