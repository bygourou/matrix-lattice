//! Fixtures of the composer page (W5.6a, W5.6b): the starting text, whether the composer takes
//! input, its format and its attachments, for each fixture. Plain data, no network.

use iced::widget::image::Handle;
use lattice_core::api::timeline::TextFormat;
use ui::widgets::composer::Attachment;

/// What the page starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The text in the composer when the page opens.
    pub text: String,
    /// Whether the composer takes input.
    pub enabled: bool,
    /// The format of the next sends.
    pub format: TextFormat,
    /// The attachments the composer starts with, oldest first. The thumbnail is the one
    /// decoded ahead of time: the gallery has no runtime to run the decode task, so a fixture
    /// that wants a thumbnail gives it here (`None` keeps the generic icon).
    pub attachments: Vec<(Attachment, Option<Handle>)>,
}

/// The starting state of the named fixture: `empty` (default), `draft`, `long`, `disabled`,
/// `multibyte`, `with_images` (an image with its thumbnail, a broken image and a file) and
/// `markdown_off` (plain text by default).
pub fn start(fixture: &str) -> Start {
    let (text, enabled) = match fixture {
        "draft" => (
            "Are we still on for lunch?\nI can do 12:30 if that works for you.".to_owned(),
            true,
        ),
        "long" => (
            (1..=14)
                .map(|n| {
                    format!("Line {n} of a long draft that wraps onto more than one row when the window is narrow.")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            true,
        ),
        "disabled" => (
            "Sending is paused while the connection is down.".to_owned(),
            false,
        ),
        "multibyte" => ("Héllo 👋 日本語 — ça marche ✓".to_owned(), true),
        "with_images" => ("Here are the photos from Saturday.".to_owned(), true),
        "markdown_off" => ("Plain *text* stays as typed.".to_owned(), true),
        _ => (String::new(), true),
    };
    let format = match fixture {
        "markdown_off" => TextFormat::Plain,
        _ => TextFormat::Markdown,
    };
    let attachments = match fixture {
        "with_images" => images(),
        _ => Vec::new(),
    };
    Start {
        text,
        enabled,
        format,
        attachments,
    }
}

/// An image with its thumbnail, an image that does not decode, and a file.
fn images() -> Vec<(Attachment, Option<Handle>)> {
    let mut out = Vec::new();
    if let Some(png) = gradient_png(320, 200) {
        let (width, height) = (96, 60);
        let thumbnail = Handle::from_rgba(width, height, gradient_rgba(width, height));
        out.push((
            Attachment::new("beach.png", "image/png", png),
            Some(thumbnail),
        ));
    }
    out.push((
        Attachment::new("broken.png", "image/png", b"not really a PNG".to_vec()),
        None,
    ));
    out.push((
        Attachment::new(
            "itinerary.pdf",
            "application/pdf",
            b"%PDF-1.4 fixture, not a document".to_vec(),
        ),
        None,
    ));
    out
}

/// The pixels of a `width` by `height` gradient, RGBA: a red and green gradient with a flat blue.
fn gradient_rgba(width: u32, height: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let red = x * 255 / width.max(1);
            let green = y * 255 / height.max(1);
            rgba.extend_from_slice(&[red as u8, green as u8, 128, 255]);
        }
    }
    rgba
}

/// A PNG of `width` by `height` pixels: the gradient of [`gradient_rgba`]. `None` if the
/// encoder fails.
fn gradient_png(width: u32, height: u32) -> Option<Vec<u8>> {
    let rgba = gradient_rgba(width, height);
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}
