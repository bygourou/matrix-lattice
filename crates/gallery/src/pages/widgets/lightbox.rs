//! Gallery page of the image lightbox (W11, task F52): the full-window viewer of a picture, with
//! its top bar. The page keeps the lightbox's state: its messages are applied to it, and the
//! messages the app would act on (Close, Save) are only logged. Fixtures are plain data; no
//! network.

use iced::{Element, Size};
use lattice_core::api::RequestId;
use ui::widgets::media::lightbox::{Lightbox, Message};

use crate::fixtures::widgets::lightbox as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The size of the picture area of the page, in logical px. Smaller than the full picture, so
/// a zoomed picture overflows it.
const VIEWPORT: Size = Size::new(800.0, 500.0);

/// The page, with fixtures `fit` (the whole picture in the window), `zoomed` (2x, panned),
/// `loading` (the full file is not decoded yet: the blurhash placeholder) and `error` (the
/// fetch failed).
pub fn page() -> Page {
    Page {
        name: "lightbox",
        fixtures: &["fit", "zoomed", "loading", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(build_page(fixture))
}

/// The page of `fixture`, built as the app would leave the lightbox: its picture is decoded
/// unless the fixture is `loading` or `error`, and `zoomed` is zoomed and panned.
fn build_page(fixture: &str) -> LightboxPage {
    let request = RequestId::next();
    let mut lightbox = Lightbox::new(fixtures::picture(), request);
    lightbox.update(Message::Viewport(VIEWPORT));
    match fixture {
        "loading" => {}
        "error" => lightbox.update(Message::Failed(request)),
        _ => {
            lightbox.update(Message::Decoded {
                request,
                decoded: fixtures::decoded(),
            });
            if fixture == "zoomed" {
                lightbox.update(Message::Zoom {
                    at: iced::Vector::new(0.0, 0.0),
                    factor: 2.0,
                });
                lightbox.update(Message::Pan(iced::Vector::new(-120.0, 60.0)));
            }
        }
    }
    LightboxPage {
        lightbox,
        log: Vec::new(),
    }
}

/// The page: the lightbox, and the messages the app would act on since the last log.
struct LightboxPage {
    lightbox: Lightbox,
    /// Messages logged since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for LightboxPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.lightbox.view().map(PageMsg::new)
    }

    /// Applies a lightbox message. Close and Save are the app's: they are logged only.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        match message {
            Message::Close | Message::Save => self.log.push(format!("app: {message:?}")),
            _ => self.lightbox.update(message.clone()),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use iced::Vector;

    use super::*;
    use crate::harness;
    use ui::widgets::media::lightbox::Status;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn fit_fixture_shows_the_whole_picture_at_full_size() {
        let page = build_page("fit");
        assert_eq!(page.lightbox.status(), Status::Ready);
        let view = page.lightbox.shown(VIEWPORT).expect("shown");
        assert_eq!(view.scale, 1.0);
        assert_eq!(view.pan, Vector::new(0.0, 0.0));
    }

    #[test]
    fn zoomed_fixture_is_twice_as_big_and_panned() {
        let page = build_page("zoomed");
        let view = page.lightbox.shown(VIEWPORT).expect("shown");
        assert_eq!(view.scale, 2.0);
        assert_eq!(view.pan, Vector::new(-120.0, 60.0));
    }

    #[test]
    fn loading_fixture_waits_for_the_decode() {
        let page = build_page("loading");
        assert_eq!(page.lightbox.status(), Status::Loading);
        assert!(page.lightbox.shown(VIEWPORT).is_some());
    }

    #[test]
    fn error_fixture_shows_the_failure() {
        let page = build_page("error");
        assert_eq!(page.lightbox.status(), Status::Failed);
        assert!(page.lightbox.shown(VIEWPORT).is_none());
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in ["fit", "zoomed", "loading", "error"] {
            let out = dump(fixture);
            assert!(!out.is_empty(), "{fixture} rendered nothing");
        }
    }

    #[test]
    fn close_and_save_are_logged_not_applied() {
        let mut page = build_page("fit");
        page.update(&PageMsg::new(Message::Close));
        page.update(&PageMsg::new(Message::Save));
        assert_eq!(page.lightbox.status(), Status::Ready);
        assert_eq!(page.take_log().len(), 2);
        assert!(page.take_log().is_empty());
    }

    #[test]
    fn zoom_in_message_changes_the_view() {
        let mut page = build_page("fit");
        page.update(&PageMsg::new(Message::ZoomIn));
        let view = page.lightbox.shown(VIEWPORT).expect("shown");
        assert!(view.scale > 1.0, "{view:?}");
    }
}
