//! Gallery page of the video player controls (M2a): the play and pause button, the seek bar with
//! the position and the length, and the mute button, in the states a video shows: paused, playing,
//! ended and muted, and with a length the player has not read yet. The fixtures are plain data
//! (see [`scene`]); no network and no GStreamer. A click on a control is logged, as the app gets
//! it.

use iced::Element;
use iced::widget::column;
use ui::widgets::media::video_player::{ControlMessage, VideoStatus, controls};

use crate::registry::{Page, PageMsg, PageView};

/// Spacing between the parts of the page (logical px).
const SPACING: f32 = 12.0;

/// The page, with fixtures `paused` (default), `playing`, `muted_ended` and `unknown_duration`.
pub fn page() -> Page {
    Page {
        name: "video_controls",
        fixtures: &["paused", "playing", "muted_ended", "unknown_duration"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(VideoPage::new(scene(fixture)))
}

/// What a fixture shows: the status of the player.
struct Scene {
    status: VideoStatus,
}

/// The fixture `name`: `playing` is the video at 75 s of 300 s, `muted_ended` is the end of the
/// video with the sound muted, `unknown_duration` is the video at 12 s while the player has not
/// read its length yet, anything else is the video paused at 42 s of 300 s.
fn scene(name: &str) -> Scene {
    let status = match name {
        "playing" => VideoStatus {
            playing: true,
            position_ms: 75_000,
            duration_ms: Some(300_000),
            ..VideoStatus::default()
        },
        "muted_ended" => VideoStatus {
            position_ms: 300_000,
            duration_ms: Some(300_000),
            muted: true,
            ended: true,
            ..VideoStatus::default()
        },
        "unknown_duration" => VideoStatus {
            playing: true,
            position_ms: 12_000,
            ..VideoStatus::default()
        },
        _ => VideoStatus {
            position_ms: 42_000,
            duration_ms: Some(300_000),
            ..VideoStatus::default()
        },
    };
    Scene { status }
}

/// A message of the page: a control of the player, as the controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// A control was used.
    Control(ControlMessage),
}

/// The page: the controls of the fixture, and what the user asked.
struct VideoPage {
    scene: Scene,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl VideoPage {
    fn new(scene: Scene) -> Self {
        Self {
            scene,
            log: Vec::new(),
        }
    }
}

impl PageView for VideoPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let bar = controls(&self.scene.status, Msg::Control);
        let content: Element<'_, Msg> = column![bar].spacing(SPACING).into();
        content.map(PageMsg::new)
    }

    /// Logs what the user asked; the page keeps no playback state of its own.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Control(message)) = msg.downcast::<Msg>() else {
            return;
        };
        let line = match message {
            ControlMessage::TogglePlay => "play or pause requested".to_owned(),
            ControlMessage::Seek(fraction) => format!("seek requested: {fraction:.2}"),
            ControlMessage::ToggleMute => "mute or unmute requested".to_owned(),
        };
        self.log.push(line);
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
        for fixture in ["paused", "playing", "muted_ended", "unknown_duration"] {
            assert!(!dump(fixture).is_empty(), "{fixture}");
        }
    }

    #[test]
    fn the_fixtures_show_the_states_they_name() {
        let playing = scene("playing").status;
        assert!(playing.playing);
        assert_eq!(playing.position_ms, 75_000);
        assert_eq!(playing.duration_ms, Some(300_000));
        let ended = scene("muted_ended").status;
        assert!(ended.ended && ended.muted && !ended.playing);
        let unknown = scene("unknown_duration").status;
        assert_eq!(unknown.duration_ms, None);
        assert!(!scene("paused").status.playing);
    }

    #[test]
    fn a_control_is_logged_once() {
        let mut page = VideoPage::new(scene("paused"));
        page.update(&PageMsg::new(Msg::Control(ControlMessage::ToggleMute)));
        assert_eq!(page.take_log(), vec!["mute or unmute requested".to_owned()]);
        assert!(page.take_log().is_empty());
    }
}
