//! Gallery page of the media widgets (W5.10, M1): the image of a message, the animated GIF, the
//! blurhash placeholder, the file tiles and the video thumbnail. Fixtures are plain data (see
//! `fixtures::widgets::media`); no network.
//!
//! The page decodes its pictures on the thread that builds it (`ImageView::load`): the gallery
//! has no runtime. The screens use `ImageView::start`, which decodes on the blocking pool. The
//! page drives the animations itself: an "Advance 100 ms" button sends a `Tick`, as the screen's
//! subscription would. A scroll-away button hides the animations, to show that they stop.

use std::time::Duration;

use iced::Element;
use iced::widget::{column, text};
use ui::widgets::button as ui_button;
use ui::widgets::media::blurhash;
use ui::widgets::media::file_tile::{FileInfo, file_tile};
use ui::widgets::media::image::{ImageView, Status};
use ui::widgets::media::video_tile::video_tile;

use crate::fixtures::widgets::media::{Scene, scene};
use crate::registry::{Page, PageMsg, PageView};

/// Largest size of a picture, in logical pixels. A picture smaller than this is not enlarged.
const MAX_SIZE: (f32, f32) = (320.0, 240.0);

/// Spacing between the parts of the page (logical px).
const SPACING: f32 = 12.0;

/// The page, with fixtures `ready` (default), `placeholder` (nothing decoded yet), `failed`,
/// `file_tiles`, `video` and `reduce_motion`.
pub fn page() -> Page {
    Page {
        name: "media",
        fixtures: &[
            "ready",
            "placeholder",
            "failed",
            "file_tiles",
            "video",
            "reduce_motion",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let scene = scene(fixture);
    Box::new(MediaPage::new(scene))
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// Time passed: the animations on screen move on by this much.
    Tick(Duration),
    /// The animations come on screen (`true`) or go off it (`false`).
    SetVisible(bool),
    /// The download button of the file at this index.
    Download(usize),
    /// The play button of the video.
    Play,
}

/// A picture of the page, with the label it is shown under.
struct PictureSlot {
    label: &'static str,
    image: ImageView,
}

/// The video of the page: its thumbnail and duration.
struct VideoSlot {
    thumbnail: ImageView,
    duration: Option<Duration>,
}

/// The page: the pictures, the files, the video, and what the user did.
struct MediaPage {
    pictures: Vec<PictureSlot>,
    video: Option<VideoSlot>,
    files: Vec<FileInfo>,
    visible: bool,
    /// How many download buttons were pressed.
    save_requests: u32,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl MediaPage {
    /// The page of `scene`. Each picture is decoded here when the scene loads it.
    fn new(scene: Scene) -> Self {
        let Scene {
            pictures,
            video,
            files,
            visible,
            reduce_motion,
        } = scene;
        let make = |picture: &crate::fixtures::widgets::media::Picture| {
            let mut image = ImageView::new(
                picture.declared,
                MAX_SIZE,
                picture.placeholder.and_then(blurhash::placeholder),
            );
            if picture.loaded {
                image.load(&picture.bytes);
            }
            image.set_reduce_motion(reduce_motion);
            image.set_visible(visible);
            image
        };
        let pictures = pictures
            .iter()
            .map(|picture| PictureSlot {
                label: picture.label,
                image: make(picture),
            })
            .collect();
        let video = video.map(|video| VideoSlot {
            thumbnail: make(&video.thumbnail),
            duration: video.duration,
        });
        let files = files
            .iter()
            .map(|file| FileInfo {
                name: file.name.to_owned(),
                size: file.size,
            })
            .collect();
        Self {
            pictures,
            video,
            files,
            visible,
            save_requests: 0,
            log: Vec::new(),
        }
    }

    /// Moves every animation on, as the screen's subscription would.
    fn tick(&mut self, elapsed: Duration) {
        for slot in &mut self.pictures {
            slot.image.tick(elapsed);
        }
        if let Some(video) = &mut self.video {
            video.thumbnail.tick(elapsed);
        }
    }

    /// Sets whether the animations are on screen.
    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        for slot in &mut self.pictures {
            slot.image.set_visible(visible);
        }
        if let Some(video) = &mut self.video {
            video.thumbnail.set_visible(visible);
        }
    }
}

/// The word of a status, as the page shows it.
fn status_word(status: Status) -> &'static str {
    match status {
        Status::Loading => "loading",
        Status::Still => "still",
        Status::Animated => "animated",
        Status::Failed => "failed",
    }
}

/// The line under a picture: its label, its status and the frame it shows.
fn status_line(label: &str, image: &ImageView) -> String {
    format!(
        "{label}: {} frame {}",
        status_word(image.status()),
        image.frame_index()
    )
}

impl PageView for MediaPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let mut items: Vec<Element<'_, Msg>> = Vec::new();
        for slot in &self.pictures {
            items.push(slot.image.view(None));
            items.push(text(status_line(slot.label, &slot.image)).into());
        }
        if let Some(video) = &self.video {
            items.push(video_tile(
                &video.thumbnail,
                video.duration,
                Some(Msg::Play),
            ));
            items.push(text(status_line("thumbnail", &video.thumbnail)).into());
        }
        for (index, file) in self.files.iter().enumerate() {
            items.push(file_tile(file, None, Some(Msg::Download(index))));
        }
        items.push(text(format!("Save requests: {}", self.save_requests)).into());
        let toggle = if self.visible {
            ui_button::secondary("Scroll away", Some(Msg::SetVisible(false)))
        } else {
            ui_button::secondary("Scroll back", Some(Msg::SetVisible(true)))
        };
        items.push(toggle.into());
        let step = Msg::Tick(Duration::from_millis(100));
        items.push(ui_button::secondary("Advance 100 ms", Some(step)).into());
        let content: Element<'_, Msg> = column(items).spacing(SPACING).into();
        content.map(PageMsg::new)
    }

    /// Applies a message: moves the animations, toggles them, counts the saves.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Msg>() else {
            return;
        };
        match message {
            Msg::Tick(elapsed) => self.tick(*elapsed),
            Msg::SetVisible(visible) => self.set_visible(*visible),
            Msg::Download(index) => {
                self.save_requests += 1;
                let name = self
                    .files
                    .get(*index)
                    .map_or_else(String::new, |file| file.name.clone());
                self.log.push(format!("save requested: {name}"));
            }
            Msg::Play => self.log.push("play requested".to_owned()),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    fn tick(page: &mut dyn PageView, millis: u64) {
        page.update(&PageMsg::new(Msg::Tick(Duration::from_millis(millis))));
    }

    /// The bounds of the nodes of the layout that are the picture frame (160 by 120).
    fn frame_bounds(out: &str) -> Vec<String> {
        out.lines()
            .filter(|line| line.contains("160x120]"))
            .filter_map(|line| line.split_once('[').map(|(_, bounds)| bounds.to_owned()))
            .collect()
    }

    #[test]
    fn the_placeholder_reserves_the_size_of_the_final_picture() {
        let placeholder = dump("placeholder");
        let ready = dump("ready");
        let before = frame_bounds(&placeholder);
        assert!(!before.is_empty(), "no frame of 160x120:\n{placeholder}");
        assert_eq!(before, frame_bounds(&ready));
        assert!(placeholder.contains("loading frame 0"), "{placeholder}");
        assert!(ready.contains("still frame 0"), "{ready}");
    }

    #[test]
    fn an_animation_moves_when_it_is_on_screen() {
        let mut page = build("ready");
        // The first tick after the page shows the animation only starts the clock.
        tick(page.as_mut(), 100);
        tick(page.as_mut(), 100);
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("animated: animated frame 1"), "{out}");
    }

    #[test]
    fn an_animation_stops_when_it_is_scrolled_away() {
        let mut page = build("ready");
        let out = crate::harness::transcript(page.as_mut(), Some("click \"Scroll away\"\n"))
            .expect("script");
        assert!(out.contains("msg: SetVisible(false)"), "{out}");
        tick(page.as_mut(), 100);
        tick(page.as_mut(), 100);
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("animated: animated frame 0"), "{out}");

        let out = crate::harness::transcript(page.as_mut(), Some("click \"Scroll back\"\n"))
            .expect("script");
        assert!(out.contains("msg: SetVisible(true)"), "{out}");
        // The first tick after coming back is dropped: the time spent away is not played.
        tick(page.as_mut(), 5_000);
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("animated: animated frame 0"), "{out}");
        tick(page.as_mut(), 100);
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("animated: animated frame 1"), "{out}");
    }

    #[test]
    fn reduced_motion_keeps_the_first_frame() {
        let mut page = build("reduce_motion");
        tick(page.as_mut(), 500);
        let out = crate::harness::transcript(page.as_mut(), Some("dump\n")).expect("dump");
        assert!(out.contains("animated: animated frame 0"), "{out}");
    }

    #[test]
    fn a_picture_that_does_not_decode_shows_the_failed_frame() {
        let out = dump("failed");
        assert!(out.contains("broken: failed frame 0"), "{out}");
        assert!(out.contains("could not be shown"), "{out}");
    }

    #[test]
    fn download_counts_the_save_request_and_logs_the_file() {
        let out = dump("file_tiles");
        assert!(out.contains("Save requests: 0"), "{out}");
        assert!(out.contains("notes.txt"), "{out}");
        assert!(out.contains("4 MB"), "{out}");

        let out = scripted("file_tiles", "click \"Download\"\ndump\n");
        assert!(out.contains("msg: Download(0)"), "{out}");
        assert!(out.contains("save requested: notes.txt"), "{out}");
        assert!(out.contains("Save requests: 1"), "{out}");
    }

    #[test]
    fn the_video_shows_its_duration() {
        let out = dump("video");
        assert!(out.contains("1:15"), "{out}");
        assert!(out.contains("thumbnail: still frame 0"), "{out}");
    }

    #[test]
    fn every_fixture_builds() {
        for fixture in [
            "ready",
            "placeholder",
            "failed",
            "file_tiles",
            "video",
            "reduce_motion",
        ] {
            let out = dump(fixture);
            assert!(out.contains("Scroll"), "{fixture}:\n{out}");
        }
    }
}
