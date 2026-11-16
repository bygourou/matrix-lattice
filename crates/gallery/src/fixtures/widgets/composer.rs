//! Fixtures of the composer page (W5.6a, W5.6b): the starting text, whether the composer takes
//! input, its format and its attachments, for each fixture. Plain data, no network.

use std::ops::Range;

use iced::widget::image::Handle;
use lattice_core::api::timeline::TextFormat;
use ui::widgets::composer::{Attachment, Decoration, Severity, Stroke};

/// What the page starts with.
#[derive(Debug, Clone, PartialEq)]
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
    /// The decorations the composer starts with, per source, in the order they are set.
    pub decorations: Vec<(&'static str, Vec<Decoration>)>,
}

/// The starting state of the named fixture: `empty` (default), `draft`, `long`, `disabled`,
/// `multibyte`, `with_images` (an image with its thumbnail, a broken image and a file),
/// `markdown_off` (plain text by default), `decorated` (a misspelling, a warning and a hint,
/// on the first lines) and `decorated_scrolled` (the long text, scrolled to its end, with marks
/// above and below the visible lines).
pub fn start(fixture: &str) -> Start {
    let (text, enabled) = match fixture {
        "draft" => (
            "Are we still on for lunch?\nI can do 12:30 if that works for you.".to_owned(),
            true,
        ),
        "long" | "decorated_scrolled" => (long_text(), true),
        "decorated" => (
            "Teh quick brown fox jumps over the lazy dog.\nThis sentnce has a typo and a warning."
                .to_owned(),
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
    let decorations = match fixture {
        "decorated" => marks(&text, &["Teh", "sentnce"], &["lazy"], &["fox"], &["brown"]),
        "decorated_scrolled" => marks(&text, &["Line 2 "], &["Line 13 "], &["Line 14"], &[]),
        _ => Vec::new(),
    };
    Start {
        text,
        enabled,
        format,
        attachments,
        decorations,
    }
}

/// The long draft: fourteen numbered lines that wrap in a narrow window.
fn long_text() -> String {
    (1..=14)
        .map(|n| {
            format!("Line {n} of a long draft that wraps onto more than one row when the window is narrow.")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The marks of a fixture: each word of `spelling` is a misspelling (red squiggle), of
/// `grammar` a warning (solid amber line), of `style` a hint (solid accent line) and of `pills`
/// a mention pill (filled chip). A word
/// that is not in `text` gives an empty range, which the composer refuses, so the fixture
/// tests catch it.
fn marks(
    text: &str,
    spelling: &[&str],
    grammar: &[&str],
    style: &[&str],
    pills: &[&str],
) -> Vec<(&'static str, Vec<Decoration>)> {
    let groups = [
        ("spelling", spelling, Severity::Error, Stroke::Squiggly),
        ("grammar", grammar, Severity::Warning, Stroke::Solid),
        ("style", style, Severity::Info, Stroke::Solid),
        ("pills", pills, Severity::Info, Stroke::Chip),
    ];
    let mut next_id = 0;
    groups
        .into_iter()
        .map(|(source, words, severity, stroke)| {
            let items: Vec<Decoration> = words
                .iter()
                .map(|word| {
                    next_id += 1;
                    Decoration {
                        id: next_id,
                        range: span(text, word),
                        severity,
                        stroke,
                        tooltip: None,
                    }
                })
                .collect();
            (source, items)
        })
        .collect()
}

/// The byte range of the first `word` in `text`, or an empty range when it is missing.
fn span(text: &str, word: &str) -> Range<usize> {
    text.find(word)
        .map_or(0..0, |start| start..start + word.len())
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
