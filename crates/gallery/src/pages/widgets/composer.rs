//! Gallery page of the composer (W5.6a, W5.6b): the message box with its undo history, the
//! attachments as chips, the format toggle, and the events it reports (sends, edit-last requests
//! and paste requests). Like the app, the page clears the composer after a send. Fixtures are
//! plain data (see `fixtures::widgets::composer`); no network.
//!
//! Exception to the "no literal strings" rule: the page's own labels ("Edit last requested",
//! "Paste requested", "Sent: ...") are gallery scaffolding, not app UI, so they are literals and
//! not `t!` strings.

use iced::Element;
use iced::widget::{column, text};
use ui::theme;
use ui::widgets::composer::{self, Message, Out, State};

use crate::fixtures::widgets::composer::start;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default), `draft`, `long`, `disabled`, `multibyte`,
/// `with_images` and `markdown_off`.
pub fn page() -> Page {
    Page {
        name: "composer",
        fixtures: &[
            "empty",
            "draft",
            "long",
            "disabled",
            "multibyte",
            "with_images",
            "markdown_off",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(ComposerPage::new(fixture))
}

/// The page: the composer, the counts of edit-last and paste requests and the sends logged so
/// far.
struct ComposerPage {
    state: State,
    edit_last: u32,
    paste_requested: u32,
    /// Sends since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl ComposerPage {
    fn new(fixture: &str) -> Self {
        let start = start(fixture);
        let mut state = State::new();
        state.set_text(&start.text);
        state.set_format(start.format);
        let mut log = Vec::new();
        for (attachment, thumbnail) in start.attachments {
            // The fixtures give their thumbnails ready: there is no runtime to run the decode.
            let added = match thumbnail {
                Some(handle) => state.with_thumbnail(attachment, handle),
                None => state.add_attachment(attachment).map(drop),
            };
            if let Err(err) = added {
                log.push(format!("Rejected: {err}"));
            }
        }
        state.set_enabled(start.enabled);
        Self {
            state,
            edit_last: 0,
            paste_requested: 0,
            log,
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
            text(format!("Paste requested: {}", self.paste_requested)),
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a composer message, then the events it caused.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        // The task of a decoded thumbnail is dropped: the gallery has no runtime to run it.
        let _ = self.state.update(message.clone());
        for out in self.state.take_outbox() {
            match out {
                Out::Submit {
                    text,
                    format,
                    attachments,
                } => {
                    let names: Vec<String> = attachments.iter().map(|a| a.name.clone()).collect();
                    self.log
                        .push(format!("Sent: {text} ({format:?}, attachments: {names:?})"));
                    self.state.clear();
                }
                Out::EditLast => self.edit_last += 1,
                Out::PasteRequested => self.paste_requested += 1,
                Out::AttachmentRejected(err) => self.log.push(format!("Rejected: {err}")),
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
    use lattice_core::api::timeline::TextFormat;
    use ui::widgets::composer::{attachment_remove_id, editor_id, format_toggle_id};

    use super::*;

    const FIXTURES: [&str; 7] = [
        "empty",
        "draft",
        "long",
        "disabled",
        "multibyte",
        "with_images",
        "markdown_off",
    ];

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

    /// The messages the composer emits for `clicks`, the ids of widgets clicked in turn.
    fn clicks_in(page: &ComposerPage, clicks: &[iced::widget::Id]) -> Vec<PageMsg> {
        let element = composer::view(&page.state, theme::active()).map(PageMsg::new);
        let mut sim = iced_test::simulator(element);
        for id in clicks {
            let _ = sim
                .click(iced_test::selector::id(id.clone()))
                .expect("the widget is found");
        }
        sim.into_messages().collect()
    }

    #[test]
    fn every_fixture_builds_and_shows_the_counts() {
        for fixture in FIXTURES {
            let out = dump(fixture);
            assert!(out.contains("Edit last requested: 0"), "{fixture}:\n{out}");
            assert!(out.contains("Paste requested: 0"), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn submit_logs_the_trimmed_text_and_clears_the_composer() {
        let mut page = ComposerPage::new("empty");
        type_text(&mut page, "  Hi  ");
        page.update(&PageMsg::new(Message::Submit));
        assert_eq!(
            page.take_log(),
            vec!["Sent: Hi (Markdown, attachments: [])".to_owned()]
        );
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
    fn paste_requests_are_counted() {
        let mut page = ComposerPage::new("empty");
        page.update(&PageMsg::new(Message::PasteRequested));
        let out = crate::harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("Paste requested: 1"), "{out}");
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

    #[test]
    fn markdown_is_the_default_and_markdown_off_starts_plain() {
        assert_eq!(
            ComposerPage::new("empty").state.format(),
            TextFormat::Markdown
        );
        assert_eq!(
            ComposerPage::new("markdown_off").state.format(),
            TextFormat::Plain
        );
    }

    #[test]
    fn with_images_starts_with_three_attachments() {
        let page = ComposerPage::new("with_images");
        let names: Vec<String> = page
            .state
            .attachments()
            .into_iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, ["beach.png", "broken.png", "itinerary.pdf"]);
    }

    #[test]
    fn a_send_carries_the_attachments_and_the_format() {
        let mut page = ComposerPage::new("with_images");
        page.update(&PageMsg::new(Message::ToggleFormat));
        page.update(&PageMsg::new(Message::Submit));
        assert_eq!(
            page.take_log(),
            vec![
                "Sent: Here are the photos from Saturday. (Plain, attachments: \
                 [\"beach.png\", \"broken.png\", \"itinerary.pdf\"])"
                    .to_owned()
            ]
        );
        assert!(page.state.attachments().is_empty());
    }

    /// Clicking the format toggle and the × of the first chip, in the simulator, changes the
    /// composer through the page.
    #[test]
    fn the_toggle_and_the_remove_button_work_through_the_page() {
        let mut page = ComposerPage::new("with_images");
        let messages = clicks_in(&page, &[format_toggle_id(), attachment_remove_id(0)]);
        for message in &messages {
            page.update(message);
        }
        assert_eq!(page.state.format(), TextFormat::Plain);
        assert_eq!(page.state.attachments().len(), 2);
        assert_eq!(page.state.attachments()[0].name, "broken.png");
    }

    #[test]
    fn disabled_with_images_takes_no_clicks() {
        let mut page = ComposerPage::new("with_images");
        page.state.set_enabled(false);
        let messages = clicks_in(&page, &[format_toggle_id(), attachment_remove_id(0)]);
        assert!(messages.is_empty(), "{messages:?}");
        assert_eq!(page.state.attachments().len(), 3);
    }

    #[test]
    fn undo_and_redo_go_back_and_forth_through_the_page_with_no_attachment_change() {
        let mut page = ComposerPage::new("with_images");
        let before = page.state.text();
        type_text(&mut page, "!");
        page.update(&PageMsg::new(Message::Undo));
        assert_eq!(page.state.text(), before);
        assert_eq!(page.state.attachments().len(), 3);
        page.update(&PageMsg::new(Message::Redo));
        assert_eq!(page.state.text(), format!("{before}!"));
        assert_eq!(page.state.attachments().len(), 3);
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
        assert_eq!(
            page.take_log(),
            vec!["Sent: yo (Markdown, attachments: [])".to_owned()]
        );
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
