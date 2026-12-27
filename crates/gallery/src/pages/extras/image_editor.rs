//! Gallery page of the Image editor mod: its settings and the editor over the whole window.

use std::sync::Arc;

use core_api::extras::{ImageEditorCmd, ImageEditorEvt, ImageEditorSettings, ModCmd};
use core_api::{Event, ExtrasCmd, FeatureId};
use iced::{Point, Rectangle, Size, Vector};
use ui::image_edit::{Edit, Ink, Mark, Turn};
use ui::screens::extras::mods::image_editor::{Message, ToolKind};
use ui::screens::extras::mods::{Page as ModPage, image_editor};
use ui::widgets::composer::{Attachment, EditSource};
use ui::widgets::image_surface;

use super::fake_core::{FakeExtrasCore, refused};
use crate::registry::{Page, PageView};

/// Size of the picture edited: a screenshot of a chat.
const SHOT: (u32, u32) = (960, 600);

/// The page, with fixtures `default`, `loading` (the core does not answer), `error` (the core
/// refuses a change), and the editor open on a picture: `editor` (a name is hidden),
/// `editor_pixelate`, `editor_draw` (an arrow, a rectangle and a stroke), `editor_crop` (cropped and
/// turned), `editor_ask` (Escape with changes) and `editor_damaged` (a file that does not open).
pub fn page() -> Page {
    Page {
        name: "extras_image_editor",
        fixtures: &[
            "default",
            "loading",
            "error",
            "editor",
            "editor_pixelate",
            "editor_draw",
            "editor_crop",
            "editor_ask",
            "editor_damaged",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut stored = ImageEditorSettings::default();
    let (answers, refuses) = (fixture != "loading", fixture == "error");
    let mut page = FakeExtrasCore::new([FeatureId::ImageEditor], move |command| {
        let ExtrasCmd::Mod(ModCmd::ImageEditor(command)) = command else {
            return None;
        };
        answers.then(|| answer(command, &mut stored, refuses))
    });
    page.open(ModPage::ImageEditor);
    if fixture == "error" {
        page.apply(image_editor::Message::OpenOnPaste(true));
    }
    if fixture.starts_with("editor") {
        edit(&mut page, fixture);
    }
    Box::new(page)
}

/// Opens the editor in the state of `fixture`.
fn edit(page: &mut FakeExtrasCore, fixture: &str) {
    let area = |x, y, width, height| Rectangle::new(Point::new(x, y), Size::new(width, height));
    let ink = Ink([224, 36, 36]);
    let mut edit = Edit::default();
    let data = match fixture {
        "editor_damaged" => b"not a picture".to_vec(),
        _ => screenshot(),
    };
    if fixture == "editor_crop" {
        edit.crop = Some(area(60.0, 40.0, 700.0, 420.0));
        edit.turn = Turn::default().right();
    }
    let source = EditSource {
        original: Attachment::new("screenshot.png", "image/png", data),
        edit: Arc::new(edit),
    };
    page.state_mut().image_editor_mut().open_now(source);
    let mut draw = |tool, marks: Vec<Mark>| {
        page.apply(Message::Tool(tool));
        for mark in marks {
            page.apply(Message::Surface(image_surface::Event::Drawn(mark)));
        }
    };
    let name = area(110.0, 128.0, 190.0, 26.0);
    match fixture {
        "editor" | "editor_ask" => draw(
            ToolKind::Cover,
            vec![Mark::Cover {
                area: name,
                ink: Ink([0, 0, 0]),
            }],
        ),
        "editor_pixelate" => draw(
            ToolKind::Pixelate,
            vec![Mark::Pixelate {
                area: name,
                block: 0.0,
            }],
        ),
        "editor_draw" => draw(
            ToolKind::Arrow,
            vec![
                Mark::Outline {
                    area: area(90.0, 220.0, 520.0, 90.0),
                    width: 5.0,
                    ink,
                },
                Mark::Arrow {
                    from: Point::new(800.0, 420.0),
                    to: Point::new(625.0, 290.0),
                    width: 5.0,
                    ink,
                },
                Mark::Pen {
                    points: (0u8..60)
                        .map(|step| {
                            let at = f32::from(step);
                            Point::new(640.0, 470.0)
                                + Vector::new(at * 4.0, (at / 4.0).sin() * 24.0)
                        })
                        .collect(),
                    width: 5.0,
                    ink,
                },
            ],
        ),
        "editor_crop" => draw(ToolKind::Crop, Vec::new()),
        _ => {}
    }
    if fixture == "editor_ask" {
        page.apply(Message::Leave);
    }
}

/// A picture that looks like a screenshot of a chat, as a PNG.
fn screenshot() -> Vec<u8> {
    let (width, height) = SHOT;
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (line, down) = (y / 100, y % 100);
            let name = down > 30 && down < 52 && (110..300).contains(&x) && x % 13 < 9;
            let body = down > 62 && down < 78 && (110..400 + line * 70).contains(&x) && x % 9 < 6;
            let (dx, dy) = (x.abs_diff(70), down.abs_diff(52));
            pixels.extend(if dx * dx + dy * dy < 26 * 26 {
                [90, 120, 210]
            } else if name {
                [40, 40, 60]
            } else if body {
                [130, 130, 145]
            } else {
                [244, 245, 248]
            });
        }
    }
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels));
    debug_assert!(written.is_ok());
    data
}

/// Answers one command the way the core would.
fn answer(command: ImageEditorCmd, stored: &mut ImageEditorSettings, refuses: bool) -> Event {
    let request = match command {
        ImageEditorCmd::GetSettings { request } => request,
        ImageEditorCmd::SetSettings { request, .. } if refuses => return refused(request),
        ImageEditorCmd::SetSettings { request, settings } => {
            *stored = settings;
            request
        }
    };
    ImageEditorEvt::Settings {
        request: Some(request),
        settings: stored.clone(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn each_fixture_shows_its_state() {
        let (loading, failed) = ("Loading…", "Couldn't save the change");
        let default = dump("default");
        assert!(!default.contains(loading), "{default}");
        assert!(!default.contains(failed), "{default}");
        assert!(dump("loading").contains(loading));
        assert!(dump("error").contains(failed));
    }

    #[test]
    fn the_editor_shows_its_tools_and_asks_before_changes_are_lost() {
        let open = dump("editor");
        for text in [
            "Edit picture",
            "Pixelate",
            "Crop and rotate",
            "Undo",
            "Done",
        ] {
            assert!(open.contains(text), "{text}: {open}");
        }
        assert!(dump("editor_ask").contains("Drop your changes"));
        assert!(dump("editor_damaged").contains("can't be opened"));
        assert!(dump("editor_pixelate").contains("use a solid box"));
    }
}
