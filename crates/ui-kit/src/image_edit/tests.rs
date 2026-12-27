//! The edits as they reach the file: every check reads the bytes that would be sent.

use std::io::Cursor;
use std::sync::Arc;

use iced::widget::image::Handle;
use iced::{Point, Rectangle, Size};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage,
};

use super::codec::{self, Preview, Refusal};
use super::*;
use crate::widgets::composer::Attachment;

const BLACK: Ink = Ink([0, 0, 0]);
const RED: Ink = Ink([224, 36, 36]);
/// The colour of what must be hidden: nothing else has it.
const SECRET: [u8; 3] = [255, 0, 255];
/// Put in the metadata of the files, to look for in what is sent.
const PRIVATE: &[u8] = b"PRIVATE-PLACE-48.85N";

fn area(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

/// A picture whose four corners and gradients tell every turn apart, with a secret in it.
fn scene(width: u32, height: u32, secret: Option<Rectangle>) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        let place = Point::new(x as f32 + 0.5, y as f32 + 0.5);
        if secret.is_some_and(|secret| secret.contains(place)) {
            return Rgb(SECRET);
        }
        let share = |at: u32, of: u32| u8::try_from(at * 200 / of).unwrap();
        Rgb([share(x, width), 220 - share(y, height), 40])
    })
}

fn png(image: impl Into<DynamicImage>) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    image.into().write_to(&mut data, ImageFormat::Png).unwrap();
    data.into_inner()
}

/// A JPEG segment.
fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend(u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    out.extend(payload);
    out
}

