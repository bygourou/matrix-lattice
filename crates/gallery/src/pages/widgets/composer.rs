//! Gallery page of the composer (W5.6a, W5.6b, W5.6c): the message box with its undo history,
//! the attachments as chips, the format (set by the Preferences), and the events it reports
//! (sends, edit-last requests and paste requests). Like the app, the page clears the composer
//! after a send. A left
//! click on a decoration logs it and opens a popover at its bottom-left, with "Replace with X"
//! (the range is replaced through [`State::replace_range`]) and "Ignore" (the decoration is
//! dropped). Fixtures are plain data (see `fixtures::widgets::composer`); no network.
//!
//! Exception to the "no literal strings" rule: the page's own labels ("Edit last requested",
//! "Paste requested", "Sent: ...", "Replace with X", "Ignore") are gallery scaffolding, not app
//! UI, so they are literals and not `t!` strings.

use iced::widget::{column, text};
use iced::{Element, Point};
use ui::theme;
use ui::widgets::composer::{self, Decoration, Message, Out, State};
use ui::widgets::menu::{ContextMenuState, Item, Menu, context_menu};

use crate::fixtures::widgets::composer::start;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default), `draft`, `long`, `disabled`, `multibyte`,
/// `with_images`, `markdown_off`, `decorated`, `decorated_scrolled` and the rich mode ones:
/// `rich_empty`, `rich_styled`, `rich_long` and `rich_multibyte`.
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
            "decorated",
            "decorated_scrolled",
            "rich_empty",
            "rich_styled",
            "rich_long",
            "rich_multibyte",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(ComposerPage::new(fixture))
}

/// The choices of the decoration popover, and its dismissal.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Popup {
    /// Replace the decorated text with "X".
    Replace,
    /// Drop the decoration, keep the text.
    Ignore,
    /// Close the popover without a choice (also a right click on the composer).
    Close,
}

/// The page: the composer, the counts of edit-last and paste requests, the sends logged so far,
/// and the decoration popover with the decoration it is for.
struct ComposerPage {
    state: State,
    edit_last: u32,
    paste_requested: u32,
    /// Sends since the last [`PageView::take_log`].
    log: Vec<String>,
    popup: ContextMenuState,
    /// The source and id of the decoration the popover is open for.
    target: Option<(&'static str, u64)>,
}

impl ComposerPage {
    fn new(fixture: &str) -> Self {
        let start = start(fixture);
        let mut state = State::new();
        state.set_text(&start.text);
        state.set_format(start.format);
        let mut log = Vec::new();
        if let Some(html) = &start.rich_html {
            if let Err(err) = state.set_rich_html(html) {
                log.push(format!("Rejected: {err}"));
            }
        } else if start.rich {
            state.set_rich(true);
        }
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
        for (source, decorations) in start.decorations {
            if let Err(err) = state.set_decorations(source, decorations) {
                log.push(format!("Rejected: {err}"));
            }
        }
        state.set_enabled(start.enabled);
        Self {
            state,
            edit_last: 0,
            paste_requested: 0,
            log,
            popup: ContextMenuState::default(),
            target: None,
        }
    }

    /// The popover's choices: none when it is not open for a decoration.
    fn popup_items(&self) -> Menu<PageMsg> {
        if self.target.is_none() {
            return Menu::new(Vec::new());
        }
        Menu::new(vec![
            Item::Action {
                label: "Replace with X".to_owned(),
                icon: None,
                on_select: Some(PageMsg::new(Popup::Replace)),
                destructive: false,
            },
            Item::Action {
                label: "Ignore".to_owned(),
                icon: None,
                on_select: Some(PageMsg::new(Popup::Ignore)),
                destructive: false,
            },
        ])
    }

    /// Applies the popover's choice to the decoration it was opened for.
    fn popup_chosen(&mut self, popup: Popup) {
        self.popup.close();
        let Some((source, id)) = self.target.take() else {
            return;
        };
        if popup == Popup::Close {
            return;
        }
        let Some(decoration) = self
            .state
            .decorations(source)
            .iter()
            .find(|d| d.id == id)
            .cloned()
        else {
            return;
        };
        if popup == Popup::Replace {
            let _ = self.state.replace_range(decoration.range, "X");
        }
        let rest: Vec<Decoration> = self
            .state
            .decorations(source)
            .iter()
            .filter(|d| d.id != id)
            .cloned()
            .collect();
        if let Err(err) = self.state.set_decorations(source, rest) {
            self.log.push(format!("Rejected: {err}"));
        }
        self.drain_outbox();
    }

