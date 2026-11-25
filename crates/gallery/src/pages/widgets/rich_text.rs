//! Gallery page of the rich text (5.5a, 5.5b): one formatted body, drawn with
//! `ui::widgets::rich_text`. The page keeps the spoilers the user revealed and the last link
//! the user clicked, and shows the body's plain text with its hidden spoilers, so that a test
//! (and a reader of the dump) can see what the body says. Fixtures are plain data (see
//! `fixtures::widgets::rich_text`); no network.
//!
//! The dump does not see iced rich text, only the plain `text` widgets (list markers, code
//! blocks, the lines above). Links and spoilers are checked by a simulator click in the tests.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use iced::Element;
use iced::widget::image::Handle;
use iced::widget::{column, text};
use ui::theme;
use ui::widgets::rich_text::{Doc, Target, parse, rich_text_with_emoji};

use crate::fixtures::widgets::rich_text::{body, emoji_picture, loaded_emoji};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `simple` (default), `blocks`, `long`, `hostile`, `spoilers`,
/// `pills`, `emoji`, `emoji_missing`, `emoji_only`, `code` and `empty`.
pub fn page() -> Page {
    Page {
        name: "rich_text",
        fixtures: &[
            "simple",
            "blocks",
            "long",
            "hostile",
            "spoilers",
            "pills",
            "emoji",
            "emoji_missing",
            "emoji_only",
            "code",
            "empty",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

fn new_page(fixture: &str) -> RichTextPage {
    let doc = parse(&body(fixture));
    // Computed once here: the text does not depend on the revealed spoilers.
    let plain_line = format!("Plain text: {}", doc.plain_text_hiding_spoilers());
    // The emoji of the fixture whose image is loaded; the others stay as their text.
    let emoji = loaded_emoji(fixture)
        .iter()
        .map(|mxc| ((*mxc).to_owned(), emoji_picture()))
        .collect();
    RichTextPage {
        doc,
        plain_line,
        emoji,
        revealed: BTreeSet::new(),
        last_link: None,
        log: Vec::new(),
    }
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// A link, a pill or a hidden spoiler of the body was clicked.
    Clicked(Target),
}

/// The page: the parsed body, its plain text line, the spoilers revealed so far, and the last
/// link clicked.
struct RichTextPage {
    doc: Doc,
    /// `Plain text: ...` with the hidden spoilers, computed at build.
    plain_line: String,
    /// The loaded custom emoji, by mxc URI.
    emoji: BTreeMap<String, Handle>,
    revealed: BTreeSet<u32>,
    last_link: Option<String>,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for RichTextPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let spacing = theme::active().space.x3;
        let last = self.last_link.as_deref().unwrap_or("none");
        column![
            rich_text_with_emoji(
                &self.doc,
                |id| self.revealed.contains(&id),
                |target| PageMsg::new(Msg::Clicked(target)),
                &|mxc| self.emoji.get(mxc).cloned(),
            ),
            text(format!("Last link: {last}")),
            text(self.plain_line.as_str()),
            text(format!("Revealed spoilers: {}", self.revealed.len())),
        ]
        .spacing(spacing)
        .into()
    }

    /// Applies a message to the page's state, and logs it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(Msg::Clicked(target)) = msg.downcast::<Msg>() else {
            return;
        };
        match target {
            Target::Href(href) => {
                self.log.push(format!("link: {href}"));
                self.last_link = Some(href.clone());
            }
            Target::Spoiler(id) => {
                self.log.push(format!("spoiler {id} revealed"));
                self.revealed.insert(*id);
            }
            Target::CodeToggle(id) => {
                self.log.push(format!("code block {id} toggled"));
            }
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use iced::{Event, Point, keyboard, mouse};

    use super::*;
    use ui::widgets::rich_text::{Block, rich_text};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    /// The height in pixels of the first dump line whose text starts with `start`.
    fn height_of(out: &str, start: &str) -> f32 {
        let needle = format!("text \"{start}");
        let line = out
            .lines()
            .find(|line| line.trim_start().starts_with(&needle))
            .expect("a text line with that start");
        let bounds = line
            .rsplit_once(" [")
            .expect("bounds")
            .1
            .trim_end_matches(']');
        bounds
            .split(' ')
            .nth(1)
            .and_then(|size| size.split('x').nth(1))
            .and_then(|height| height.parse::<f32>().ok())
            .expect("a height")
    }

    /// Clicks at the top left of `fixture`, and feeds the messages to its page.
    fn click_top_left(fixture: &str) -> Box<dyn PageView> {
        let doc = parse(&body(fixture));
        let element = rich_text(&doc, |_| false, |target| PageMsg::new(Msg::Clicked(target)));
        let mut sim = iced_test::simulator(element);
        sim.point_at((4.0, 4.0));
        let _ = sim.simulate(iced_test::simulator::click());
        let messages: Vec<PageMsg> = sim.into_messages().collect();

        let mut page = build(fixture);
        for message in &messages {
            page.update(message);
        }
        page
    }

    #[test]
    fn simple_body_shows_its_plain_text() {
        let out = dump("simple");
        assert!(
            out.contains("Plain text: The docs say: Hello bold, italic, struck, underlined and code. Or write to us."),
            "{out}"
        );
        assert!(out.contains("Last link: none"), "{out}");
    }

    #[test]
    fn blocks_body_keeps_each_block_on_its_own_line() {
        // The dump prints the text with its newlines escaped.
        let out = dump("blocks");
        assert!(
            out.contains("Release notes\\nVersion 2.0 is out.\\nTwo changes to note:"),
            "{out}"
        );
        assert!(out.contains("Faster room list\\nNew search bar"), "{out}");
        assert!(out.contains("Third step\\nFourth step"), "{out}");
        assert!(out.contains("fn main() {"), "{out}");
        assert!(out.contains("Footnote"), "{out}");
    }

    #[test]
    fn ordered_list_markers_count_from_the_start_attribute() {
        let out = dump("blocks");
        assert!(out.contains("text \"3.\""), "{out}");
        assert!(out.contains("text \"4.\""), "{out}");
        assert!(!out.contains("text \"1.\""), "{out}");
    }

    #[test]
    fn hostile_body_shows_no_script_or_reply_text() {
        let out = dump("hostile");
        assert!(
            out.contains("Plain text: Visible bad link and data link."),
            "{out}"
        );
        assert!(!out.contains("alert"), "{out}");
        assert!(!out.contains("Old quoted text"), "{out}");
    }

    #[test]
    fn empty_body_has_no_plain_text() {
        let out = dump("empty");
        assert!(out.contains("Plain text:"), "{out}");
        assert!(out.contains("Last link: none"), "{out}");
    }

    #[test]
    fn long_body_keeps_its_last_words() {
        let out = dump("long");
        assert!(out.contains("laborum."), "{out}");
        assert!(out.contains("fifth_line"), "{out}");
    }

    #[test]
    fn long_code_line_does_not_wrap() {
        // Code scrolls sideways: its text is one line high, however long the line is.
        let out = dump("long");
        let height = height_of(&out, "let a_very_long_line_of_code");
        assert!(height < 30.0, "code wrapped, height {height}\n{out}");
    }

    #[test]
    fn hidden_spoilers_read_as_the_placeholder() {
        let out = dump("spoilers");
        assert!(
            out.contains("Plain text: [spoiler] then [spoiler].\\nNot hidden: a link."),
            "{out}"
        );
        assert!(!out.contains("secret"), "{out}");
        assert!(out.contains("Revealed spoilers: 0"), "{out}");
    }

    #[test]
    fn a_click_on_a_hidden_spoiler_reveals_it() {
        let mut page = click_top_left("spoilers");
        assert_eq!(page.take_log(), vec!["spoiler 0 revealed".to_owned()]);
        let out = crate::harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Revealed spoilers: 1"), "{out}");
    }

    #[test]
    fn pills_show_their_labels_in_the_plain_text() {
        let out = dump("pills");
        assert!(
            out.contains(
                "Plain text: Alice pinged #lattice, see the room, and this message. Also a normal link."
            ),
            "{out}"
        );
    }

    #[test]
    fn a_click_on_a_pill_sends_its_matrix_to_link() {
        let mut page = click_top_left("pills");
        assert_eq!(
            page.take_log(),
            vec!["link: https://matrix.to/#/@alice:example.org".to_owned()]
        );
    }

    #[test]
    fn a_custom_emoji_is_drawn_as_its_name_in_the_text() {
        let out = dump("emoji");
        assert!(out.contains("Plain text: Hi :party: there"), "{out}");
    }

    #[test]
    fn a_missing_custom_emoji_keeps_its_name_in_the_text() {
        let out = dump("emoji_missing");
        assert!(out.contains("Plain text: Hi :missing: there"), "{out}");
    }

    #[test]
    fn an_emoji_only_body_is_big() {
        let doc = parse(&body("emoji_only"));
        assert!(doc.is_emoji_only());
        assert!(!parse(&body("simple")).is_emoji_only());
    }

    #[test]
    fn code_blocks_keep_their_text_and_only_known_languages_are_highlighted() {
        let doc = parse(&body("code"));
        let highlights: Vec<bool> = doc
            .blocks
            .iter()
            .map(|block| {
                matches!(
                    block,
                    Block::Code {
                        highlight: Some(_),
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(highlights, vec![true, true, false]);
        let out = dump("code");
        assert!(out.contains("def add(a, b):"), "{out}");
        assert!(out.contains("plain text here"), "{out}");
    }

    #[test]
    fn a_click_on_the_first_link_sends_its_href() {
        // The link is the first run of the body, at the top left of the rich text.
        let mut page = click_top_left("simple");
        assert_eq!(
            page.take_log(),
            vec!["link: https://example.org/docs".to_owned()]
        );
    }

    #[test]
    fn a_link_click_is_recorded_and_logged() {
        let mut page = build("simple");
        page.update(&PageMsg::new(Msg::Clicked(Target::Href(
            "https://example.org/docs".to_owned(),
        ))));
        assert_eq!(
            page.take_log(),
            vec!["link: https://example.org/docs".to_owned()]
        );
        assert!(page.take_log().is_empty());
        let out = crate::harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Last link: https://example.org/docs"), "{out}");
    }

    fn at(x: f32, y: f32) -> Event {
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(x, y),
        })
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn release() -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    }

    /// Runs `events` on a fresh page of `fixture`: the logged lines, then the clipboard.
    fn drive_on(fixture: &str, events: &[Event]) -> (Vec<String>, Option<String>) {
        let mut page = build(fixture);
        crate::harness::drive(page.as_mut(), events).expect("drive")
    }

    #[test]
    fn a_drag_across_paragraphs_copies_the_text_between() {
        let mut events = vec![at(2.0, 2.0), press(), at(300.0, 400.0), release()];
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("blocks", &events);
        assert_eq!(
            clipboard.as_deref(),
            Some(
                "Release notes\nVersion 2.0 is out.\nTwo changes to note:\n• Faster room list\n\
                 • New search bar\n3. Third step\n4. Fourth step\nQuoted reply text.\n\
                 A second quoted paragraph.\nfn main() {\n    println!(\"hello\");\n}\n\
                 Footnote\nRead the notes."
            )
        );
    }

    #[test]
    fn a_drag_that_starts_on_a_link_selects_its_text() {
        // The drag does not click the link, and the text it covers is copied.
        let mut events = vec![at(4.0, 4.0), press(), at(300.0, 100.0), release()];
        events.extend(crate::harness::copy_events());
        let (logged, clipboard) = drive_on("simple", &events);
        assert!(logged.is_empty(), "{logged:?}");
        assert_eq!(
            clipboard.as_deref(),
            Some("The docs say: Hello bold, italic, struck, underlined and code. Or write to us.")
        );
    }

    #[test]
    fn select_all_needs_the_widget_to_be_focused() {
        // Ctrl+A with no press on the text first: nothing is selected, nothing is copied.
        let mut events = crate::harness::shortcut_events('a');
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("simple", &events);
        assert_eq!(clipboard, None);
    }

    #[test]
    fn select_all_after_a_click_copies_the_whole_body() {
        let mut events = vec![at(2.0, 2.0), press(), release()];
        events.extend(crate::harness::shortcut_events('a'));
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("simple", &events);
        assert_eq!(
            clipboard.as_deref(),
            Some("The docs say: Hello bold, italic, struck, underlined and code. Or write to us.")
        );
    }

    #[test]
    fn a_press_outside_the_text_dismisses_the_selection() {
        // The copy after the outside press writes nothing: the selection is gone, and the
        // clipboard keeps the text of the first copy.
        let mut events = vec![at(2.0, 2.0), press(), release()];
        events.extend(crate::harness::shortcut_events('a'));
        events.extend(crate::harness::copy_events());
        events.extend([at(700.0, 580.0), press(), release()]);
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("simple", &events);
        assert_eq!(
            clipboard.as_deref(),
            Some("The docs say: Hello bold, italic, struck, underlined and code. Or write to us.")
        );
    }

    #[test]
    fn shift_click_writes_the_selection_to_the_primary_clipboard() {
        let shift = |modifiers| Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers));
        let events = [
            at(2.0, 2.0),
            press(),
            release(),
            shift(keyboard::Modifiers::SHIFT),
            // Inside the heading, after the anchor: the click extends the caret to a selection.
            at(60.0, 10.0),
            press(),
            release(),
            shift(keyboard::Modifiers::empty()),
        ];
        let mut page = build("blocks");
        let primary = crate::harness::drive_primary(page.as_mut(), &events).expect("drive");
        let primary = primary.expect("a primary selection");
        // The extended selection is the start of the heading, up to the click.
        assert!(!primary.is_empty(), "{primary:?}");
        assert!("Release notes".starts_with(&primary), "{primary:?}");
    }

    #[test]
    fn a_copied_hidden_spoiler_is_its_placeholder() {
        let mut events = vec![at(2.0, 2.0), press(), at(300.0, 400.0), release()];
        events.extend(crate::harness::copy_events());
        let (logged, clipboard) = drive_on("spoilers", &events);
        assert!(logged.is_empty(), "{logged:?}");
        let text = clipboard.expect("a copy");
        assert!(text.starts_with("[spoiler]"), "{text:?}");
        assert!(!text.contains("secret"), "{text:?}");
    }

    #[test]
    fn a_copied_revealed_spoiler_is_its_text_until_it_is_hidden_again() {
        let mut events = vec![at(2.0, 2.0), press(), at(300.0, 400.0), release()];
        events.extend(crate::harness::copy_events());
        let mut page = new_page("spoilers");
        page.revealed.insert(0);
        let (_, clipboard) = crate::harness::drive(&mut page, &events).expect("drive");
        assert!(clipboard.expect("a copy").contains("secret"));

        page.revealed.clear();
        let (_, clipboard) = crate::harness::drive(&mut page, &events).expect("drive");
        let text = clipboard.expect("a copy");
        assert!(text.starts_with("[spoiler]"), "{text:?}");
        assert!(!text.contains("secret"), "{text:?}");
    }

    #[test]
    fn a_double_click_selects_a_word_and_copies_it() {
        let mut events = vec![at(2.0, 2.0), press(), release(), press(), release()];
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("blocks", &events);
        assert_eq!(clipboard.as_deref(), Some("Release"));
    }

    #[test]
    fn a_triple_click_selects_the_block_and_copies_it() {
        let mut events = vec![at(2.0, 2.0)];
        for _ in 0..3 {
            events.extend([press(), release()]);
        }
        events.extend(crate::harness::copy_events());
        let (_, clipboard) = drive_on("blocks", &events);
        assert_eq!(clipboard.as_deref(), Some("Release notes"));
    }

    #[test]
    fn a_drag_that_starts_on_a_link_does_not_click_it() {
        let events = [at(4.0, 4.0), press(), at(200.0, 100.0), release()];
        let (logged, _) = drive_on("simple", &events);
        assert!(logged.is_empty(), "{logged:?}");
    }
}