/// An Exif block: the orientation, then a thumbnail (a whole JPEG) and a place.
fn exif(orientation: u16, thumbnail: &[u8]) -> Vec<u8> {
    let mut out = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    out.extend(0x0112u16.to_le_bytes());
    out.extend(3u16.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(orientation.to_le_bytes());
    out.extend([0, 0]);
    out.extend(0u32.to_le_bytes());
    out.extend(thumbnail);
    out.extend(PRIVATE);
    out
}

/// A photo as a phone writes it: `upright` stored as `orientation` says, a thumbnail of the
/// original and a place in its Exif, and a comment.
fn photo(upright: &RgbImage, orientation: u16) -> Vec<u8> {
    let upright = DynamicImage::from(upright.clone());
    let stored = match orientation {
        1 => upright,
        2 => upright.fliph(),
        3 => upright.rotate180(),
        5 => upright.fliph().rotate270(),
        6 => upright.rotate270(),
        8 => upright.rotate90(),
        other => panic!("{other}"),
    };
    let encode = |image: &DynamicImage| {
        let mut data = Vec::new();
        image
            .write_with_encoder(JpegEncoder::new_with_quality(&mut data, 100))
            .unwrap();
        data
    };
    let full = encode(&stored);
    let small = encode(&stored.thumbnail(60, 60));
    let mut out = full[..2].to_vec();
    out.extend(segment(0xE1, &exif(orientation, &small)));
    out.extend(segment(0xFE, PRIVATE));
    out.extend(&full[2..]);
    out
}

fn attached(name: &str, data: Vec<u8>) -> Attachment {
    Attachment::new(name, "image/any", data)
}

fn cover(area: Rectangle) -> Arc<Mark> {
    Arc::new(Mark::Cover { area, ink: BLACK })
}

/// What is sent for `edit`, read back.
fn sent(original: &Attachment, edit: &Edit) -> (Attachment, RgbaImage) {
    let before = original.data.clone();
    let file = codec::render(original, edit).unwrap().attachment;
    assert_eq!(before, original.data, "the original is not changed");
    let image = image::load_from_memory(&file.data).unwrap().into_rgba8();
    (file, image)
}

fn has(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

/// How far a pixel is from the secret colour, on its nearest channel.
fn is_secret(pixel: &Rgba<u8>) -> bool {
    pixel.0[0] > 150 && pixel.0[2] > 150 && pixel.0[1] < 120
}

fn pixels_of(preview: &Preview) -> RgbaImage {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = &preview.handle
    else {
        panic!("a decoded picture");
    };
    RgbaImage::from_raw(*width, *height, pixels.to_vec()).unwrap()
}

#[test]
fn a_box_leaves_nothing_of_a_photo_in_the_file() {
    let secret = area(120.0, 60.0, 90.0, 30.0);
    for orientation in [1, 2, 3, 5, 6, 8] {
        let photo = photo(&scene(400, 240, Some(secret)), orientation);
        assert!(has(&photo, PRIVATE));
        let edit = Edit {
            marks: vec![cover(area(116.0, 56.0, 98.0, 38.0))],
            ..Edit::default()
        };
        let (file, image) = sent(&attached("holiday.jpg", photo), &edit);
        assert_eq!(image.dimensions(), (400, 240), "upright: {orientation}");
        assert!(!image.pixels().any(is_secret), "{orientation}");
        // Well inside, the box is black: JPEG blurs its edge only.
        for (x, y) in [(125, 65), (165, 75), (205, 88)] {
            assert!(image.get_pixel(x, y).0[..3].iter().all(|value| *value < 8));
        }
        assert!(!has(&file.data, PRIVATE) && !has(&file.data, b"Exif"));
        // One picture in the file: no thumbnail of the original.
        let starts = file.data.windows(3).filter(|at| *at == [0xFF, 0xD8, 0xFF]);
        assert_eq!(starts.count(), 1);
        assert_eq!(
            (file.name.as_str(), file.mime.as_str()),
            ("holiday.jpg", "image/jpeg")
        );
    }
}

#[test]
fn a_box_replaces_every_pixel_it_touches() {
    let image = scene(64, 48, Some(area(10.0, 10.0, 20.0, 8.0)));
    let edit = Edit {
        // Not on whole pixels: the ones it covers in part are hidden too.
        marks: vec![cover(area(10.4, 10.6, 19.3, 6.9))],
        ..Edit::default()
    };
    let (file, sent) = sent(&attached("a.png", png(image.clone())), &edit);
    assert_eq!(file.mime, "image/png");
    for (x, y, pixel) in sent.enumerate_pixels() {
        if (10..30).contains(&x) && (10..18).contains(&y) {
            assert_eq!(pixel.0, [0, 0, 0, 255], "{x},{y}");
        } else {
            assert_eq!(pixel.0[..3], image.get_pixel(x, y).0, "{x},{y}");
        }
    }
}

#[test]
fn the_metadata_of_a_png_is_not_sent() {
    let image = scene(40, 30, None);
    let mut data = Vec::new();
    let mut encoder = PngEncoder::new(&mut data);
    let exif = exif(1, b"");
    encoder.set_exif_metadata(exif[6..].to_vec()).unwrap();
    encoder
        .write_image(&image, 40, 30, image::ExtendedColorType::Rgb8)
        .unwrap();
    // After the end of the image, where a tool may leave the original.
    data.extend(PRIVATE);
    let edit = Edit {
        turn: Turn::default().right(),
        ..Edit::default()
    };
    let (file, _) = sent(&attached("a.png", data), &edit);
    assert!(!has(&file.data, PRIVATE) && !has(&file.data, b"eXIf"));
}

#[test]
fn what_is_shown_is_what_is_sent() {
    let turns = [
        Turn::default(),
        Turn::default().right(),
        Turn::default().left().flipped_across(),
        Turn::default().flipped_down(),
        Turn::default().right().right().flipped_across().left(),
    ];
    let marks = vec![
        cover(area(700.0, 500.0, 900.0, 120.0)),
        Arc::new(Mark::Pen {
            points: vec![
                Point::new(500.0, 400.0),
                Point::new(1500.0, 900.0),
                Point::new(1800.0, 450.0),
            ],
            width: 40.0,
            ink: RED,
        }),
        Arc::new(Mark::Arrow {
            from: Point::new(2000.0, 1400.0),
            to: Point::new(1200.0, 1100.0),
            width: 30.0,
            ink: RED,
        }),
        Arc::new(Mark::Outline {
            area: area(600.0, 1000.0, 400.0, 300.0),
            width: 24.0,
            ink: BLACK,
        }),
        Arc::new(Mark::Pixelate {
            area: area(1500.0, 700.0, 600.0, 400.0),
            block: 80.0,
        }),
    ];
    let photo = photo(&scene(2600, 1700, None), 6);
    let original = attached("p.jpg", photo);
    let opened = codec::open(&original.data).unwrap();
    assert_eq!(opened.size, Size::new(2600, 1700));
    for crop in [
        None,
        Some(area(400.0, 300.0, 1900.0, 1200.0)),
        Some(area(1300.0, 640.0, 500.0, 340.0)),
    ] {
        for turn in turns {
            let edit = Edit {
                crop,
                turn,
                marks: marks.clone(),
            };
            let shown = pixels_of(&codec::preview(&opened, &original.data, &edit, false).unwrap());
            let (_, file) = sent(&original, &edit);
            let ratio = |image: &RgbaImage| image.width() as f32 / image.height() as f32;
            assert!((ratio(&shown) - ratio(&file)).abs() < 0.01);
            let small = |image: &RgbaImage| image::imageops::thumbnail(image, 120, 80);
            let (shown, file) = (small(&shown), small(&file));
            let far = shown
                .pixels()
                .zip(file.pixels())
                .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 24))
                .count();
            // The edges of the marks may fall on the next pixel of so small a copy.
            assert!(far < 60, "{far} of 9600 pixels differ: {crop:?} {turn:?}");
        }
    }
}