    /// Logs and acts on what the composer reported since the last call.
    fn drain_outbox(&mut self) {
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
                Out::TextChanged
                | Out::EditAttachment(_)
                | Out::EditDone(..)
                | Out::AttachmentsChanged => {}
                Out::DecorationClicked { source, id, anchor } => {
                    self.log.push(format!(
                        "Decoration clicked: {source}/{id} at ({:.0},{:.0})",
                        anchor.x, anchor.y
                    ));
                    self.target = Some((source, id));
                    self.popup
                        .open(Point::new(anchor.x, anchor.y + anchor.height));
                }
            }
        }
    }
}

impl PageView for ComposerPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let tokens = theme::active();
        let spacing = tokens.space.x3;
        let editor = composer::view(&self.state, tokens).map(PageMsg::new);
        let editor = context_menu(
            editor,
            self.popup_items(),
            &self.popup,
            |_| PageMsg::new(Popup::Close),
            PageMsg::new(Popup::Close),
        );
        column![
            editor,
            text(format!("Edit last requested: {}", self.edit_last)),
            text(format!("Paste requested: {}", self.paste_requested)),
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a composer message or a popover choice, then the events it caused.
    fn update(&mut self, msg: &PageMsg) {
        if let Some(popup) = msg.downcast::<Popup>() {
            self.popup_chosen(*popup);
            return;
        }
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        // The task of a decoded thumbnail is dropped: the gallery has no runtime to run it.
        let _ = self.state.update(message.clone());
        self.drain_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use core_api::timeline::TextFormat;
    use iced::advanced::text::LineHeight;
    use iced::keyboard::{Key, key::Named};
    use iced::widget::text_editor::{Action, Edit};
    use iced::{Padding, Pixels};
    use ui::widgets::composer::rich::StyleKind;
    use ui::widgets::composer::{attachment_remove_id, editor_id};

    use super::*;

    const FIXTURES: [&str; 9] = [
        "empty",
        "draft",
        "long",
        "disabled",
        "multibyte",
        "with_images",
        "markdown_off",
        "decorated",
        "decorated_scrolled",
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
        page.state.set_format(TextFormat::Plain);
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

    /// Clicking the × of the first chip, in the simulator, changes the composer through the page;
    /// the format is not touched by it.
    #[test]
    fn the_remove_button_works_through_the_page() {
        let mut page = ComposerPage::new("with_images");
        let messages = clicks_in(&page, &[attachment_remove_id(0)]);
        for message in &messages {
            page.update(message);
        }
        assert_eq!(page.state.format(), TextFormat::Markdown);
        assert_eq!(page.state.attachments().len(), 2);
        assert_eq!(page.state.attachments()[0].name, "broken.png");
    }

    #[test]
    fn disabled_with_images_takes_no_clicks() {
        let mut page = ComposerPage::new("with_images");
        page.state.set_enabled(false);
        let messages = clicks_in(&page, &[attachment_remove_id(0)]);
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
        let line = LineHeight::Relative(tokens.font.line_height_regular)
            .to_absolute(Pixels(tokens.font.size_body_md))
            .0;
        let padding = Padding::from([tokens.space.x3, tokens.space.x3]);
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

    const RICH: [&str; 4] = ["rich_empty", "rich_styled", "rich_long", "rich_multibyte"];

    /// The text of every styled range of `kind` in the composer of `fixture`.
    fn styled(fixture: &str, kind: StyleKind) -> Vec<String> {
        let page = ComposerPage::new(fixture);
        let text = page.state.text();
        page.state
            .styles()
            .iter()
            .filter(|style| style.kind == kind)
            .map(|style| text[style.start..style.end].to_owned())
            .collect()
    }

    #[test]
    fn rich_fixtures_start_in_rich_mode_and_show_the_counts() {
        for fixture in RICH {
            assert!(ComposerPage::new(fixture).state.is_rich(), "{fixture}");
            let out = dump(fixture);
            assert!(out.contains("Edit last requested: 0"), "{fixture}:\n{out}");
            assert!(out.contains("Paste requested: 0"), "{fixture}:\n{out}");
        }
    }

    #[test]
    fn markdown_fixtures_stay_out_of_rich_mode() {
        for fixture in FIXTURES {
            assert!(!ComposerPage::new(fixture).state.is_rich(), "{fixture}");
        }
    }

    #[test]
    fn rich_empty_has_no_text_and_no_html() {
        let page = ComposerPage::new("rich_empty");
        assert!(page.state.text().is_empty());
        assert_eq!(page.state.rich_html(), None);
    }

    #[test]
    fn rich_styled_has_each_format_on_its_text() {
        let page = ComposerPage::new("rich_styled");
        let text = page.state.text();
        for word in [
            "bold",
            "italic",
            "strike",
            "underline",
            "inline code",
            "link",
            "A quoted line",
            "first item",
            "a bullet",
        ] {
            assert!(text.contains(word), "{text}");
        }
        assert_eq!(styled("rich_styled", StyleKind::Bold), ["bold"]);
        assert_eq!(styled("rich_styled", StyleKind::Italic), ["italic"]);
        assert_eq!(styled("rich_styled", StyleKind::Strike), ["strike"]);
        assert_eq!(styled("rich_styled", StyleKind::Underline), ["underline"]);
        assert_eq!(styled("rich_styled", StyleKind::Code), ["inline code"]);
        assert_eq!(styled("rich_styled", StyleKind::Link), ["link"]);
        assert!(
            styled("rich_styled", StyleKind::Quote)
                .iter()
                .any(|quoted| quoted.contains("A quoted line")),
            "{text}"
        );
        assert!(!styled("rich_styled", StyleKind::ListMarker).is_empty());
    }

    #[test]
    fn rich_long_stops_at_eight_lines_and_keeps_its_last_items() {
        assert_height("rich_long", 8.0);
        let page = ComposerPage::new("rich_long");
        let text = page.state.text();
        assert!(text.contains("Paragraph 30"), "{text}");
        assert!(text.contains("item 20"), "{text}");
    }

    #[test]
    fn rich_multibyte_keeps_accents_emoji_and_cjk_in_their_style() {
        assert_eq!(
            styled("rich_multibyte", StyleKind::Bold),
            ["Héllo 👋 日本語"]
        );
        assert_eq!(
            styled("rich_multibyte", StyleKind::Italic),
            ["ça marche ✓ 東京"]
        );
    }

    fn anchor() -> iced::Rectangle {
        iced::Rectangle::new(Point::new(10.0, 20.0), iced::Size::new(30.0, 4.0))
    }

    #[test]
    fn decorated_fixtures_carry_their_marks() {
        let mut page = ComposerPage::new("decorated");
        assert_eq!(page.state.decorations("spelling").len(), 2);
        assert_eq!(page.state.decorations("grammar").len(), 1);
        assert_eq!(page.state.decorations("style").len(), 1);
        let scrolled = ComposerPage::new("decorated_scrolled");
        assert_eq!(scrolled.state.decorations("spelling").len(), 1);
        assert_eq!(scrolled.state.decorations("grammar").len(), 1);
        assert_eq!(scrolled.state.decorations("style").len(), 1);
        assert!(page.take_log().is_empty());
    }

    #[test]
    fn a_decoration_click_logs_it_and_opens_the_popover() {
        let mut page = ComposerPage::new("decorated");
        let click = Message::DecorationClicked {
            source: "spelling",
            id: 1,
            anchor: anchor(),
        };
        page.update(&PageMsg::new(click));
        assert_eq!(
            page.take_log(),
            vec!["Decoration clicked: spelling/1 at (10,20)".to_owned()]
        );
        assert!(page.popup.is_open());
        assert_eq!(page.popup.open_at, Some(Point::new(10.0, 24.0)));
    }

    #[test]
    fn replace_with_x_replaces_the_decorated_text() {
        let mut page = ComposerPage::new("decorated");
        page.update(&PageMsg::new(Message::DecorationClicked {
            source: "spelling",
            id: 1,
            anchor: anchor(),
        }));
        page.update(&PageMsg::new(Popup::Replace));
        assert!(page.state.text().starts_with("X quick brown"));
        assert_eq!(page.state.decorations("spelling").len(), 1);
        assert!(!page.popup.is_open());
    }

    #[test]
    fn ignore_drops_the_decoration_and_keeps_the_text() {
        let mut page = ComposerPage::new("decorated");
        let before = page.state.text();
        page.update(&PageMsg::new(Message::DecorationClicked {
            source: "spelling",
            id: 1,
            anchor: anchor(),
        }));
        page.update(&PageMsg::new(Popup::Ignore));
        assert_eq!(page.state.text(), before);
        assert_eq!(page.state.decorations("spelling").len(), 1);
        assert!(!page.popup.is_open());
    }

    #[test]
    fn closing_the_popover_keeps_the_decoration() {
        let mut page = ComposerPage::new("decorated");
        page.update(&PageMsg::new(Message::DecorationClicked {
            source: "spelling",
            id: 1,
            anchor: anchor(),
        }));
        page.update(&PageMsg::new(Popup::Close));
        assert_eq!(page.state.decorations("spelling").len(), 2);
        assert!(!page.popup.is_open());
    }
}
