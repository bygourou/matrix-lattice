//! Gallery page of the emoji picker (W5.9): the picker with its tabs, search, grid and footer,
//! and the events it reports (a pick, which also moves the glyph to the recent list, and a
//! close). The page logs them as "Picked: ...", "Recent: ..." and "Closed". Fixtures are plain
//! data (see `fixtures::widgets::emoji_picker`); no network.
//!
//! Exception to the "no literal strings" rule: the page's own log lines are gallery scaffolding,
//! not app UI, so they are literals and not `t!` strings.

use iced::Element;
use iced::widget::image::Handle;
use ui::widgets::emoji_picker::{self, Message, Out, State};

use crate::fixtures::widgets::emoji_picker::start;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `default`, `recent`, `empty_recent`, `search_smile`, `no_results`,
/// `tone_3`, `people_category` and `packs` (two image packs, their images not loaded).
pub fn page() -> Page {
    Page {
        name: "emoji_picker",
        fixtures: &[
            "default",
            "recent",
            "empty_recent",
            "search_smile",
            "no_results",
            "tone_3",
            "people_category",
            "packs",
        ],
        build,
    }
}

/// The gallery loads no images: the custom emoji are drawn as their `:shortcode:` text.
fn no_images(_: &str) -> Option<Handle> {
    None
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(EmojiPickerPage::new(fixture))
}

/// The page: the picker, and the events it reported since the last [`PageView::take_log`].
struct EmojiPickerPage {
    state: State,
    log: Vec<String>,
}

impl EmojiPickerPage {
    fn new(fixture: &str) -> Self {
        let start = start(fixture);
        let mut state = State::new(&start.recent);
        state.set_packs(start.packs);
        // The tasks of the scroll moves are dropped: the gallery has no runtime to run them.
        let _ = state.update(Message::Select(start.category));
        if !start.query.is_empty() {
            let _ = state.update(Message::Search(start.query));
        }
        let _ = state.update(Message::Tone(start.tone));
        Self {
            state,
            log: Vec::new(),
        }
    }

    /// Logs and acts on what the picker reported since the last call.
    fn drain_outbox(&mut self) {
        for out in self.state.take_outbox() {
            match out {
                Out::Picked(glyph) => {
                    self.log.push(format!("Picked: {glyph}"));
                    self.log
                        .push(format!("Recent: {}", self.state.recent().join(" ")));
                }
                // A custom emoji is not a glyph: it is not in the recent list.
                Out::PickedCustom(emoticon) => {
                    self.log.push(format!("Picked: :{}:", emoticon.shortcode));
                }
                Out::Closed => self.log.push("Closed".to_owned()),
            }
        }
    }
}

impl PageView for EmojiPickerPage {
    fn view(&self) -> Element<'_, PageMsg> {
        emoji_picker::view(&self.state, &no_images).map(PageMsg::new)
    }

    /// Applies a picker message, then the events it caused.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        // The task of a scroll move is dropped: the gallery has no runtime to run it.
        let _ = self.state.update(message.clone());
        self.drain_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ui::widgets::emoji_picker::Entry;

    const FIXTURES: [&str; 8] = [
        "default",
        "recent",
        "empty_recent",
        "search_smile",
        "no_results",
        "tone_3",
        "people_category",
        "packs",
    ];

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in FIXTURES {
            assert!(!dump(fixture).is_empty(), "fixture {fixture}");
        }
    }

    #[test]
    fn the_default_fixture_keeps_all_its_recent_glyphs() {
        let page = EmojiPickerPage::new("default");
        assert_eq!(page.state.recent().len(), start("default").recent.len());
    }

    #[test]
    fn a_pick_is_logged_and_moves_to_the_recent_list() {
        let mut page = EmojiPickerPage::new("people_category");
        let Entry::Standard(cell) = page.state.list().items()[0][0].clone() else {
            panic!("the people tab starts with a standard emoji");
        };
        page.update(&PageMsg::new(Message::Pick(cell)));
        let log = page.take_log();
        assert_eq!(log[0], format!("Picked: {}", cell.glyph));
        assert!(log[1].starts_with("Recent: "));
        assert_eq!(page.state.recent()[0], cell.glyph);
    }

    #[test]
    fn a_custom_pick_is_logged_and_leaves_the_recent_list_alone() {
        let mut page = EmojiPickerPage::new("packs");
        let before = page.state.recent().to_vec();
        let Entry::Custom(emoticon) = page.state.list().items()[0][0].clone() else {
            panic!("the first pack tab starts with a custom emoji");
        };
        page.update(&PageMsg::new(Message::PickCustom(emoticon.clone())));
        assert_eq!(
            page.take_log(),
            vec![format!("Picked: :{}:", emoticon.shortcode)]
        );
        assert_eq!(page.state.recent(), before.as_slice());
    }

    #[test]
    fn a_close_is_logged() {
        let mut page = EmojiPickerPage::new("default");
        page.update(&PageMsg::new(Message::Escape));
        assert_eq!(page.take_log(), vec!["Closed".to_owned()]);
    }

    #[test]
    fn the_log_is_taken_once() {
        let mut page = EmojiPickerPage::new("default");
        page.update(&PageMsg::new(Message::Escape));
        let _ = page.take_log();
        assert!(page.take_log().is_empty());
    }
}
