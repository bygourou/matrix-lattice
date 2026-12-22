//! Fixtures (plain data) of the media page (W5.10): a still PNG, an animated GIF written by hand
//! (the gallery has no image encoder), a picture that does not decode, a blurhash, and the
//! files and video of a message. No network.

use std::time::Duration;

/// Size of the pictures, in pixels. Declared by the event, so the frame is reserved from it.
pub const WIDTH: u32 = 160;
pub const HEIGHT: u32 = 120;

/// A blurhash of the still picture (the sample hash of the format, 4 by 3 components).
pub const BLURHASH: &str = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";

/// One picture of the page.
#[derive(Clone)]
pub struct Picture {
    /// Shown before the status of the picture, so the test and the reader know which it is.
    pub label: &'static str,
    /// The bytes, as the event would carry them after the download.
    pub bytes: Vec<u8>,
    /// Size declared by the event, in pixels.
    pub declared: Option<(u32, u32)>,
    /// The blurhash shown until the decode ends.
    pub placeholder: Option<&'static str>,
    /// Whether the bytes are decoded when the page is built. `false` keeps the picture loading.
    pub loaded: bool,
}

/// A video of the page: its thumbnail, and its duration when the event has it.
#[derive(Clone)]
pub struct Video {
    pub thumbnail: Picture,
    pub duration: Option<Duration>,
}

/// A file of the page.
#[derive(Clone)]
pub struct File {
    pub name: &'static str,
    pub size: Option<u64>,
}

/// What the page starts with.
#[derive(Clone)]
pub struct Scene {
    pub pictures: Vec<Picture>,
    pub video: Option<Video>,
    pub files: Vec<File>,
    /// Whether the animations are on screen at the start.
    pub visible: bool,
    /// Whether reduced motion is on at the start.
    pub reduce_motion: bool,
}

/// The scene of `fixture`. An unknown name gives `ready`.
pub fn scene(fixture: &str) -> Scene {
    match fixture {
        "placeholder" => pictures_scene(false, false),
        "failed" => Scene {
            pictures: vec![Picture {
                label: "broken",
                bytes: b"this is not a picture".to_vec(),
                declared: Some((WIDTH, HEIGHT)),
                placeholder: None,
                loaded: true,
            }],
            video: None,
            files: Vec::new(),
            visible: false,
            reduce_motion: false,
        },
        "file_tiles" => Scene {
            pictures: Vec::new(),
            video: None,
            files: vec![
                File {
                    name: "notes.txt",
                    size: Some(900),
                },
                File {
                    name: "holiday-photos-from-the-mountains.jpeg",
                    size: Some(3_400_000),
                },
                File {
                    name: "export.zip",
                    size: None,
                },
            ],
            visible: false,
            reduce_motion: false,
        },
        "video" => Scene {
            pictures: Vec::new(),
            video: Some(Video {
                thumbnail: Picture {
                    label: "thumbnail",
                    bytes: still_png(),
                    declared: Some((WIDTH, 90)),
                    placeholder: Some(BLURHASH),
                    loaded: true,
                },
                duration: Some(Duration::from_secs(75)),
            }),
            files: Vec::new(),
            visible: false,
            reduce_motion: false,
        },
        "reduce_motion" => pictures_scene(true, true),
        _ => pictures_scene(true, false),
    }
}

/// The still and the animated picture, loaded or not, visible or not, reduced or not.
fn pictures_scene(loaded: bool, reduce_motion: bool) -> Scene {
    Scene {
        pictures: vec![
            Picture {
                label: "still",
                bytes: still_png(),
                declared: Some((WIDTH, HEIGHT)),
                placeholder: Some(BLURHASH),
                loaded,
            },
            Picture {
                label: "animated",
                bytes: animated_gif(),
                declared: Some((WIDTH, HEIGHT)),
                placeholder: Some(BLURHASH),
                loaded,
            },
        ],
        video: None,
        files: Vec::new(),
        visible: true,
        reduce_motion,
    }
}

/// A PNG of a colour gradient, `WIDTH` by `HEIGHT`. Empty if the encoder fails, which makes the
/// picture fail to decode, as a broken file would.
pub fn still_png() -> Vec<u8> {
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let red = (x * 255 / WIDTH) as u8;
            let green = (y * 255 / HEIGHT) as u8;
            rgba.extend([red, green, 160, 255]);
        }
    }
    encode_png(WIDTH, HEIGHT, &rgba).unwrap_or_default()
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

/// The colours of the animated GIF, as RGB. Four entries, so the index fits in two bits.
const PALETTE: [[u8; 3]; 4] = [[200, 60, 20], [30, 140, 60], [40, 70, 200], [230, 200, 40]];

/// An animated GIF of three solid frames (one per colour of the palette but the last), 100 ms
/// each, `WIDTH` by `HEIGHT`.
pub fn animated_gif() -> Vec<u8> {
    gif(WIDTH as u16, HEIGHT as u16, &[0, 1, 2])
}

/// An APNG of two solid frames of `WIDTH` by `HEIGHT`, 100 ms each.
pub fn animated_apng() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if encoder.set_animated(2, 0).is_err() {
        return Vec::new();
    }
    let Ok(mut writer) = encoder.write_header() else {
        return Vec::new();
    };
    for colour in [[200, 60, 20, 255], [40, 70, 200, 255]] {
        let pixels = colour.repeat((WIDTH * HEIGHT) as usize);
        if writer.write_image_data(&pixels).is_err() {
            return Vec::new();
        }
    }
    let _ = writer.finish();
    out
}

/// A GIF of the given width and height, one solid frame per palette index in `frames`, 100 ms
/// each. Each pixel is written as `clear, index` in 3-bit codes: the LZW table never grows past
/// the first codes, so the code width stays at 3 bits and the writer needs no dictionary.
fn gif(width: u16, height: u16, frames: &[u8]) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    // Global colour table, four entries (2 bits of colour resolution, table size 2^(1+1)).
    out.extend([0x91, 0, 0]);
    for colour in PALETTE {
        out.extend(colour);
    }
    let pixels = usize::from(width) * usize::from(height);
    for &index in frames {
        // Graphic control: no disposal, 100 ms, no transparency.
        out.extend([0x21, 0xF9, 0x04, 0x00, 10, 0, 0, 0]);
        // Image descriptor: the whole canvas, no local table.
        out.push(0x2C);
        out.extend([0, 0, 0, 0]);
        out.extend(width.to_le_bytes());
        out.extend(height.to_le_bytes());
        out.push(0);
        let data = lzw_solid(index, pixels);
        // Minimum code size: two bits of colour.
        out.push(2);
        for block in data.chunks(255) {
            out.push(block.len() as u8);
            out.extend(block);
        }
        out.push(0);
    }
    out.push(0x3B);
    out
}

/// The LZW codes of `pixels` pixels of colour `index`: a clear code, then the index, 3 bits
/// each, then the end code.
fn lzw_solid(index: u8, pixels: usize) -> Vec<u8> {
    const CLEAR: u32 = 4;
    const END: u32 = 5;
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut count: u32 = 0;
    let mut push = |code: u32| {
        acc |= code << count;
        count += 3;
        while count >= 8 {
            out.push(acc as u8);
            acc >>= 8;
            count -= 8;
        }
    };
    for _ in 0..pixels {
        push(CLEAR);
        push(u32::from(index));
    }
    push(END);
    if count > 0 {
        out.push(acc as u8);
    }
    out
}
