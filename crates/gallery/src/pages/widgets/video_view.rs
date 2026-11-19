//! Gallery page of the video view (M2b): a video opened full-window, in the two states that need
//! no player: loading (the file is being fetched) and failed (the file could not be fetched or
//! played). The fixtures are plain data (see [`scene`]); no network and no GStreamer. A press of
//! the Save or Close button, or of a control, is logged as the app gets it.

use iced::Element;
use lattice_core::api::MxcUri;
use lattice_core::api::RequestId;
use lattice_core::api::media::MediaRef;
use ui::widgets::media::video_player::{ControlMessage, VideoClip, VideoView, VideoViewMessage};

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `loading` (default) and `failed`.
pub fn page() -> Page {
    Page {
        name: "video_view",
        fixtures: &["loading", "failed"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(VideoPage::new(scene(fixture)))
}

/// The fixture `name`: `failed` is a video whose file could not be fetched, anything else is a
/// video whose file is still being fetched. Both are a video of Ada, sent on a fixed day.
fn scene(name: &str) -> VideoView {
    let clip = VideoClip {
        source: MediaRef {
            uri: MxcUri::from("mxc://example.org/holiday"),
            source_json: "{}".to_owned(),
        },
        name: "holiday.webm".to_owned(),
        sender: "Ada".to_owned(),
        timestamp_ms: 1_700_000_000_000,
    };
    let mut view = VideoView::new(clip, RequestId::next());
    if name == "failed" {
        view.failed();
    }
    view
}

/// A message of the page: a message of the video view, as the view sends it.
#[derive(Debug, Clone)]
enum Msg {
    /// A message of the video view.
    Video(VideoViewMessage),
}

/// The page: the video view of the fixture, and what the user asked.
struct VideoPage {
    view: VideoView,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl VideoPage {
    fn new(view: VideoView) -> Self {
        Self {
            view,
            log: Vec::new(),
        }
    }
}

impl PageView for VideoPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.view.view().map(Msg::Video).map(PageMsg::new)
    }

    /// Logs what the user asked; the page keeps no state of its own beyond the view.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Video(message)) = msg.downcast::<Msg>() else {
            return;
        };
        let line = match message {
            VideoViewMessage::Close => "close requested".to_owned(),
            VideoViewMessage::Save => "save requested".to_owned(),
            VideoViewMessage::Control(ControlMessage::TogglePlay) => {
                "play or pause requested".to_owned()
            }
            VideoViewMessage::Control(ControlMessage::Seek(fraction)) => {
                format!("seek requested: {fraction:.2}")
            }
            VideoViewMessage::Control(ControlMessage::ToggleMute) => {
                "mute or unmute requested".to_owned()
            }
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
        for fixture in ["loading", "failed"] {
            assert!(!dump(fixture).is_empty(), "{fixture}");
        }
    }

    #[test]
    fn the_fixtures_show_the_states_they_name() {
        assert!(!scene("loading").is_failed());
        assert!(scene("failed").is_failed());
    }

    #[test]
    fn a_press_of_save_is_logged_once() {
        let mut page = VideoPage::new(scene("loading"));
        page.update(&PageMsg::new(Msg::Video(VideoViewMessage::Save)));
        assert_eq!(page.take_log(), vec!["save requested".to_owned()]);
        assert!(page.take_log().is_empty());
    }
}