#[test]
fn a_deep_crop_is_shown_with_the_detail_that_is_sent() {
    let image = scene(4000, 3000, None);
    let original = attached("a.png", png(image));
    let opened = codec::open(&original.data).unwrap();
    let edit = Edit {
        crop: Some(area(1000.0, 1000.0, 600.0, 300.0)),
        marks: vec![cover(area(1100.0, 1100.0, 50.0, 50.0))],
        ..Edit::default()
    };
    let shown = pixels_of(&codec::preview(&opened, &original.data, &edit, false).unwrap());
    let (_, file) = sent(&original, &edit);
    assert_eq!(shown, file);
    // The crop tool shows the picture around.
    let whole = codec::preview(&opened, &original.data, &edit, true).unwrap();
    assert_eq!(whole.region, opened.bounds());
}

#[test]
fn a_box_is_never_shown_larger_than_it_is() {
    let original = attached("a.png", png(scene(5000, 2500, None)));
    let opened = codec::open(&original.data).unwrap();
    for step in 0..40u16 {
        let at = 900.0 + f32::from(step) * 1.37;
        let area = opened.snapped_out(area(at, at, 203.3, 41.7));
        let edit = Edit {
            marks: vec![cover(area)],
            ..Edit::default()
        };
        let shown = pixels_of(&codec::preview(&opened, &original.data, &edit, false).unwrap());
        let (_, file) = sent(&original, &edit);
        for (x, y, pixel) in shown.enumerate_pixels() {
            if pixel.0 == [0, 0, 0, 255] {
                let place = |at: u32, of: u32, to: u32| (at * to + to / 2) / of;
                let (x, y) = (
                    place(x, shown.width(), 5000),
                    place(y, shown.height(), 2500),
                );
                assert_eq!(file.get_pixel(x, y).0, [0, 0, 0, 255], "{x},{y}");
            }
        }
    }
}

#[test]
fn turns_move_points_as_they_move_pixels() {
    let size = Size::new(30.0, 20.0);
    let spot = (4u32, 3u32);
    let mut image = RgbImage::new(30, 20);
    image.put_pixel(spot.0, spot.1, Rgb([255; 3]));
    let original = attached("a.png", png(image));
    let mut turn = Turn::default();
    for step in 0..24 {
        turn = match step % 3 {
            0 => turn.right(),
            1 => turn.flipped_across(),
            _ => turn.flipped_down(),
        };
        let edit = Edit {
            turn,
            ..Edit::default()
        };
        let image = if edit.is_empty() {
            continue;
        } else {
            sent(&original, &edit).1
        };
        let point = Point::new(spot.0 as f32 + 0.5, spot.1 as f32 + 0.5);
        let at = turn.apply(point, size);
        assert_eq!(
            image.get_pixel(at.x as u32, at.y as u32).0[0],
            255,
            "{turn:?}"
        );
        assert_eq!(turn.undo(at, size), point, "{turn:?}");
    }
    // What the buttons say: from any turn, on what is shown.
    let turn = Turn::default().right().flipped_across();
    let corner = turn.apply(Point::new(0.0, 0.0), size);
    let before = Turn::default().right().apply(Point::new(0.0, 0.0), size);
    assert_eq!(corner, Point::new(20.0 - before.x, before.y));
}

