//! Gallery page of the composer (W5.6a): the message box with its undo history, the events it
//! reports and the enabled state. Like the app, the page clears the composer after a send.
//! Fixtures are plain data (see `fixtures::widgets::composer`); no network.
//!
//! Exception to the "no literal strings" rule: the page's own labels ("Edit last requested",
//! "Sent: ...") are gallery scaffolding, not app UI, so they are literals and not `t!` strings.

use iced::Element;
use iced::widget::{column, text};
use ui::theme;
use ui::widgets::composer::{self, Message, Out, State};

use crate::fixtures::widgets::composer::start;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default), `draft`, `long`, `disabled` and `multibyte`.
pub fn page() -> Page {
    Page {
        name: "composer",
        fixtures: &["empty", "draft", "long", "disabled", "multibyte"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(ComposerPage::new(fixture))
}

/// The page: the composer, the count of edit-last requests and the sends logged so far.
struct ComposerPage {
    state: State,
    edit_last: u32,
    /// Sends since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl ComposerPage {
    fn new(fixture: &str) -> Self {
        let start = start(fixture);
        let mut state = State::new();
        state.set_text(&start.text);
        state.set_enabled(start.enabled);
        Self {
            state,
            edit_last: 0,
            log: Vec::new(),
        }
    }
}

impl PageView for ComposerPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let tokens = theme::active();
        let spacing = tokens.space.x3;
        let editor = composer::view(&self.state, tokens).map(PageMsg::new);
        column![
            editor,
            text(format!("Edit last requested: {}", self.edit_last)),
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a composer message, then the events it caused.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.state.update(message.clone());
        for out in self.state.take_outbox() {
            match out {
                Out::Submit(sent) => {
                    self.log.push(format!("Sent: {sent}"));
                    self.state.clear();
                }
                Out::EditLast => self.edit_last += 1,
                Out::TextChanged => {}
            }
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::text::LineHeight;
    use iced::keyboard::{Key, key::Named};
    use iced::widget::text_editor::{Action, Edit};
    use iced::{Padding, Pixels};
    use ui::widgets::composer::editor_id;

    use super::*;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    fn type_text(page: &mut ComposerPage, text: &str) {
        for c in text.chars() {
            let msg = Message::Edit(Action::Edit(Edit::Insert(c)));
            page.update(&PageMsg::new(msg));
        }
    }

    #[test]
    fn every_fixture_builds_and_shows_the_edit_last_count() {
        for fixture in ["empty", "draft", "long", "disabled", "multibyte"] {
            let out = dump(fixture);
            assert!(out.contains("Edit last requested: 0"), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn submit_logs_the_trimmed_text_and_clears_the_composer() {
        let mut page = ComposerPage::new("empty");
        type_text(&mut page, "  Hi  ");
        page.update(&PageMsg::new(Message::Submit));
        assert_eq!(page.take_log(), vec!["Sent: Hi".to_owned()]);
        assert!(page.state.is_empty());
    }

    #[test]
    fn blank_submit_logs_nothing() {
        let mut page = ComposerPage::new("empty");
        page.update(&PageMsg::new(Message::Submit));
        assert!(page.take_log().is_empty());
    }

    #[test]
    fn undo_and_redo_go_back_and_forth() {
        let mut page = ComposerPage::new("draft");
        let draft = page.state.text();
        type_text(&mut page, "!");
        page.update(&PageMsg::new(Message::Undo));
        assert_eq!(page.state.text(), draft);
        page.update(&PageMsg::new(Message::Redo));
        assert_eq!(page.state.text(), format!("{draft}!"));
    }

    #[test]
    fn edit_last_requests_are_counted() {
        let mut page = ComposerPage::new("empty");
        page.update(&PageMsg::new(Message::EditLast));
        page.update(&PageMsg::new(Message::EditLast));
        let out = crate::harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("Edit last requested: 2"), "{out}");
    }

    #[test]
    fn disabled_fixture_ignores_typing_and_sending() {
        let mut page = ComposerPage::new("disabled");
        let before = page.state.text();
        type_text(&mut page, "x");
        page.update(&PageMsg::new(Message::Submit));
        assert_eq!(page.state.text(), before);
        assert!(page.take_log().is_empty());
    }

    /// Clicks into the editor, types and presses Enter through the iced simulator, then feeds
    /// the messages back to the page.
    #[test]
    fn simulated_typing_and_enter_reach_the_page() {
        let mut page = ComposerPage::new("empty");
        let messages: Vec<PageMsg> = {
            let element = composer::view(&page.state, theme::active()).map(PageMsg::new);
            let mut sim = iced_test::simulator(element);
            let _ = sim
                .click(iced_test::selector::id(editor_id()))
                .expect("the editor is found");
            let _ = sim.typewrite("yo");
            let _ = sim.tap_key(Key::Named(Named::Enter));
            sim.into_messages().collect()
        };
        for message in &messages {
            page.update(message);
        }
        assert_eq!(page.take_log(), vec!["Sent: yo".to_owned()]);
    }

    /// Typing and Enter in the simulator, into a disabled composer, produce no messages at all.
    #[test]
    fn disabled_composer_produces_no_messages_in_the_simulator() {
        let page = ComposerPage::new("disabled");
        let before = page.state.text();
        let messages: Vec<PageMsg> = {
            let element = composer::view(&page.state, theme::active()).map(PageMsg::new);
            let mut sim = iced_test::simulator(element);
            let _ = sim
                .click(iced_test::selector::id(editor_id()))
                .expect("the editor is found");
            let _ = sim.typewrite("zz");
            let _ = sim.tap_key(Key::Named(Named::Enter));
            sim.into_messages().collect()
        };
        assert!(messages.is_empty(), "{messages:?}");
        assert_eq!(page.state.text(), before);
    }

    /// The editor's height in the simulator, for `fixture`.
    fn editor_height(fixture: &str) -> f32 {
        let page = ComposerPage::new(fixture);
        let element = composer::view(&page.state, theme::active()).map(PageMsg::new);
        let mut sim = iced_test::simulator(element);
        sim.find(iced_test::selector::id(editor_id()))
            .expect("the editor is found")
            .bounds()
            .height
    }

    /// The height of an editor showing `lines` lines: the text lines plus the padding.
    fn height_for(lines: f32) -> f32 {
        let tokens = theme::active();
        let line = LineHeight::default()
            .to_absolute(Pixels(tokens.font.size_root))
            .0;
        let padding = Padding::from([tokens.space.x2, tokens.space.x3]);
        line * lines + padding.top + padding.bottom
    }

    fn assert_height(fixture: &str, lines: f32) {
        let got = editor_height(fixture);
        let want = height_for(lines);
        assert!(
            (got - want).abs() < 0.5,
            "{fixture}: height {got}, expected {want} for {lines} lines"
        );
    }

    #[test]
    fn empty_editor_is_one_line_high() {
        assert_height("empty", 1.0);
    }

    #[test]
    fn two_lines_grow_the_editor_by_two_lines() {
        assert_height("draft", 2.0);
    }

    #[test]
    fn long_text_stops_at_eight_lines() {
        assert_height("long", 8.0);
    }
}
