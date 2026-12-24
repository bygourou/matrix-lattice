//! Gallery page of the voice message tile (M1d): a voice message as the timeline draws it, idle,
//! playing (its remaining time shown) and without a waveform. The fixtures are plain data (see
//! [`scene`]); no network. A click on the play button or on a bar is logged, as the app gets it.

use iced::Element;
use iced::widget::column;
use ui::widgets::media::voice_tile::{VoiceProgress, voice_tile};

use crate::registry::{Page, PageMsg, PageView};

/// Spacing between the parts of the page (logical px).
const SPACING: f32 = 12.0;

/// The length of the fixtures' recording, in milliseconds (42 s).
const DURATION_MS: u64 = 42_000;

/// The page, with fixtures `idle` (default), `playing`, `no_waveform` and `fast` (with the
/// playback speed chip).
pub fn page() -> Page {
    Page {
        name: "voice_tile",
        fixtures: &["idle", "playing", "no_waveform", "fast"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(VoicePage::new(scene(fixture)))
}

/// What a fixture shows: the waveform values, the recording's length and the playback.
struct Scene {
    waveform: Vec<f32>,
    duration_ms: Option<u64>,
    progress: Option<VoiceProgress>,
    speed: Option<f32>,
}

/// The fixture `name`: `playing` is the message at 15 s of 42 s, `no_waveform` has no
/// waveform, anything else is the idle message with a 100-value waveform.
fn scene(name: &str) -> Scene {
    // A deterministic, uneven waveform, as a recording gives.
    let waveform: Vec<f32> = (0..100).map(|i| (i * 37 % 100) as f32 / 100.0).collect();
    match name {
        "playing" => Scene {
            waveform,
            duration_ms: Some(DURATION_MS),
            progress: Some(VoiceProgress {
                playing: true,
                position_ms: 15_000,
                duration_ms: None,
            }),
            speed: None,
        },
        "no_waveform" => Scene {
            waveform: Vec::new(),
            duration_ms: Some(DURATION_MS),
            progress: None,
            speed: None,
        },
        "fast" => Scene {
            waveform,
            duration_ms: Some(DURATION_MS),
            progress: None,
            speed: Some(1.5),
        },
        _ => Scene {
            waveform,
            duration_ms: Some(DURATION_MS),
            progress: None,
            speed: None,
        },
    }
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// The play button.
    Toggle,
    /// A click on a bar: the fraction of the recording at that bar.
    Seek(f32),
    /// The download button.
    Download,
    /// The playback speed chip.
    Speed,
}

/// The page: the tile of the fixture, and what the user asked.
struct VoicePage {
    scene: Scene,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl VoicePage {
    fn new(scene: Scene) -> Self {
        Self {
            scene,
            log: Vec::new(),
        }
    }
}

impl PageView for VoicePage {
    fn view(&self) -> Element<'_, PageMsg> {
        let scene = &self.scene;
        let tile = voice_tile(
            &scene.waveform,
            scene.duration_ms,
            scene.progress,
            scene.speed,
            scene.speed.map(|_| Msg::Speed),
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
        for fixture in ["idle", "playing", "no_waveform", "fast"] {
            assert!(!dump(fixture).is_empty(), "{fixture}");
        }
    }

    #[test]
    fn playing_fixture_is_at_15_seconds() {
        let progress = scene("playing").progress.expect("a playing fixture");
        assert!(progress.playing);
        assert_eq!(progress.position_ms, 15_000);
        assert!(scene("idle").progress.is_none());
        assert!(scene("no_waveform").waveform.is_empty());
        assert_eq!(scene("fast").speed, Some(1.5));
    }
}