#[test]
fn pixelated_squares_are_flat_and_do_not_bring_back_what_a_box_hid() {
    let secret = area(100.0, 100.0, 60.0, 60.0);
    let image = scene(480, 300, Some(secret));
    let original = attached("a.png", png(image));
    let pixelate = |area| Arc::new(Mark::Pixelate { area, block: 30.0 });
    let edit = Edit {
        marks: vec![pixelate(area(90.0, 90.0, 150.0, 90.0))],
        ..Edit::default()
    };
    let (_, once) = sent(&original, &edit);
    for left in (90..240).step_by(30) {
        for top in (90..180).step_by(30) {
            let first = once.get_pixel(left, top);
            for (x, y) in [(29, 0), (0, 29), (15, 15), (29, 29)] {
                assert_eq!(once.get_pixel(left + x, top + y), first);
            }
        }
    }
    let edit = Edit {
        marks: vec![cover(secret), pixelate(area(90.0, 90.0, 150.0, 90.0))],
        ..Edit::default()
    };
    let (_, image) = sent(&original, &edit);
    // The square inside the box is the box: the picture under it is gone.
    assert_eq!(image.get_pixel(125, 125).0, [0, 0, 0, 255]);
}

#[test]
fn a_transparent_picture_stays_transparent() {
    let mut image = RgbaImage::from_pixel(60, 40, Rgba([10, 200, 30, 0]));
    for x in 0..30 {
        for y in 0..40 {
            image.put_pixel(x, y, Rgba([10, 200, 30, 128]));
        }
    }
    let edit = Edit {
        marks: vec![
            cover(area(20.0, 10.0, 20.0, 10.0)),
            Arc::new(Mark::Pen {
                points: vec![Point::new(50.0, 30.0)],
                width: 6.0,
                ink: RED,
            }),
        ],
        ..Edit::default()
    };
    let (file, sent) = sent(&attached("a.png", png(image)), &edit);
    assert_eq!(file.mime, "image/png");
    assert_eq!(sent.get_pixel(5, 5).0, [10, 200, 30, 128]);
    // Nothing is left of a colour that was erased by making it transparent.
    assert_eq!(sent.get_pixel(55, 5).0, [0, 0, 0, 0]);
    assert_eq!(sent.get_pixel(35, 15).0, [0, 0, 0, 255]);
    assert_eq!(sent.get_pixel(50, 30).0, [224, 36, 36, 255]);
}

/// A profile that names its colour space, as a real one does.
fn profile(space: &[u8; 4]) -> Vec<u8> {
    let mut profile = vec![0; 128];
    profile[16..20].copy_from_slice(space);
    profile
}

#[test]
fn the_colour_profile_stays_when_it_still_fits() {
    for (space, stays) in [(b"RGB ", true), (b"GRAY", false)] {
        let image = scene(40, 30, None);
        let mut data = Vec::new();
        let mut encoder = PngEncoder::new(&mut data);
        encoder.set_icc_profile(profile(space)).unwrap();
        encoder
            .write_image(&image, 40, 30, image::ExtendedColorType::Rgb8)
            .unwrap();
        let edit = Edit {
            crop: Some(area(0.0, 0.0, 20.0, 20.0)),
            ..Edit::default()
        };
        let (file, _) = sent(&attached("a.png", data), &edit);
        let mut decoder =
            image::codecs::png::PngDecoder::new(Cursor::new(file.data.as_slice())).unwrap();
        let kept = decoder.icc_profile().unwrap();
        assert_eq!(kept, stays.then(|| profile(space)));
    }
}

#[test]
fn a_webp_becomes_a_png_when_it_was_exact() {
    let image = scene(40, 30, None);
    let mut data = Vec::new();
    WebPEncoder::new_lossless(&mut data)
        .write_image(&image, 40, 30, image::ExtendedColorType::Rgb8)
        .unwrap();
    assert!(codec::is_editable(&data));
    let edit = Edit {
        turn: Turn::default().right(),
        ..Edit::default()
    };
    let (file, sent) = sent(&attached("shot.webp", data), &edit);
    assert_eq!(
        (file.name.as_str(), file.mime.as_str()),
        ("shot.png", "image/png")
    );
    assert_eq!(sent.dimensions(), (30, 40));
}

