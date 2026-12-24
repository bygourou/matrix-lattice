//! Gallery page of the audio file tile (M2c): an audio file as the timeline draws it, idle,
//! playing (its position and length shown) and with a length the player has not read yet. The
//! fixtures are plain data (see [`scene`]); no network. A click on the play button, on the seek
//! bar or on Download is logged, as the app gets it.

use iced::Element;
use iced::widget::column;
use ui::widgets::media::audio_tile::audio_tile;
use ui::widgets::media::voice_tile::VoiceProgress;

use crate::registry::{Page, PageMsg, PageView};

/// Spacing between the parts of the page (logical px).
const SPACING: f32 = 12.0;

/// The size of the fixtures' file, in bytes (4.2 MiB, shown rounded up as 5 MB).
const SIZE_BYTES: u64 = 4_404_019;

/// The name of the fixtures' file.
const NAME: &str = "interview.mp3";

/// The page, with fixtures `idle` (default), `playing`, `unknown_duration` and `fast` (with the
/// playback speed chip).
pub fn page() -> Page {
    Page {
        name: "audio_tile",
        fixtures: &["idle", "playing", "unknown_duration", "fast"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(AudioPage::new(scene(fixture)))
}

/// What a fixture shows: the playback of the file, if any.
struct Scene {
    progress: Option<VoiceProgress>,
    speed: Option<f32>,
}

/// The fixture `name`: `playing` is the file at 75 s of 300 s, `unknown_duration` is the file
/// at 12 s while the player has not read its length yet, anything else is the idle file.
fn scene(name: &str) -> Scene {
    let progress = match name {
        "playing" => Some(VoiceProgress {
            playing: true,
            position_ms: 75_000,
            duration_ms: Some(300_000),
        }),
        "unknown_duration" => Some(VoiceProgress {
            playing: true,
            position_ms: 12_000,
            duration_ms: None,
        }),
        _ => None,
    };
    Scene {
        progress,
        speed: (name == "fast").then_some(2.0),
    }
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// The play button.
    Toggle,
    /// A click on the seek bar: the fraction of the file at that segment.
    Seek(f32),
    /// The Download button.
    Download,
    /// The playback speed chip.
    Speed,
}

/// The page: the tile of the fixture, and what the user asked.
struct AudioPage {
    scene: Scene,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl AudioPage {
    fn new(scene: Scene) -> Self {
        Self {
            scene,
            log: Vec::new(),
        }
    }
}

impl PageView for AudioPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let tile = audio_tile(
            NAME,
            Some(SIZE_BYTES),
            self.scene.progress,
            self.scene.speed,
            self.scene.speed.map(|_| Msg::Speed),
            Some(Msg::Toggle),
            Msg::Seek,
            Some(Msg::Download),
        );
        let content: Element<'_, Msg> = column![tile].spacing(SPACING).into();
        content.map(PageMsg::new)
    }

    /// Logs what the user asked; the page keeps no playback state of its own.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Msg>() else {
            return;
        };
        match message {
            Msg::Toggle => self.log.push("play or pause requested".to_owned()),
            Msg::Seek(fraction) => self.log.push(format!("seek requested: {fraction:.2}")),
            Msg::Download => self.log.push("download requested".to_owned()),
            Msg::Speed => self.log.push("speed change requested".to_owned()),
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

    #[test]
    fn every_fixture_builds_and_dumps() {
        for fixture in ["idle", "playing", "unknown_duration", "fast"] {
            assert!(!dump(fixture).is_empty(), "{fixture}");
        }
    }

    #[test]
    fn playing_fixture_is_at_75_seconds_of_300() {
        let progress = scene("playing").progress.expect("a playing fixture");
        assert!(progress.playing);
        assert_eq!(progress.position_ms, 75_000);
        assert_eq!(progress.duration_ms, Some(300_000));
        assert!(scene("idle").progress.is_none());
        let unknown = scene("unknown_duration")
            .progress
            .expect("a playing fixture");
        assert_eq!(unknown.duration_ms, None);
        assert_eq!(scene("fast").speed, Some(2.0));
    }
}