#[test]
fn a_sixteen_bit_grey_picture_can_be_edited() {
    let grey = image::ImageBuffer::from_pixel(30, 20, image::Luma([40_000u16]));
    let original = attached("scan.png", png(DynamicImage::ImageLuma16(grey)));
    let edit = Edit {
        marks: vec![cover(area(0.0, 0.0, 10.0, 10.0))],
        ..Edit::default()
    };
    let (_, sent) = sent(&original, &edit);
    assert_eq!(sent.get_pixel(5, 5).0, [0, 0, 0, 255]);
    assert_eq!(sent.get_pixel(20, 15).0[0], 156);
}

/// A PNG chunk. The checksum is wrong: these files are only looked at.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    out.extend([0; 4]);
    out
}

#[test]
fn what_moves_is_not_offered() {
    let still = png(scene(8, 8, None));
    assert!(codec::is_editable(&still));
    // The animation chunk goes right after the header of the picture.
    let mut moving = still[..33].to_vec();
    moving.extend(chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    moving.extend(&still[33..]);
    assert!(!codec::is_editable(&moving));
    assert!(!codec::is_editable(b"GIF89a\x01\0\x01\0\0\0\0"));
    assert!(!codec::is_editable(b"not a picture"));
    assert!(!codec::is_editable(&still[..20]));
    let webp = |flags: u8| {
        let mut data = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".to_vec();
        data.extend([flags, 0, 0, 0]);
        data
    };
    assert!(codec::is_editable(&webp(0)));
    assert!(!codec::is_editable(&webp(2)));
}

#[test]
fn a_picture_too_large_or_broken_is_refused() {
    let broken = b"\x89PNG\r\n\x1a\nnothing more".to_vec();
    assert_eq!(codec::open(&broken).unwrap_err(), Refusal::Damaged);
    // 8000 by 6000, one bit per pixel: a small file, 48 megapixels.
    let mut data = Vec::new();
    PngEncoder::new(&mut data)
        .write_image(
            &vec![0; 8000 * 6000],
            8000,
            6000,
            image::ExtendedColorType::L8,
        )
        .unwrap();
    assert_eq!(codec::open(&data).unwrap_err(), Refusal::TooLarge);
    let edit = Edit {
        turn: Turn::default().right(),
        ..Edit::default()
    };
    assert_eq!(
        codec::render(&attached("a.png", data), &edit).unwrap_err(),
        Refusal::TooLarge
    );
}

#[test]
fn nothing_private_is_in_the_debug_text() {
    let original = attached("salary-2026.png", png(scene(8, 8, None)));
    let opened = codec::open(&original.data).unwrap();
    let edit = Edit {
        marks: vec![Arc::new(Mark::Pen {
            points: vec![Point::new(1.5, 2.5)],
            width: 1.0,
            ink: RED,
        })],
        ..Edit::default()
    };
    let rendered = codec::render(&original, &edit).unwrap();
    let text = format!("{original:?} {opened:?} {edit:?} {rendered:?}");
    assert!(!text.contains("salary") && !text.contains("2.5"), "{text}");
    assert!(text.len() < 600, "{text}");
}

#[test]
fn places_outside_the_picture_draw_nothing_and_do_not_panic() {
    let image = scene(20, 20, None);
    let ink = RED;
    let far = Point::new(-500.0, 900.0);
    let marks = [
        Mark::Cover {
            area: area(-50.0, -50.0, 20.0, 20.0),
            ink,
        },
        Mark::Pixelate {
            area: area(100.0, 100.0, 10.0, 10.0),
            block: 0.0,
        },
        Mark::Pen {
            points: vec![],
            width: 5.0,
            ink,
        },
        Mark::Arrow {
            from: far,
            to: far,
            width: 5.0,
            ink,
        },
    ];
    let edit = Edit {
        marks: marks.into_iter().map(Arc::new).collect(),
        ..Edit::default()
    };
    let (_, sent) = sent(&attached("a.png", png(image.clone())), &edit);
    assert_eq!(DynamicImage::from(sent).into_rgb8(), image);
}
